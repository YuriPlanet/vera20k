//! Runtime bridge between the floating offline Cheat Panel (`app::cheat_panel`)
//! and the active match sub-owners (`SimHost`, `MatchInputState`,
//! `MatchDiagnosticsState`).
//!
//! Offline only. The Cheat Panel requires cheat codes in Skirmish or Campaign.
//! Viewer Gifts requires its own opt-in for Skirmish. Both are disabled
//! during network sessions (LAN/WOL), live network
//! transports, replays, or observer watching. Lives at `Layer::Input` and takes
//! explicit sub-owners so it never reaches up to `AppState` or `MatchState`.
//!
//! Single owner of [`DebugSessionContext`] and `sandbox_full_visibility`
//! updates across both default release builds and `debug-tools` builds.

use winit::event::MouseButton;
use winit::keyboard::Key;

use crate::app::cheat_panel::{
    AiComputerEntry, CheatPanelAction, CheatPanelSnapshot, CheatPanelState, CheatPanelTheme,
    CheatTab, CheatToggle, PanelRect, SpawnHouseEntry, SuperweaponStatusEntry, ai_difficulty_label,
    spawn_label,
};
use crate::app::cheat_rpc::CheatRpcOwner;
#[cfg(not(target_arch = "wasm32"))]
use crate::app::cheat_rpc::{protocol, query};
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
use crate::app::types::TargetingMode;
use crate::i18n::{tr, tr_fill};
use crate::map::houses::HouseColorMap;
use crate::rules::house_colors::{NO_REMAP, house_text_rgb};
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::cheats::{
    CheatFlags, DebugSessionContext, DebugToolsError, MAX_DAMAGE_SCALE, MAX_MONEY_TARGET,
    TrainerAction, trainer_superweapon_launchable,
};
use crate::sim::house_state::HouseUiName;
use crate::sim::skirmish_cheats::{CheatEffect, skirmish_placeable_type};
use crate::sim::superweapon::superweapon_views_for_owner;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::geom::RectPx;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

/// Facts checked to decide whether offline cheats are admitted in this match.
#[derive(Clone, Copy)]
pub struct AdmissionFacts {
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
    sidebar_gadgets: &'a mut SidebarGadgetState,
    sandbox_full_visibility: &'a mut bool,
    watching_whole_map: bool,
    spectator_map_view: bool,
    frame_stopped: bool,
    session_mode: SessionMode,
    strings: &'a Strings,
    panel: &'a mut CheatPanelState,
    cheat_rpc: &'a mut CheatRpcOwner,
}

/// Whether the floating Cheat Panel is allowed in this match right now.
pub fn admitted(
    screen: &GameScreen,
    facts: AdmissionFacts,
    settings: &RetailOptionsProfile,
) -> bool {
    settings.skirmish_cheats() && offline_play(screen, facts)
}

fn viewer_gifts_session(screen: &GameScreen, facts: AdmissionFacts) -> bool {
    crate::app::cheat_panel::streamer::SUPPORTED
        && facts.session_mode == SessionMode::Skirmish
        && offline_play(screen, facts)
}

/// Check the player's seat before enabling the menu or consuming the shortcut.
/// The trainer context is still disabled before a player's first opt-in.
pub fn viewer_gifts_available(screen: &GameScreen, facts: AdmissionFacts, host: &SimHost) -> bool {
    viewer_gifts_session(screen, facts)
        && host.runtime().is_some_and(|rt| {
            let sim = &rt.simulation;
            let session = sim.session();
            !session.execution_topology().is_lockstep()
                && session
                    .active_player_view_house()
                    .and_then(|owner| sim.houses().get(&owner))
                    .is_some_and(|h| {
                        !h.is_defeated() && h.is_controlled_by_human(session.rule_policy())
                    })
        })
}

fn offline_play(screen: &GameScreen, facts: AdmissionFacts) -> bool {
    *screen == GameScreen::InGame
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
pub fn session_context(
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
    sidebar_gadgets: &mut SidebarGadgetState,
    sandbox_full_visibility: &mut bool,
    watching_whole_map: bool,
    panel: &mut CheatPanelState,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    extra_debug_active: bool,
    spectator_map_view: bool,
    cheat_rpc: &mut CheatRpcOwner,
) -> bool {
    let panel_admitted = admitted(screen, facts, settings);
    if cheat_rpc.retire_exited_listener() {
        panel.set_status(tr("VERA:CheatRpcStopped"));
        sync_rpc_endpoint_snapshot(panel, cheat_rpc);
    }
    let gifts_requested = settings.viewer_gifts() || panel.gifts_for_match();
    // During a lent tick the seat is checked once the live simulation is back.
    let stream_allowed =
        gifts_requested && viewer_gifts_session(screen, facts) && !spectator_map_view;
    if !stream_allowed {
        if (facts.scenario_exiting || facts.frame_stopped)
            && facts.session_mode == SessionMode::Skirmish
            && gifts_requested
            && !facts.replay_playback
            && !facts.live_network_active
            && !facts.watching_active
        {
            panel.freeze_audience();
        }
        panel.allow_streamer(false);
    }
    if !panel_admitted && cheat_rpc.is_running() {
        cheat_rpc.stop();
    }
    if sim_runtime.is_lent() || sim_runtime.has_pending_job_result() {
        return false;
    }
    let desired_context = session_context(
        screen,
        facts,
        panel_admitted || stream_allowed,
        extra_debug_active,
    );
    let revoke_cheats = panel.cheats_enabled() && !panel_admitted;

    // Record whether the armed superweapon cursor belonged to a trainer grant
    // (including a paired PostClick stage like Chrono Warp) before context
    // revocation unwinds `granted_supers`.
    let armed_trainer_super = input
        .targeting_mode()
        .and_then(TargetingMode::as_super_weapon)
        .is_some_and(|section| {
            sim_runtime.runtime().is_some_and(|rt| {
                rt.simulation
                    .trainer_has_granted_or_paired_superweapon(&rt.resources.rules, section)
            })
        });

    // Check read-only before mutating so steady frames never bump
    // `SimHost::world_generation()` or invalidate `PresentationFrameCache`.
    let needs_context_write = sim_runtime.runtime().is_some_and(|rt| {
        let current = rt.simulation.debug_session_context();
        (current != desired_context || revoke_cheats) && current != DebugSessionContext::Replay
    });
    if needs_context_write && let Some(runtime) = sim_runtime.write_sim(SimWrite::Debug) {
        if runtime.simulation.debug_session_context() == DebugSessionContext::Offline
            && (desired_context != DebugSessionContext::Offline || revoke_cheats)
        {
            // Immediately revoke building-less trainer superweapons while
            // `&runtime.resources.rules` is in scope so disabling cheats in
            // the paused Options menu clears them right away.
            let _ = runtime
                .simulation
                .trainer_clear_granted_superweapons(&runtime.resources.rules);
        }
        if revoke_cheats && desired_context == DebugSessionContext::Offline {
            runtime
                .simulation
                .set_debug_session_context(DebugSessionContext::Disabled);
        }
        runtime.simulation.set_debug_session_context(desired_context);
    }

    let trainer_ready = sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.trainer_available());
    if stream_allowed
        && !trainer_ready
        && sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.local_player_defeated())
    {
        // Defeat can precede the exit banner. Handing over a base ends the series.
        panel.freeze_audience();
    }
    let show_cheats = panel_admitted && trainer_ready;
    let show_panel = (panel_admitted || stream_allowed) && trainer_ready;
    panel.set_admitted(show_panel);
    panel.allow_streamer(stream_allowed && trainer_ready);
    panel.enable_cheats(show_cheats);
    if !show_cheats {
        if input.skirmish_spawn_slot_mut().take().is_some() {
            if input.cheat_building_placement() {
                input.clear_targeting_mode();
            }
            input.tactical_mouse_mut().release();
        }
        if armed_trainer_super {
            input.clear_targeting_mode();
            input.armed_super_weapon_building_mut().clear();
        }
        if cheat_rpc.is_running() {
            cheat_rpc.stop();
        }
    }

    if show_panel && panel.has_pending_actions() {
        let queued = panel.take_pending_actions();
        let mut ctx = CheatApplyContext {
            sim_runtime,
            match_diagnostics,
            input,
            sidebar_gadgets,
            sandbox_full_visibility,
            watching_whole_map,
            spectator_map_view,
            frame_stopped: facts.frame_stopped,
            session_mode: facts.session_mode,
            strings,
            panel,
            cheat_rpc,
        };
        for action in queued {
            apply_action(&mut ctx, action);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    if show_cheats && crate::app::cheat_rpc::SUPPORTED {
        service_cheat_rpc(
            facts,
            sim_runtime,
            match_diagnostics,
            input,
            sidebar_gadgets,
            sandbox_full_visibility,
            watching_whole_map,
            panel,
            strings,
            settings,
            spectator_map_view,
            cheat_rpc,
        );
    }

    sync_rpc_endpoint_snapshot(panel, cheat_rpc);

    if let Some(rt) = sim_runtime.runtime()
        && !spectator_map_view
    {
        let reveal = rt.simulation.debug_reveal_map();
        *sandbox_full_visibility = reveal || watching_whole_map;
    }
    show_panel
}

fn sync_rpc_endpoint_snapshot(panel: &mut CheatPanelState, cheat_rpc: &CheatRpcOwner) {
    let endpoint = cheat_rpc.endpoint();
    if panel.snapshot().rpc_endpoint != endpoint {
        let mut snapshot = panel.snapshot().clone();
        snapshot.rpc_endpoint = endpoint;
        panel.sync_snapshot(snapshot);
    }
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
pub fn service(
    platform: &mut PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    tactical_viewport: (u32, u32, u32, u32),
    facts: AdmissionFacts,
    theme: CheatPanelTheme,
    sim_runtime: &mut SimHost,
    match_diagnostics: &mut MatchDiagnosticsState,
    input: &mut MatchInputState,
    house_colors: &HouseColorMap,
    sidebar_gadgets: &mut SidebarGadgetState,
    sandbox_full_visibility: &mut bool,
    watching_whole_map: bool,
    panel: &mut CheatPanelState,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    extra_debug_active: bool,
    spectator_map_view: bool,
    cheat_rpc: &mut CheatRpcOwner,
    settings_dir: Option<&std::path::Path>,
    game_paused: bool,
    fresh_skirmish: bool,
) {
    if panel.gifts_enabled()
        && !sim_runtime.is_lent()
        && !sim_runtime.has_pending_job_result()
        && let Some(rt) = sim_runtime.runtime()
    {
        let session = rt.simulation.session();
        let paused = game_paused || session.scenario_paused();
        panel.poll_streamer(
            paused,
            session.tick(),
            rt.resources.rules.general.lightning_deferment,
        );
        if !paused {
            panel.audience_waves(session.tick());
        }
    }
    if !sync_sim_and_drain(
        screen,
        facts,
        sim_runtime,
        match_diagnostics,
        input,
        sidebar_gadgets,
        sandbox_full_visibility,
        watching_whole_map,
        panel,
        strings,
        settings,
        extra_debug_active,
        spectator_map_view,
        cheat_rpc,
    ) {
        return;
    }
    let Some(rt) = sim_runtime.runtime() else {
        return;
    };

    if panel.gifts_enabled() {
        let sim = &rt.simulation;
        panel.prepare_streamer(
            settings_dir,
            settings.viewer_gifts_mode(),
            &mut platform.clipboard,
            || {
                sim.houses()
                    .in_order()
                    .filter_map(|house| {
                        let id = house.name();
                        let key = sim.interner().resolve(id);
                        (Some(id) != sim.session().current_house()
                            && !sim.session().is_observer_house(id)
                            && !house.multiplay_passive()
                            && !["Special", "Passive", "Neutral", "Civilian"]
                                .iter()
                                .any(|name| key.eq_ignore_ascii_case(name)))
                        .then(|| key.to_owned())
                    })
                    .collect()
            },
            |n| sim.session().waypoint_is_valid(n as i32),
        );
        panel.set_audience_match(fresh_skirmish, |rival| {
            let (Some(local), Some(other)) =
                (sim.session().current_house(), sim.interner().get(rival))
            else {
                return false;
            };
            let allied = |a, b| sim.house_alliances().is_allied(sim.interner(), a, b);
            sim.session().is_offline_skirmish()
                && local != other
                && !allied(local, other)
                && !allied(other, local)
        });
    }

    if let Some(copied) =
        cheat_rpc.copy_token_if_requested(|token| platform.clipboard.copy_text(token))
    {
        panel.set_status(tr(if copied {
            "VERA:CheatRpcCopied"
        } else {
            "VERA:ProfileNoticeClipboardFailed"
        }));
    }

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

    let active_spawn_prompt = input
        .skirmish_spawn()
        .map(|order| {
            let action = spawn_label(order.count(), order.type_id(), order.target_label());
            tr_fill("VERA:CheatPlacementHint", &[("action", &action)])
        })
        .or_else(|| {
            input
                .targeting_mode()
                .and_then(TargetingMode::as_super_weapon)
                .filter(|section| {
                    panel.is_open()
                        || rt
                            .simulation
                            .trainer_has_granted_or_paired_superweapon(&rt.resources.rules, section)
                })
                .map(|section| {
                    let label =
                        resolve_superweapon_label_by_id(&rt.resources.rules, strings, section);
                    tr_fill("VERA:CheatTargetHint", &[("name", &label)])
                })
        });

    let flags = rt.simulation.cheat_flags();
    if !panel.is_open() && !panel.needs_gift_editor() {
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
    let console_owner = current_owner.filter(|_| panel.is_open());
    let credits = console_owner
        .and_then(|owner| rt.simulation.houses().get(&owner))
        .map_or(0, |house| house.economy().credits());
    let selected_units = console_owner.map_or(0, |owner| {
        let entities = rt.simulation.entities();
        entities
            .selected_ids()
            .filter_map(|id| entities.get_with_status(id))
            .filter(|(e, status)| {
                e.owner() == owner
                    && status.is_object_alive()
                    && !status.is_dying()
                    && !e.category().is_structure()
            })
            .count()
    });
    let houses = build_house_snapshot(
        &rt.simulation,
        &rt.resources.rules,
        house_colors,
        strings,
        current_owner,
    );
    // The rules are immutable for the installed scenario. Its generation
    // changes on replacement, without rescanning the rules on every redraw.
    let generation = sim_runtime.scenario_generation();
    if panel.needs_catalog(generation) {
        let catalog =
            crate::app::cheat_panel::build_spawn_catalog(&rt.resources.rules, strings.table());
        let super_catalog = crate::app::cheat_panel::build_superweapon_catalog(
            &rt.resources.rules,
            strings.table(),
        );
        panel.install_catalog(catalog, super_catalog, generation);
    }
    let superweapons = if panel.is_open() && panel.active_tab() == CheatTab::Superweapons {
        current_owner
            .map(|owner| build_superweapon_statuses(&rt.simulation, &rt.resources.rules, owner))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    panel.sync_snapshot(CheatPanelSnapshot {
        theme,
        flags,
        credits,
        selected_units,
        active_spawn_prompt,
        rpc_endpoint: cheat_rpc.endpoint(),
        houses: houses.spawn_houses,
        superweapons,
        ai_computers: houses.ai_computers,
        viewport,
        frame_bounds,
        window_size,
        scale,
    });
    panel.refresh_gift_guide();
}

fn resolve_superweapon_label(sw: &SuperWeaponType, strings: &Strings) -> String {
    sw.ui_name
        .as_deref()
        .and_then(|key| strings.table().and_then(|csf| csf.get(key)))
        .unwrap_or(sw.id.as_str())
        .to_owned()
}

fn resolve_superweapon_label_by_id(
    rules: &crate::rules::ruleset::RuleSet,
    strings: &Strings,
    sw_id: &str,
) -> String {
    rules
        .super_weapon(sw_id)
        .map(|sw| resolve_superweapon_label(sw, strings))
        .unwrap_or_else(|| sw_id.to_owned())
}

fn build_superweapon_statuses(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: crate::sim::intern::InternedId,
) -> Vec<SuperweaponStatusEntry> {
    superweapon_views_for_owner(sim, rules, &owner)
        .into_iter()
        .map(|view| {
            let ready = view.is_ready || view.can_fire;
            let progress_pct = if ready {
                100
            } else {
                (view.progress.clamp(0.0, 1.0) * 100.0).round() as u8
            };
            SuperweaponStatusEntry {
                id: view.display_name,
                active: true,
                ready,
                suspended: !view.is_online,
                progress_pct,
                trainer_granted: sim.trainer_has_granted_superweapon_id(view.type_id),
            }
        })
        .collect()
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

/// Two tab feeds from one pass over the houses: the Spawn tab's Give-to list
/// and the AI tab's computer rows.
///
/// Both tabs share the liveness, observer and neutral/special filters and the
/// AI numbering, so the pages cannot disagree about which houses exist or how
/// they are named.
struct HouseSnapshot {
    spawn_houses: Vec<SpawnHouseEntry>,
    ai_computers: Vec<AiComputerEntry>,
}

fn build_house_snapshot(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    house_colors: &HouseColorMap,
    strings: &Strings,
    current_owner: Option<crate::sim::intern::InternedId>,
) -> HouseSnapshot {
    let mut local = Vec::new();
    let mut combatants = Vec::new();
    let mut neutrals = Vec::new();
    let mut ai_computers = Vec::new();
    let mut ai_counter = 0usize;
    let policy = sim.session().rule_policy();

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
                    Some(country) => tr_fill(
                        "VERA:CheatComputerCountry",
                        &[("number", &ai_counter), ("country", &country)],
                    ),
                    None => tr_fill("VERA:CheatComputer", &[("number", &ai_counter)]),
                }
            }
            HouseUiName::Csf(csf_key) => strings
                .table()
                .and_then(|csf| csf.get(csf_key))
                .map(str::to_owned)
                .unwrap_or_else(|| sim.house_display_name(id).to_owned()),
            HouseUiName::TypeName | HouseUiName::Handle(_) => country_label
                .clone()
                .unwrap_or_else(|| sim.house_display_name(id).to_owned()),
        };
        let display_name = if is_local {
            let name = country_label.as_deref().unwrap_or(&base_label);
            tr_fill("VERA:CheatMeNamed", &[("name", &name)])
        } else {
            base_label.clone()
        };
        let entry = SpawnHouseEntry {
            house_key: key.to_owned(),
            display_name,
            color_rgb,
            is_local,
        };
        // trainer_set_ai_difficulty refuses human-controlled, passive, defeated,
        // observer and neutral/special houses, so the AI tab lists only targets
        // whose buttons can act. Defeated, observer and Special houses were
        // skipped above; the remaining conditions are checked here.
        if !is_local
            && !is_neutral
            && !house.multiplay_passive()
            && !house.is_controlled_by_human(policy)
        {
            ai_computers.push(AiComputerEntry {
                house_key: entry.house_key.clone(),
                display_name: base_label,
                color_rgb,
                difficulty: house.difficulty(),
            });
        }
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
    HouseSnapshot {
        spawn_houses: local,
        ai_computers,
    }
}

/// Window-pixel cursor coordinate matching the panel's draw space.
pub fn window_cursor(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> (f32, f32) {
    input.window_cursor_position(renderer.tactical_zoom(screen))
}

pub fn pointer_over_panel(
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
pub fn ime_edit_rect(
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
pub fn pointer_moved(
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

pub fn pointer_button(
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

pub fn mouse_wheel(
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

pub fn key_escape(panel: &mut CheatPanelState, menu_open: bool) -> bool {
    if menu_open || (crate::app::cheat_panel::USE_PAUSE_MENU && !panel.is_typing()) {
        return false;
    }
    panel.key_escape()
}

pub fn key_press_while_typing(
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

pub fn toggle_open(
    screen: &GameScreen,
    facts: AdmissionFacts,
    panel: &mut CheatPanelState,
    settings: &RetailOptionsProfile,
) -> bool {
    if !admitted(screen, facts, settings) || !panel.cheats_enabled() {
        return false;
    }
    panel.toggle_open();
    true
}

/// Arm the shared map-placement gesture for either a unit or a building order.
/// Building orders also install the foundation placement cursor so the
/// occupied area follows the pointer just like ordinary construction.
fn arm_cheat_map_spawn(
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    panel: &mut CheatPanelState,
    type_id: String,
    count: u16,
    target_house: Option<String>,
    target_label: Option<String>,
) {
    let (Some(rules), Some(rt)) = (sim_runtime.rules(), sim_runtime.runtime()) else {
        panel.set_status(tr("VERA:CheatUnavailable"));
        return;
    };
    let Ok(object) = skirmish_placeable_type(rules, &type_id, count) else {
        panel.set_status(tr("VERA:CheatUnit"));
        return;
    };
    let is_building = object.category == crate::rules::object_type::ObjectCategory::Building;
    let resolved = object.id.clone();
    input.cancel_tactical_drag();
    if input
        .targeting_mode()
        .and_then(TargetingMode::as_super_weapon)
        .is_some()
    {
        input.clear_targeting_mode();
        input.armed_super_weapon_building_mut().clear();
    }
    let status = spawn_label(count, &resolved, target_label.as_deref());
    if is_building {
        let owner = target_house
            .as_deref()
            .and_then(|name| rt.simulation.interner().get(name))
            .or_else(|| rt.simulation.session().current_house());
        if let Some(owner) = owner {
            input.arm_cheat_building_placement(resolved.clone(), owner);
        }
    } else {
        input.clear_targeting_mode();
    }
    *input.skirmish_spawn_slot_mut() = Some(SpawnOrder::new_for_house(
        resolved,
        count,
        target_house,
        target_label,
    ));
    panel.set_status(status);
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
        } => arm_cheat_map_spawn(
            sim_runtime,
            input,
            panel,
            type_id,
            count,
            target_house,
            target_label,
        ),
        CheatPanelAction::CancelMapSpawn => {
            if input.skirmish_spawn_slot_mut().take().is_some() {
                if input.cheat_building_placement() {
                    input.clear_targeting_mode();
                }
                input.tactical_mouse_mut().release();
                panel.set_status(tr("VERA:CheatSpawnCancelled"));
            } else if input
                .targeting_mode()
                .and_then(TargetingMode::as_super_weapon)
                .is_some()
            {
                input.clear_targeting_mode();
                input.armed_super_weapon_building_mut().clear();
                panel.set_status(tr("VERA:CheatTargetCancelled"));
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
        ctx.panel.set_status(trainer_error(err));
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

fn stream_spawn(
    ctx: &mut CheatApplyContext<'_>,
    spawn: &crate::app::cheat_panel::streamer::Spawn,
) -> Result<u16, &'static str> {
    use crate::app::cheat_panel::streamer::Effect;
    use crate::sim::cheats::ViewerReward;
    if ctx.session_mode != SessionMode::Skirmish || ctx.spectator_map_view {
        return Err("VERA:CheatUnavailable");
    }
    let rt = ctx
        .sim_runtime
        .home_runtime()
        .ok_or("VERA:CheatUnavailable")?;
    let session = rt.simulation.session();
    let at = match spawn.waypoint {
        None => None,
        Some(n) => {
            let n = i32::try_from(n).map_err(|_| "VERA:StreamNoWaypoint")?;
            if !session.waypoint_is_valid(n) {
                return Err("VERA:StreamNoWaypoint");
            }
            let (x, y) = session.waypoint_cell(n).ok_or("VERA:StreamNoWaypoint")?;
            Some((
                u16::try_from(x).map_err(|_| "VERA:StreamNoWaypoint")?,
                u16::try_from(y).map_err(|_| "VERA:StreamNoWaypoint")?,
            ))
        }
    };
    let recipient = spawn.target_house.as_deref();
    let reward = match spawn.effect {
        Effect::Units => ViewerReward::Reinforcements {
            unit: &spawn.unit,
            count: spawn.count,
            rival: spawn.rival.as_deref(),
        },
        Effect::Credits => ViewerReward::Credits(spawn.count),
        Effect::IronCurtain => ViewerReward::IronCurtain,
        Effect::Storm => ViewerReward::Storm,
        Effect::Nuke => ViewerReward::Nuke,
    };
    rt.simulation
        .can_apply_viewer_reward(reward, recipient, at, &rt.resources.rules)?;
    close_unmodified_recording(ctx);
    let rt = ctx
        .sim_runtime
        .write_sim(SimWrite::Debug)
        .ok_or("VERA:CheatUnavailable")?;
    rt.simulation
        .apply_viewer_reward(reward, recipient, at, &rt.resources.rules)
}

fn apply_action(ctx: &mut CheatApplyContext<'_>, action: CheatPanelAction) {
    if !ctx.panel.admitted() {
        return;
    }
    if matches!(&action, CheatPanelAction::StreamSpawn(_)) {
        if !ctx.panel.gifts_enabled() {
            return;
        }
    } else if !ctx.panel.cheats_enabled() {
        return;
    }
    match action {
        CheatPanelAction::StreamSpawn(spawn) => {
            // Two editor clicks can arrive before the same drain. Recheck
            // here so the second cannot launch another strike in that frame.
            let result = if ctx.panel.gift_recharging(spawn.effect) {
                Err(tr("VERA:StreamRecharging"))
            } else {
                stream_spawn(ctx, &spawn).map_err(tr)
            };
            ctx.panel.report_gift(&spawn, result);
        }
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
            if trainer_action == TrainerAction::PromoteSelected
                && ctx
                    .sim_runtime
                    .home_runtime()
                    .is_none_or(|rt| !rt.simulation.trainer_can_promote_selected())
            {
                ctx.panel.set_status(tr("VERA:CheatNoSelection"));
                return;
            }
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            match rt.simulation.request_trainer_action(trainer_action) {
                Ok(()) => {
                    rt.simulation.apply_debug_tools(&rt.resources.rules);
                    let msg = match trainer_action {
                        TrainerAction::HealAll => "VERA:CheatHealed",
                        TrainerAction::VeteranAll => "VERA:CheatPromotedAll",
                        TrainerAction::PromoteSelected => "VERA:CheatPromotedSelected",
                        TrainerAction::SuperweaponsReady => "VERA:CheatCharged",
                        TrainerAction::RevealMapOnce => "VERA:CheatSpySat",
                    };
                    ctx.panel.set_status(tr(msg));
                }
                Err(err) => {
                    ctx.panel.set_status(trainer_error(err));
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
                    ctx.panel.set_status(tr_fill(
                        "VERA:CheatAdded",
                        &[("amount", &amount), ("balance", &balance)],
                    ));
                }
                Err(err) => {
                    ctx.panel.set_status(trainer_error(err));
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
                    ctx.panel
                        .set_status(tr_fill("VERA:CheatBalance", &[("balance", &balance)]));
                }
                Err(err) => {
                    ctx.panel.set_status(trainer_error(err));
                }
            }
        }
        CheatPanelAction::FireSuperweapon { sw_id } => {
            let Some((section, display_name, one_time, needs_target)) =
                ctx.sim_runtime.runtime().and_then(|rt| {
                    if !rt.simulation.trainer_available() {
                        return None;
                    }
                    let sw = trainer_superweapon_launchable(&rt.resources.rules, &sw_id)?;
                    let display_name = resolve_superweapon_label(sw, ctx.strings);
                    let one_time = !sw.pre_click && !sw.use_charge_drain;
                    let needs_target = sw
                        .action
                        .as_deref()
                        .is_some_and(|action| !action.eq_ignore_ascii_case("none"))
                        && !rt.resources.rules.super_weapon_uses_ai_targeting(&sw.id);
                    Some((sw.id.clone(), display_name, one_time, needs_target))
                })
            else {
                ctx.panel.set_status(tr("VERA:CheatSuperUnavailable"));
                return;
            };
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            let sw_type_id = match rt.simulation.trainer_grant_superweapon(
                &section,
                one_time,
                &rt.resources.rules,
            ) {
                Ok(id) => id,
                Err(err) => {
                    ctx.panel.set_status(trainer_error(err));
                    return;
                }
            };
            let owner_name = rt
                .simulation
                .session()
                .current_house()
                .map(|id| rt.simulation.interner().resolve(id).to_owned());
            let _ = rt;

            ctx.input.skirmish_spawn_slot_mut().take();
            if ctx.input.cheat_building_placement() {
                ctx.input.clear_targeting_mode();
            }
            ctx.input.cancel_tactical_drag();
            ctx.input.armed_super_weapon_building_mut().clear();
            ctx.sidebar_gadgets.disable_cursor_modes();
            if needs_target {
                // Deselect units just like clicking a real sidebar superweapon
                // cameo so `tactical_pointer_mode` enters `SuperWeapon` mode.
                ctx.input.replace_selection_order(Vec::new(), true);
                ctx.input.guard_zone_mut().disarm();
                if let Some(owner_name) = owner_name.as_deref() {
                    crate::app::input::commands::try_schedule_command(
                        ctx.sim_runtime,
                        ctx.match_diagnostics,
                        None,
                        owner_name,
                        crate::sim::command::Command::Select {
                            entity_ids: Vec::new(),
                            additive: false,
                        },
                    );
                }
                ctx.input.arm_super_weapon(section);
                ctx.panel
                    .set_status(tr_fill("VERA:CheatAim", &[("name", &display_name)]));
            } else {
                ctx.input.clear_targeting_mode();
                if let Some(owner_name) = owner_name.as_deref() {
                    crate::app::input::commands::queue_super_weapon_click_from_building(
                        ctx.sim_runtime,
                        ctx.match_diagnostics,
                        None,
                        owner_name,
                        sw_type_id,
                        None,
                        (0, 0),
                    );
                }
                ctx.panel
                    .set_status(tr_fill("VERA:CheatLaunched", &[("name", &display_name)]));
            }
        }
        CheatPanelAction::GrantSuperweapon { sw_id } => {
            let Some((section, display_name)) = ctx.sim_runtime.runtime().and_then(|rt| {
                if !rt.simulation.trainer_available() {
                    return None;
                }
                let sw = trainer_superweapon_launchable(&rt.resources.rules, &sw_id)?;
                Some((sw.id.clone(), resolve_superweapon_label(sw, ctx.strings)))
            }) else {
                ctx.panel.set_status(tr("VERA:CheatSuperUnavailable"));
                return;
            };
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            match rt
                .simulation
                .trainer_grant_superweapon(&section, false, &rt.resources.rules)
            {
                Ok(_) => {
                    ctx.panel
                        .set_status(tr_fill("VERA:CheatGranted", &[("name", &display_name)]));
                }
                Err(err) => {
                    ctx.panel.set_status(trainer_error(err));
                }
            }
        }
        CheatPanelAction::RevokeSuperweapon { sw_id } => {
            let Some((has_grant, display_name)) = ctx.sim_runtime.runtime().map(|rt| {
                (
                    rt.simulation.trainer_has_granted_superweapon(&sw_id),
                    resolve_superweapon_label_by_id(&rt.resources.rules, ctx.strings, &sw_id),
                )
            }) else {
                return;
            };
            if !has_grant {
                ctx.panel
                    .set_status(tr_fill("VERA:CheatNotGranted", &[("name", &display_name)]));
                return;
            }
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            match rt
                .simulation
                .trainer_revoke_superweapon(&sw_id, &rt.resources.rules)
            {
                Ok(true) => {
                    let still_active =
                        is_local_superweapon_active(&rt.simulation, &rt.resources.rules, &sw_id);
                    if !still_active
                        && ctx
                            .input
                            .targeting_mode()
                            .and_then(TargetingMode::as_super_weapon)
                            .is_some_and(|armed| {
                                armed_matches_or_pairs_with(
                                    &rt.simulation,
                                    &rt.resources.rules,
                                    armed,
                                    &sw_id,
                                )
                            })
                    {
                        ctx.input.clear_targeting_mode();
                        ctx.input.armed_super_weapon_building_mut().clear();
                    }
                    if still_active {
                        ctx.panel
                            .set_status(tr_fill("VERA:CheatKept", &[("name", &display_name)]));
                    } else {
                        ctx.panel
                            .set_status(tr_fill("VERA:CheatRemoved", &[("name", &display_name)]));
                    }
                }
                Ok(false) => {
                    ctx.panel
                        .set_status(tr_fill("VERA:CheatNotGranted", &[("name", &display_name)]));
                }
                Err(err) => {
                    ctx.panel.set_status(trainer_error(err));
                }
            }
        }
        CheatPanelAction::GrantAllSuperweapons => {
            let has_any = ctx.sim_runtime.runtime().is_some_and(|rt| {
                rt.simulation.trainer_available()
                    && rt
                        .resources
                        .rules
                        .super_weapon_order
                        .iter()
                        .any(|id| trainer_superweapon_launchable(&rt.resources.rules, id).is_some())
            });
            if !has_any {
                ctx.panel.set_status(tr("VERA:CheatNoSupers"));
                return;
            }
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            match rt.simulation.trainer_grant_all_superweapons(&rt.resources.rules) {
                Ok(count) => {
                    ctx.panel
                        .set_status(tr_fill("VERA:CheatGrantedCount", &[("count", &count)]));
                }
                Err(err) => {
                    ctx.panel.set_status(trainer_error(err));
                }
            }
        }
        CheatPanelAction::ClearGrantedSuperweapons => {
            let has_granted = ctx
                .sim_runtime
                .runtime()
                .is_some_and(|rt| rt.simulation.has_any_trainer_granted_superweapon());
            if !has_granted {
                ctx.panel.set_status(tr("VERA:CheatNothingToClear"));
                return;
            }
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            match rt
                .simulation
                .trainer_clear_granted_superweapons(&rt.resources.rules)
            {
                Ok(count) => {
                    if let Some(armed) = ctx
                        .input
                        .targeting_mode()
                        .and_then(TargetingMode::as_super_weapon)
                        .map(str::to_owned)
                        && !is_local_superweapon_active(
                            &rt.simulation,
                            &rt.resources.rules,
                            &armed,
                        )
                    {
                        ctx.input.clear_targeting_mode();
                        ctx.input.armed_super_weapon_building_mut().clear();
                    }
                    ctx.panel
                        .set_status(tr_fill("VERA:CheatClearedCount", &[("count", &count)]));
                }
                Err(err) => {
                    ctx.panel.set_status(trainer_error(err));
                }
            }
        }
        CheatPanelAction::SetAiDifficulty {
            house_key,
            display_name,
            difficulty,
        } => {
            // Earlier actions in this queue may have changed the same house
            // since the panel was drawn.
            let Some(rt) = ctx.sim_runtime.home_runtime() else {
                return;
            };
            let current = match rt.simulation.trainer_ai_difficulty(&house_key) {
                Ok(current) => current,
                Err(err) => {
                    ctx.panel.set_status(trainer_error(err));
                    return;
                }
            };
            if current == difficulty {
                ctx.panel.set_status(tr_fill(
                    "VERA:CheatAlready",
                    &[
                        ("name", &display_name),
                        ("difficulty", &ai_difficulty_label(difficulty)),
                    ],
                ));
                return;
            }
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            // The entry returns the previous difficulty; report the one the player
            // just picked, which is also what the row will show.
            match rt.simulation.trainer_set_ai_difficulty(
                &house_key,
                difficulty,
                &rt.resources.rules,
            ) {
                Ok(_) => ctx.panel.set_status(tr_fill(
                    "VERA:CheatChanged",
                    &[
                        ("name", &display_name),
                        ("difficulty", &ai_difficulty_label(difficulty)),
                    ],
                )),
                Err(err) => ctx.panel.set_status(trainer_error(err)),
            }
        }
        CheatPanelAction::ArmMapSpawn {
            type_id,
            count,
            target_house,
            target_label,
        } => arm_cheat_map_spawn(
            ctx.sim_runtime,
            ctx.input,
            ctx.panel,
            type_id,
            count,
            target_house,
            target_label,
        ),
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
                ) => tr_fill(
                    "VERA:CheatSpawnFor",
                    &[
                        ("placed", &placed),
                        ("count", &requested),
                        ("unit", &type_id),
                        ("name", &label),
                    ],
                ),
                _ => format_spawn_result(result),
            };
            // An immediate At Base spawn supersedes any armed map placement;
            // a stray left-click must not deploy the pending group too.
            ctx.input.skirmish_spawn_slot_mut().take();
            if ctx.input.cheat_building_placement() {
                ctx.input.clear_targeting_mode();
            }
            ctx.panel.set_status(status);
        }
        CheatPanelAction::CancelMapSpawn => {
            if ctx.input.skirmish_spawn_slot_mut().take().is_some() {
                if ctx.input.cheat_building_placement() {
                    ctx.input.clear_targeting_mode();
                }
                ctx.input.tactical_mouse_mut().release();
                ctx.panel.set_status(tr("VERA:CheatSpawnCancelled"));
            } else if ctx
                .input
                .targeting_mode()
                .and_then(TargetingMode::as_super_weapon)
                .is_some()
            {
                ctx.input.clear_targeting_mode();
                ctx.input.armed_super_weapon_building_mut().clear();
                ctx.panel.set_status(tr("VERA:CheatTargetCancelled"));
            }
        }
        CheatPanelAction::ResetAll => {
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            let _ = rt.simulation.set_cheat_flags(CheatFlags::default());
            let _ = rt
                .simulation
                .trainer_clear_granted_superweapons(&rt.resources.rules);
            rt.simulation.apply_debug_tools(&rt.resources.rules);
            if !ctx.spectator_map_view {
                *ctx.sandbox_full_visibility = ctx.watching_whole_map;
            }
            *ctx.input.skirmish_spawn_slot_mut() = None;
            if ctx.input.cheat_building_placement() {
                ctx.input.clear_targeting_mode();
            }
            if let Some(armed) = ctx
                .input
                .targeting_mode()
                .and_then(TargetingMode::as_super_weapon)
                .map(str::to_owned)
                && !is_local_superweapon_active(&rt.simulation, &rt.resources.rules, &armed)
            {
                ctx.input.clear_targeting_mode();
                ctx.input.armed_super_weapon_building_mut().clear();
            }
            ctx.panel.set_status(tr("VERA:CheatResetDone"));
        }
        CheatPanelAction::ToggleRpc => {
            if ctx.cheat_rpc.is_running() {
                ctx.cheat_rpc.stop();
                ctx.cheat_rpc.disable_auto_start();
                ctx.panel.set_status(tr("VERA:CheatRpcStopped"));
            } else {
                start_rpc(ctx.cheat_rpc, ctx.panel);
            }
        }
        CheatPanelAction::CopyRpcToken => ctx.cheat_rpc.request_token_copy(),
    }
}

fn start_rpc(owner: &mut CheatRpcOwner, panel: &mut CheatPanelState) {
    if owner.start().is_ok() {
        panel.set_status(tr("VERA:CheatRpcStarted"));
    } else {
        owner.disable_auto_start();
        panel.set_status(tr("VERA:CheatRpcFailed"));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn service_cheat_rpc(
    facts: AdmissionFacts,
    sim_runtime: &mut SimHost,
    match_diagnostics: &mut MatchDiagnosticsState,
    input: &mut MatchInputState,
    sidebar_gadgets: &mut SidebarGadgetState,
    sandbox_full_visibility: &mut bool,
    watching_whole_map: bool,
    panel: &mut CheatPanelState,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    spectator_map_view: bool,
    cheat_rpc: &mut CheatRpcOwner,
) {
    if !cheat_rpc.is_running()
        && settings.cheat_rpc_default()
        && !cheat_rpc.auto_start_disabled()
    {
        start_rpc(cheat_rpc, panel);
    }
    let calls = cheat_rpc.drain_calls();
    if calls.is_empty() {
        return;
    }
    let mut ctx = CheatApplyContext {
        sim_runtime,
        match_diagnostics,
        input,
        sidebar_gadgets,
        sandbox_full_visibility,
        watching_whole_map,
        spectator_map_view,
        frame_stopped: facts.frame_stopped,
        session_mode: facts.session_mode,
        strings,
        panel,
        cheat_rpc,
    };
    for call in calls {
        if call.is_cancelled() {
            continue;
        }
        let result = execute_rpc_call(&mut ctx, call.method, &call.params);
        let _ = call.reply.send(protocol::format_response(&call.id, result));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn execute_rpc_call(
    ctx: &mut CheatApplyContext<'_>,
    method: protocol::RpcMethod,
    params: &serde_json::Value,
) -> Result<serde_json::Value, protocol::RpcError> {
    use protocol::{SERVER_ERROR, RpcError, spawn_cell, translate_action};
    use serde_json::json;

    match method {
        protocol::RpcMethod::Capabilities => Ok(protocol::RpcMethod::capabilities()),
        protocol::RpcMethod::MatchGetState => ctx
            .sim_runtime
            .runtime()
            .map(|rt| query::match_state(&rt.simulation))
            .ok_or_else(|| RpcError::new(SERVER_ERROR, "no active match")),
        protocol::RpcMethod::MatchGetHouses => ctx
            .sim_runtime
            .runtime()
            .map(|rt| query::match_houses(&rt.simulation))
            .ok_or_else(|| RpcError::new(SERVER_ERROR, "no active match")),
        protocol::RpcMethod::MatchGetEntities => ctx
            .sim_runtime
            .runtime()
            .ok_or_else(|| RpcError::new(SERVER_ERROR, "no active match"))
            .and_then(|rt| query::match_entities(&rt.simulation, params)),
        protocol::RpcMethod::MatchGetCatalog => ctx
            .sim_runtime
            .runtime()
            .ok_or_else(|| RpcError::new(SERVER_ERROR, "no active match"))
            .and_then(|rt| query::match_catalog(&rt.resources.rules, params)),
        protocol::RpcMethod::CheatSpawn if spawn_cell(params)?.is_some() => {
            rpc_spawn_at_cell(ctx, params)
        }
        _ => {
            let action = translate_action(method, params)?;
            if let CheatPanelAction::ToggleFlag { toggle, .. } = &action
                && let Some(desired) = params.get("on").and_then(serde_json::Value::as_bool)
                && let Some(rt) = ctx.sim_runtime.runtime()
                && toggle.is_set(&rt.simulation.cheat_flags()) == desired
            {
                return Ok(json!({ "status": "unchanged" }));
            }
            apply_action(ctx, action);
            Ok(json!({ "status": ctx.panel.status_message() }))
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn rpc_spawn_at_cell(
    ctx: &mut CheatApplyContext<'_>,
    params: &serde_json::Value,
) -> Result<serde_json::Value, protocol::RpcError> {
    use protocol::{INVALID_PARAMS, SERVER_ERROR, RpcError, spawn_cell};
    use serde_json::json;
    use crate::sim::skirmish_cheats::{MAX_SPAWN_COUNT, SkirmishCheat};

    match params.get("house") {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::String(house)) if house.is_empty() => {}
        Some(serde_json::Value::String(_)) => {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "house applies only to At Base spawns (omit x/y)",
            ));
        }
        _ => {
            return Err(RpcError::new(INVALID_PARAMS, "house must be a string"));
        }
    }
    let type_id = params
        .get("type_id")
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "type_id must be a non-empty string"))?
        .to_owned();
    let count = match params.get("count") {
        None | Some(serde_json::Value::Null) => 1_u16,
        Some(value) => value
            .as_u64()
            .and_then(|value| u16::try_from(value).ok())
            .filter(|count| (1..=MAX_SPAWN_COUNT).contains(count))
            .ok_or_else(|| {
                RpcError::new(INVALID_PARAMS, format!("count must be 1..={MAX_SPAWN_COUNT}"))
            })?,
    };
    let cell = spawn_cell(params)?.ok_or_else(|| RpcError::new(INVALID_PARAMS, "x and y required"))?;
    if let Some(rt) = ctx.sim_runtime.runtime()
        && crate::sim::skirmish_cheats::skirmish_placeable_type(
            &rt.resources.rules,
            &type_id,
            count,
        )
        .is_err()
    {
        return Err(RpcError::new(
            INVALID_PARAMS,
            "unknown type or invalid count for this match",
        ));
    }
    // Offline Campaign click-to-place spawns use the trainer path (the same as
    // the local panel), while offline Skirmish keeps the replay-recorded cheat.
    if ctx.session_mode == SessionMode::Campaign {
        if let Some(home) = ctx.sim_runtime.home_runtime()
            && let Err(error) = home.simulation.can_trainer_spawn_units(
                &type_id,
                count,
                Some(cell),
                None,
                &home.resources.rules,
            )
        {
            return Err(RpcError::new(SERVER_ERROR, error));
        }
        close_unmodified_recording(ctx);
        let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
            return Err(RpcError::new(SERVER_ERROR, "simulation busy"));
        };
        return match rt.simulation.trainer_spawn_units(
            &type_id,
            count,
            Some(cell),
            None,
            &rt.resources.rules,
        ) {
            Ok(crate::sim::skirmish_cheats::CheatEffect::Spawned {
                placed,
                requested,
                type_id,
            }) => Ok(json!({ "placed": placed, "requested": requested, "type_id": type_id })),
            Ok(_) => Err(RpcError::new(SERVER_ERROR, "unexpected cheat effect")),
            Err(error) => Err(RpcError::new(SERVER_ERROR, error)),
        };
    }
    let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Command) else {
        return Err(RpcError::new(SERVER_ERROR, "simulation busy"));
    };
    let cheat = SkirmishCheat::SpawnAt {
        type_id: type_id.clone(),
        count,
        cell,
    };
    // Recorded skirmish cheats go through the same replay log as a clicked
    // map placement; otherwise the replay would diverge from the live match.
    let result = match ctx.match_diagnostics.get_or_begin_replay(rt) {
        Some(log) => log.apply_skirmish_cheat(&mut rt.simulation, &rt.resources.rules, cheat),
        None => rt
            .simulation
            .apply_skirmish_cheat(&cheat, &rt.resources.rules),
    };
    match result {
        Ok(crate::sim::skirmish_cheats::CheatEffect::Spawned {
            placed,
            requested,
            type_id,
        }) => Ok(json!({ "placed": placed, "requested": requested, "type_id": type_id })),
        Ok(_) => Err(RpcError::new(SERVER_ERROR, "unexpected cheat effect")),
        Err(error) => Err(RpcError::new(SERVER_ERROR, error)),
    }
}

fn is_local_superweapon_active(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    sw_id: &str,
) -> bool {
    let Some(owner) = sim.session().current_house() else {
        return false;
    };
    let target_id = if let Some(sw) = rules.super_weapon(sw_id)
        && sw.post_click
    {
        let Some(pre_id) = sim.paired_pre_click_superweapon(rules, owner, sw) else {
            return false;
        };
        pre_id
    } else {
        let Some(type_id) = sim.interner().get(sw_id) else {
            return false;
        };
        type_id
    };
    sim.super_weapons()
        .get(&owner)
        .and_then(|weapons| weapons.get(&target_id))
        .is_some_and(|instance| instance.is_active())
}

fn armed_matches_or_pairs_with(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    armed: &str,
    sw_id: &str,
) -> bool {
    if armed.eq_ignore_ascii_case(sw_id) {
        return true;
    }
    let Some(owner) = sim.session().current_house() else {
        return false;
    };
    let Some(armed_sw) = rules.super_weapon(armed) else {
        return false;
    };
    sim.paired_pre_click_superweapon(rules, owner, armed_sw)
        .is_some_and(|pre_id| sim.interner().resolve(pre_id).eq_ignore_ascii_case(sw_id))
}

fn trainer_error(err: DebugToolsError) -> String {
    tr(match err {
        DebugToolsError::Unavailable => "VERA:CheatDenied",
        DebugToolsError::NoLocalHouse => "VERA:CheatNoPlayer",
        DebugToolsError::NotAiHouse => "VERA:CheatNotComputer",
        DebugToolsError::UnknownHouse => "VERA:CheatUnknownPlayer",
    })
}

fn summarize_flags(flags: CheatFlags) -> String {
    let mut active = CheatToggle::ALL
        .into_iter()
        .chain([CheatToggle::InstantSuperweapons])
        .filter(|toggle| toggle.is_set(&flags))
        .map(CheatToggle::label)
        .collect::<Vec<_>>();
    if flags.infinite_ore {
        active.push(tr("VERA:CheatOre"));
    }
    if flags.ai_income_pct.is_some() {
        active.push(tr("VERA:CheatIncome"));
    }
    if flags.auto_repair {
        active.push(tr("VERA:CheatRepair"));
    }
    if flags.damage_scale > 1 {
        let mut msg = tr_fill("VERA:CheatMultiplier", &[("scale", &flags.damage_scale)]);
        if !active.is_empty() {
            msg.push_str(" | ");
            msg.push_str(&active.join(", "));
        }
        return msg;
    }
    if active.is_empty() {
        tr("VERA:CheatAllOff")
    } else {
        tr_fill("VERA:CheatActive", &[("list", &active.join(", "))])
    }
}

pub fn format_spawn_result(result: Result<CheatEffect, &'static str>) -> String {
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

#[cfg(all(test, tests_app_input_d_z))]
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
    fn viewer_gifts_menu_and_shortcut_only_admit_a_playable_offline_skirmish() {
        let base = base_facts();
        let (host, _) = test_host_with_human_house();
        let available = |facts| viewer_gifts_available(&GameScreen::InGame, facts, &host);
        assert_eq!(
            available(base),
            crate::app::cheat_panel::streamer::SUPPORTED
        );
        assert!(!viewer_gifts_available(&GameScreen::Loading, base, &host));
        for session_mode in [
            SessionMode::Campaign,
            SessionMode::Lan,
            SessionMode::Wol,
            SessionMode::Other,
        ] {
            assert!(!available(AdmissionFacts {
                session_mode,
                ..base
            }));
        }
        assert!(!available(AdmissionFacts {
            live_network_active: true,
            ..base
        }));
        assert!(!available(AdmissionFacts {
            replay_playback: true,
            ..base
        }));
        assert!(!available(AdmissionFacts {
            watching_active: true,
            ..base
        }));
        assert!(!available(AdmissionFacts {
            scenario_exiting: true,
            ..base
        }));
        assert!(!available(AdmissionFacts {
            frame_stopped: true,
            ..base
        }));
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
    fn pause_menu_toggle_preserves_panel_on_escape_and_rechecks_cheat_permission() {
        let mut profile = RetailOptionsProfile::default();
        profile.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::AllowCheats,
            true,
        );
        let screen = GameScreen::InGame;
        let mut panel = CheatPanelState::new();
        let facts = base_facts();
        assert!(!toggle_open(&screen, facts, &mut panel, &profile));
        panel.set_admitted(true);
        assert!(toggle_open(&screen, facts, &mut panel, &profile));
        assert!(panel.is_open());
        if crate::app::cheat_panel::USE_PAUSE_MENU {
            assert!(!key_escape(&mut panel, false));
            assert!(panel.is_open());
        }
        assert!(toggle_open(&screen, facts, &mut panel, &profile));
        assert!(!panel.is_open());
        let network = AdmissionFacts { live_network_active: true, ..facts };
        assert!(!toggle_open(&screen, network, &mut panel, &profile));
        panel.enable_cheats(false);
        assert!(!toggle_open(&screen, facts, &mut panel, &profile));
        assert!(!panel.is_open());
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
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(sim)));
        (host, owner)
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn viewer_gifts_require_a_living_local_player_even_in_an_offline_match() {
        let available =
            |host: &SimHost| viewer_gifts_available(&GameScreen::InGame, base_facts(), host);
        let (mut host, owner) = test_host_with_human_house();
        assert!(available(&host));
        host.write_sim(SimWrite::Debug)
            .unwrap()
            .simulation
            .session_mut_for_test()
            .install_observer_houses_for_test(vec![owner]);
        assert!(!available(&host));
        host.write_sim(SimWrite::Debug)
            .unwrap()
            .simulation
            .session_mut_for_test()
            .install_observer_houses_for_test(Vec::new());
        assert!(available(&host));
        host.write_sim(SimWrite::Debug)
            .unwrap()
            .simulation
            .houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .seat_stand_in_for_test();
        assert!(!available(&host));
        let (mut host, owner) = test_host_with_human_house();
        host.write_sim(SimWrite::Debug)
            .unwrap()
            .simulation
            .houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_is_defeated_for_test(true);
        assert!(!available(&host));
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn viewer_gifts_requested_in_play_open_once_without_enabling_cheats_or_the_next_match() {
        let (mut host, _) = test_host_with_human_house();
        let mut panel = CheatPanelState::new();
        let mut rpc = CheatRpcOwner::default();
        let mut service = |panel: &mut CheatPanelState, spectator| {
            sync_sim_and_drain(
                &GameScreen::InGame,
                base_facts(),
                &mut host,
                &mut MatchDiagnosticsState::default(),
                &mut MatchInputState::new(Default::default()),
                &mut SidebarGadgetState::default(),
                &mut false,
                false,
                panel,
                &Strings::new(None),
                &RetailOptionsProfile::default(),
                false,
                spectator,
                &mut rpc,
            );
            assert!(!panel.cheats_enabled() && !panel.toggle_open() && !rpc.is_running());
            panel.take_dashboard_request()
        };
        assert!(!service(&mut panel, false));
        panel.open_gifts_for_match();
        assert!(service(&mut panel, false));
        assert!(panel.gifts_enabled());
        assert!(!service(&mut panel, false));
        panel.open_gifts_for_match();
        assert!(service(&mut panel, false));
        assert!(!service(&mut panel, true));
        assert!(!panel.gifts_enabled());
        panel.reset_for_new_match();
        assert!(!service(&mut panel, false));
        assert!(!panel.gifts_enabled());
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn viewer_gifts_validate_destinations_before_closing_replay_and_never_unlock_cheats() {
        use crate::app::cheat_panel::streamer::Spawn;
        use crate::map::{playfield::PlayfieldBounds, waypoints::Waypoint};
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::{
            house_state::HouseState,
            runtime::{SimResources, SimRuntime},
            world::Simulation,
        };
        let mut sim = Simulation::new();
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        let owner = sim.intern("Allies");
        let ai = sim.intern("Computer1");
        sim.register_house(HouseState::new(owner, 0, None, true, 500, 10));
        sim.register_house(HouseState::new(ai, 1, None, false, 500, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::test_retail_clear_grid(128, 128),
        );
        sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_normalized_local_size(
            64, 2, 2, 60, 60,
        )));
        sim.install_waypoints(
            &[(
                1,
                Waypoint {
                    index: 1,
                    rx: 64,
                    ry: 64,
                },
            )]
            .into(),
        );
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=5\nSpeedType=Track\n\
             MovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [Clear]\nTrack=100%\n",
        ))
        .unwrap();
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources {
                rules,
                ..SimResources::empty()
            }),
        }));
        let mut profile = RetailOptionsProfile::default();
        profile.apply_ini(&IniFile::from_str(
            "[VERA]\nViewerGifts=yes\nCheatRpc=yes\n",
        ));
        let mut diag = MatchDiagnosticsState::default();
        let mut panel = CheatPanelState::new();
        let mut rpc = CheatRpcOwner::default();
        let service = |facts,
                       host: &mut SimHost,
                       panel: &mut CheatPanelState,
                       diag: &mut MatchDiagnosticsState,
                       rpc: &mut CheatRpcOwner| {
            sync_sim_and_drain(
                &GameScreen::InGame,
                facts,
                host,
                diag,
                &mut MatchInputState::new(Default::default()),
                &mut SidebarGadgetState::default(),
                &mut false,
                false,
                panel,
                &Strings::new(None),
                &profile,
                false,
                false,
                rpc,
            )
        };
        let base = base_facts();
        assert!(service(base, &mut host, &mut panel, &mut diag, &mut rpc));
        assert!(panel.gifts_enabled());
        assert!(!panel.cheats_enabled() && !panel.toggle_open());
        assert!(
            diag.get_or_begin_replay(host.home_runtime().unwrap())
                .is_some()
        );
        let valid = Spawn {
            gift: "Rose".into(),
            effect: crate::app::cheat_panel::streamer::Effect::Units,
            rival: None,
            wave: false,
            test: false,
            player: 1,
            unit: "MTNK".into(),
            count: 5,
            target_house: Some("Computer1".into()),
            waypoint: Some(1),
        };
        let before = host.world_generation();
        panel.queue_action(CheatPanelAction::ToggleRpc);
        panel.queue_action(CheatPanelAction::SetCredits(123456));
        panel.queue_action(CheatPanelAction::StreamSpawn(Spawn {
            unit: "NukeSpecial".into(),
            ..valid.clone()
        }));
        panel.queue_action(CheatPanelAction::StreamSpawn(Spawn {
            waypoint: Some(2),
            ..valid.clone()
        }));
        panel.queue_action(CheatPanelAction::StreamSpawn(Spawn {
            target_house: Some("Missing".into()),
            ..valid.clone()
        }));
        assert!(service(base, &mut host, &mut panel, &mut diag, &mut rpc));
        assert_eq!(host.world_generation(), before);
        assert!(!rpc.is_running());
        assert!(diag.replay_log().is_some());
        assert!(!host.home_runtime().unwrap().simulation.trainer_modified());
        panel.queue_action(CheatPanelAction::StreamSpawn(valid.clone()));
        assert!(service(base, &mut host, &mut panel, &mut diag, &mut rpc));
        let sim = &host.home_runtime().unwrap().simulation;
        assert!(sim.trainer_modified());
        assert_eq!(
            sim.entities()
                .iter_with_core()
                .filter(|(_, e, _)| e.owner() == ai)
                .count(),
            5
        );
        assert_eq!(
            sim.entities()
                .iter_with_core()
                .filter(|(_, e, _)| e.owner() == owner)
                .count(),
            0
        );
        assert!(diag.replay_log().is_none());
        assert!(
            diag.get_or_begin_replay(host.home_runtime().unwrap())
                .is_none()
        );
        for blocked in [
            AdmissionFacts {
                session_mode: SessionMode::Campaign,
                ..base
            },
            AdmissionFacts {
                session_mode: SessionMode::Wol,
                ..base
            },
            AdmissionFacts {
                session_mode: SessionMode::Lan,
                ..base
            },
            AdmissionFacts {
                watching_active: true,
                ..base
            },
            AdmissionFacts {
                live_network_active: true,
                ..base
            },
            AdmissionFacts {
                scenario_exiting: true,
                ..base
            },
            AdmissionFacts {
                replay_playback: true,
                ..base
            },
        ] {
            assert!(service(base, &mut host, &mut panel, &mut diag, &mut rpc));
            panel.queue_action(CheatPanelAction::StreamSpawn(valid.clone()));
            assert!(!service(
                blocked, &mut host, &mut panel, &mut diag, &mut rpc
            ));
            assert!(!panel.gifts_enabled() && !panel.has_pending_actions());
            assert_eq!(
                host.home_runtime()
                    .unwrap()
                    .simulation
                    .entities()
                    .iter_with_core()
                    .count(),
                5
            );
        }
    }

    #[test]
    fn queued_ai_changes_use_the_live_difficulty_before_the_panel_refreshes() {
        use crate::sim::house_state::{HouseDifficulty, HouseState};
        let (mut host, _) = test_host_with_human_house();
        let sim = &mut host.write_sim(SimWrite::Debug).unwrap().simulation;
        let computer = sim.intern("Computer1");
        sim.register_house(HouseState::new(computer, 1, None, false, 0, 10));
        let mut profile = RetailOptionsProfile::default();
        profile.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::AllowCheats,
            true,
        );
        let mut panel = CheatPanelState::new();
        panel.set_admitted(true);
        panel.sync_snapshot(CheatPanelSnapshot {
            ai_computers: vec![AiComputerEntry {
                house_key: "Computer1".to_owned(),
                display_name: "AI #1".to_owned(),
                color_rgb: [0; 3],
                difficulty: HouseDifficulty::Normal,
            }],
            ..Default::default()
        });
        for difficulty in [HouseDifficulty::Hard, HouseDifficulty::Normal] {
            panel.queue_action(CheatPanelAction::SetAiDifficulty {
                house_key: "Computer1".to_owned(),
                display_name: "AI #1".to_owned(),
                difficulty,
            });
        }
        let mut visible = false;
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base_facts(),
            &mut host,
            &mut MatchDiagnosticsState::default(),
            &mut MatchInputState::new(Default::default()),
            &mut SidebarGadgetState::default(),
            &mut visible,
            false,
            &mut panel,
            &Strings::new(None),
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        let sim = &host.home_runtime().unwrap().simulation;
        assert!(sim.trainer_modified(), "the first change was applied");
        assert_eq!(sim.houses()[&computer].difficulty(), HouseDifficulty::Normal);
    }

    #[test]
    fn steady_frames_never_bump_world_generation_and_queued_actions_drain_cleanly() {
        use crate::app::cheat_panel::CheatToggle;
        let (mut host, owner) = test_host_with_human_house();
        let mut diag = MatchDiagnosticsState::default();
        let mut input = MatchInputState::new(Default::default());
        let mut gadgets = SidebarGadgetState::default();
        let strings = Strings::new(None);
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
                &mut gadgets,
                &mut vis,
                false,
                &mut panel,
                &strings,
                &profile,
                false,
                false,
                &mut CheatRpcOwner::default(),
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
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        let gen_lan = host.world_generation();
        for _ in 0..3 {
            assert!(!sync_sim_and_drain(
                &GameScreen::InGame,
                lan,
                &mut host,
                &mut diag,
                &mut input,
                &mut gadgets,
                &mut vis,
                false,
                &mut panel,
                &strings,
                &profile,
                false,
                false,
                &mut CheatRpcOwner::default(),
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
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        let gen_offline = host.world_generation();
        for _ in 0..3 {
            assert!(sync_sim_and_drain(
                &GameScreen::InGame,
                base,
                &mut host,
                &mut diag,
                &mut input,
                &mut gadgets,
                &mut vis,
                false,
                &mut panel,
                &strings,
                &profile,
                false,
                false,
                &mut CheatRpcOwner::default(),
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
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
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
    fn build_house_snapshot_orders_spawn_houses_and_lists_only_living_ai() {
        use crate::sim::house_state::{HouseDifficulty, HouseState};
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
        let snapshot = build_house_snapshot(&sim, rules, &colors, &strings, Some(me));
        let keys: Vec<&str> = snapshot
            .spawn_houses
            .iter()
            .map(|h| h.house_key.as_str())
            .collect();
        assert_eq!(keys, vec!["Allies", "Soviet", "Neutral"]);
        assert!(snapshot.spawn_houses[0].is_local);
        assert!(!snapshot.spawn_houses[1].is_local);
        assert!(!snapshot.spawn_houses[2].is_local);

        // Human, neutral, Special and defeated houses never reach the AI tab.
        let ai_keys: Vec<&str> = snapshot
            .ai_computers
            .iter()
            .map(|h| h.house_key.as_str())
            .collect();
        assert_eq!(ai_keys, vec!["Soviet"]);
        assert_eq!(snapshot.ai_computers[0].difficulty, HouseDifficulty::Normal);
    }

    #[test]
    fn build_house_snapshot_repeated_house_fallback_uses_stored_name() {
        use crate::sim::house_state::{HouseState, HouseUiName};
        use crate::sim::world::Simulation;
        let mut sim = Simulation::new();
        let duplicate = sim.intern("\0HOUSE:1:RefundOwner");
        let mut house = HouseState::new(duplicate, 0, None, true, 5000, 10);
        house.initialize_scenario_name("RefundOwner");
        house.set_ui_name_for_test(HouseUiName::Csf("MISSING_HOUSE_UI_NAME".to_owned()));
        sim.register_house(house);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(duplicate));
        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        let colors = HouseColorMap::default();
        let strings = Strings::new(None);
        let snapshot = build_house_snapshot(&sim, rules, &colors, &strings, Some(duplicate));
        let listed = snapshot
            .spawn_houses
            .iter()
            .find(|h| h.house_key == "\0HOUSE:1:RefundOwner")
            .expect("repeated House remains selectable by its internal key");
        assert_eq!(listed.display_name, "Me (RefundOwner)");
        assert!(!snapshot.spawn_houses.iter().any(|h| h.display_name.contains("HOUSE:")));
    }

    #[test]
    fn admission_loss_clears_armed_spawn_and_rejected_base_spawn_stays_unmodified() {
        let (mut host, _owner) = test_host_with_human_house();
        let mut diag = MatchDiagnosticsState::default();
        let mut input = MatchInputState::new(Default::default());
        let mut gadgets = SidebarGadgetState::default();
        let strings = Strings::new(None);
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
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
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
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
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
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert!(input.skirmish_spawn().is_none());
    }

    #[test]
    fn superweapon_fire_grant_revoke_clear_and_reset_runtime_flow() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::world::Simulation;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "\
[SuperWeaponTypes]
0=NukeSpecial
1=ChronoSphereSpecial
2=ChronoWarpSpecial
[NukeSpecial]
Name=Nuclear Missile
Type=MultiMissile
Action=Nuke
RechargeTime=5
[ChronoSphereSpecial]
Name=Chronosphere
Type=ChronoSphere
Action=ChronoSphere
PreClick=yes
RechargeTime=5
[ChronoWarpSpecial]
Name=Chrono Warp
Type=ChronoWarp
Action=ChronoWarp
PostClick=yes
PreDependent=ChronoSphere
RechargeTime=1
",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.intern("Allies");
        sim.register_house(HouseState::new(owner, 0, None, true, 5_000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(crate::sim::runtime::SimResources {
                rules,
                ..crate::sim::runtime::SimResources::empty()
            }),
        };
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(runtime));

        let mut diag = MatchDiagnosticsState::default();
        let mut input = MatchInputState::new(Default::default());
        let mut gadgets = SidebarGadgetState::default();
        let strings = Strings::new(None);
        let mut vis = false;
        let mut panel = CheatPanelState::new();
        let mut profile = RetailOptionsProfile::default();
        profile.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::AllowCheats,
            true,
        );
        let base = base_facts();

        // Admit panel.
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));

        // 1. No-op Revoke and Clear do not take a write lock or mark trainer_modified.
        let gen0 = host.world_generation();
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::RevokeSuperweapon {
                sw_id: "NukeSpecial".to_owned(),
            },
        );
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::ClearGrantedSuperweapons,
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert_eq!(host.world_generation(), gen0);
        assert!(!host.runtime().unwrap().simulation.trainer_modified());

        // 2. FireSuperweapon grants one-time Nuke, clears repair/sell & selection,
        // and arms TargetingMode::SuperWeapon("NukeSpecial").
        gadgets.repair_mode_on = true;
        input.replace_selection_order(vec![42], false);
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::FireSuperweapon {
                sw_id: "NukeSpecial".to_owned(),
            },
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert!(!gadgets.repair_mode_on);
        assert!(input.selection_order().is_empty());
        assert_eq!(
            input
                .targeting_mode()
                .and_then(TargetingMode::as_super_weapon),
            Some("NukeSpecial")
        );
        let sim_ref = &host.runtime().unwrap().simulation;
        let nuke_id = sim_ref.interner().get("NukeSpecial").unwrap();
        let nuke_inst = sim_ref.super_weapons().get(&owner).unwrap().get(&nuke_id).unwrap();
        assert!(nuke_inst.is_active() && nuke_inst.is_ready() && nuke_inst.is_one_time());

        // 3. FireSuperweapon on PreClick ChronoSphere grants permanently (!one_time)
        // so stage 1 does not deactivate before ChronoWarp stage 2.
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::FireSuperweapon {
                sw_id: "ChronoSphereSpecial".to_owned(),
            },
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert_eq!(
            input
                .targeting_mode()
                .and_then(TargetingMode::as_super_weapon),
            Some("ChronoSphereSpecial")
        );
        let sim_ref = &host.runtime().unwrap().simulation;
        let chrono_id = sim_ref.interner().get("ChronoSphereSpecial").unwrap();
        let chrono_inst = sim_ref
            .super_weapons()
            .get(&owner)
            .unwrap()
            .get(&chrono_id)
            .unwrap();
        assert!(chrono_inst.is_active() && chrono_inst.is_ready() && !chrono_inst.is_one_time());

        // 4. ResetAll clears granted superweapons and drops the armed cursor.
        handle_input_action(&host, &mut input, &mut panel, CheatPanelAction::ResetAll);
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert!(input.targeting_mode().is_none());
        assert!(!host.runtime().unwrap().simulation.has_any_trainer_granted_superweapon());

        // 5. Revoking AllowCheats mid-match clears an armed trainer superweapon cursor.
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::FireSuperweapon {
                sw_id: "NukeSpecial".to_owned(),
            },
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert_eq!(
            input
                .targeting_mode()
                .and_then(TargetingMode::as_super_weapon),
            Some("NukeSpecial")
        );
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
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert!(input.targeting_mode().is_none());
        // Building-less Nuke deactivated immediately on AllowCheats-off without waiting for a tick.
        let sim_ref = &host.runtime().unwrap().simulation;
        let nuke_id = sim_ref.interner().get("NukeSpecial").unwrap();
        assert!(
            !sim_ref
                .super_weapons()
                .get(&owner)
                .unwrap()
                .get(&nuke_id)
                .unwrap()
                .is_active()
        );
    }

    #[test]
    fn chronowarp_stage2_revoke_clears_trainer_and_preserves_building_owned_warp() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::world::Simulation;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "\
[SuperWeaponTypes]
0=NukeSpecial
1=IronCurtainSpecial
2=LightningStormSpecial
3=ChronoSphereSpecial
4=ChronoWarpSpecial
5=InstantSpecial
[BuildingTypes]
0=GACSPH
[NukeSpecial]
Name=Nuclear Missile
Type=MultiMissile
Action=Nuke
RechargeTime=5
[IronCurtainSpecial]
Name=Iron Curtain
Type=IronCurtain
Action=IronCurtain
RechargeTime=5
[LightningStormSpecial]
Name=Lightning Storm
Type=LightningStorm
Action=LightningStorm
RechargeTime=5
[ChronoSphereSpecial]
Name=Chronosphere
Type=ChronoSphere
Action=ChronoSphere
PreClick=yes
RechargeTime=5
[ChronoWarpSpecial]
Name=Chrono Warp
Type=ChronoWarp
Action=ChronoWarp
PostClick=yes
PreDependent=ChronoSphere
RechargeTime=1
[InstantSpecial]
Name=Instant Power
Type=PsychicReveal
Action=None
RechargeTime=1
[GACSPH]
Name=Chronosphere
Strength=1000
SuperWeapon=ChronoSphereSpecial
",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.intern("Allies");
        sim.register_house(HouseState::new(owner, 0, None, true, 5_000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(crate::sim::runtime::SimResources {
                rules,
                ..crate::sim::runtime::SimResources::empty()
            }),
        };
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(runtime));

        let mut diag = MatchDiagnosticsState::default();
        let mut input = MatchInputState::new(Default::default());
        let mut gadgets = SidebarGadgetState::default();
        let strings = Strings::new(None);
        let mut vis = false;
        let mut panel = CheatPanelState::new();
        let mut profile = RetailOptionsProfile::default();
        profile.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::AllowCheats,
            true,
        );
        let base = base_facts();
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));

        // 1. Trainer grants ChronoSphere, stage 2 arms ChronoWarpSpecial, then Revoke
        // on ChronoSphereSpecial clears ChronoWarpSpecial immediately.
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::GrantSuperweapon {
                sw_id: "ChronoSphereSpecial".to_owned(),
            },
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        input.arm_super_weapon("ChronoWarpSpecial");
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::RevokeSuperweapon {
                sw_id: "ChronoSphereSpecial".to_owned(),
            },
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert!(
            input.targeting_mode().is_none(),
            "revoking trainer ChronoSphere must also disarm paired ChronoWarpSpecial"
        );

        // 2. Clearing an unrelated trainer Nuke while aiming a building-owned
        // ChronoWarpSpecial must NOT clear the legitimate ChronoWarpSpecial cursor.
        {
            let rt = host.write_sim(SimWrite::Debug).unwrap();
            let csph_type = rt.simulation.intern("GACSPH");
            let (bld, mut bld_hot) = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                1,
                10,
                10,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(1000),
                csph_type,
                crate::map::entities::EntityCategory::Structure,
                0,
                1,
                false,
            );
            bld_hot
                .status_mut_for_test()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(false);
            rt.simulation
                .entities_mut_for_test()
                .insert_pair((bld, bld_hot));
            rt.simulation.append_house_base_building_for_test(1);
            let sphere_id = rt.simulation.intern("ChronoSphereSpecial");
            let _ = rt
                .simulation
                .trainer_grant_superweapon("ChronoSphereSpecial", false, &rt.resources.rules);
            let _ = rt
                .simulation
                .trainer_revoke_superweapon("ChronoSphereSpecial", &rt.resources.rules);
            assert!(
                rt.simulation
                    .super_weapons()
                    .get(&owner)
                    .unwrap()
                    .get(&sphere_id)
                    .unwrap()
                    .is_active(),
                "building-owned ChronoSphere stays active"
            );
        }
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::GrantSuperweapon {
                sw_id: "NukeSpecial".to_owned(),
            },
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        input.arm_super_weapon("ChronoWarpSpecial");
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::ClearGrantedSuperweapons,
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert_eq!(
            input
                .targeting_mode()
                .and_then(TargetingMode::as_super_weapon),
            Some("ChronoWarpSpecial"),
            "clearing unrelated trainer Nuke must preserve building-backed ChronoWarpSpecial"
        );

        // 3. Action=None superweapon launches immediately without arming a targeting cursor.
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::FireSuperweapon {
                sw_id: "InstantSpecial".to_owned(),
            },
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut CheatRpcOwner::default(),
        ));
        assert!(
            input.targeting_mode().is_none(),
            "Action=None superweapon must launch immediately instead of arming a cursor"
        );
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn cheat_rpc_auto_start_and_offline_gate_controls_the_listener() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::Simulation;
        use serde_json::json;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "\
[General]
CreditTicks=1
[HouseTypes]
0=Allies
[Allies]
Name=Allies
Color=00FFFF
",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.intern("Allies");
        sim.register_house(HouseState::new(owner, 0, None, true, 5_000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources {
                rules,
                ..SimResources::empty()
            }),
        };
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(runtime));
        let mut diag = MatchDiagnosticsState::default();
        let mut input = MatchInputState::new(Default::default());
        let mut gadgets = SidebarGadgetState::default();
        let mut vis = false;
        let mut panel = CheatPanelState::new();
        let strings = Strings::new(None);
        let mut profile = RetailOptionsProfile::default();
        profile.apply_ini(&IniFile::from_str("[VERA]\nSkirmishCheats=yes\nCheatRpc=yes\n"));
        assert!(profile.cheat_rpc_default());
        let mut cheat_rpc = CheatRpcOwner::default();
        let base = base_facts();

        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut gadgets,
            &mut vis,
            false,
            &mut panel,
            &strings,
            &profile,
            false,
            false,
            &mut cheat_rpc,
        ));
        assert!(cheat_rpc.is_running());
        let endpoint = cheat_rpc.endpoint().unwrap();
        assert!(endpoint.ip().is_loopback() && endpoint.port() != 0);
        assert_eq!(panel.snapshot().rpc_endpoint, Some(endpoint));
        assert!(cheat_rpc.copy_token_if_requested(|_| panic!("automatic copy")).is_none());

        // Game-thread execution reads the live simulation and routes writes
        // through the same CheatPanelAction authority as the local panel.
        let mut ctx = CheatApplyContext {
            sim_runtime: &mut host,
            match_diagnostics: &mut diag,
            input: &mut input,
            sidebar_gadgets: &mut gadgets,
            sandbox_full_visibility: &mut vis,
            watching_whole_map: false,
            spectator_map_view: false,
            frame_stopped: false,
            session_mode: SessionMode::Skirmish,
            strings: &strings,
            panel: &mut panel,
            cheat_rpc: &mut cheat_rpc,
        };
        let capabilities = execute_rpc_call(&mut ctx, protocol::RpcMethod::Capabilities, &json!({}))
            .expect("capabilities");
        assert_eq!(capabilities["protocol"], "jsonrpc-2.0");
        let state = execute_rpc_call(&mut ctx, protocol::RpcMethod::MatchGetState, &json!({}))
            .expect("state");
        assert_eq!(state["local_player"], "Allies");
        assert_eq!(state["houses"][0]["credits"], 5_000);
        execute_rpc_call(
            &mut ctx,
            protocol::RpcMethod::CheatAddCredits,
            &json!({ "amount": 1000 }),
        )
        .expect("add credits");
        let state = execute_rpc_call(&mut ctx, protocol::RpcMethod::MatchGetState, &json!({}))
            .expect("state after credits");
        assert_eq!(state["houses"][0]["credits"], 6_000);

        apply_action(&mut ctx, CheatPanelAction::CopyRpcToken);
        assert_eq!(
            ctx.cheat_rpc.copy_token_if_requested(|token| {
                token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
            }),
            Some(true)
        );
        assert!(ctx.cheat_rpc.copy_token_if_requested(|_| panic!("repeat copy")).is_none());
        apply_action(&mut ctx, CheatPanelAction::CopyRpcToken);
        // Losing offline admission closes the port even while the panel is hidden.
        assert!(!sync_sim_and_drain(
            &GameScreen::InGame,
            AdmissionFacts {
                live_network_active: true,
                ..base
            },
            ctx.sim_runtime,
            ctx.match_diagnostics,
            ctx.input,
            ctx.sidebar_gadgets,
            ctx.sandbox_full_visibility,
            false,
            ctx.panel,
            ctx.strings,
            &profile,
            false,
            false,
            ctx.cheat_rpc,
        ));
        assert!(!cheat_rpc.is_running());
        assert!(panel.snapshot().rpc_endpoint.is_none());
        assert!(cheat_rpc.copy_token_if_requested(|_| panic!("stale copy")).is_none());
    }
}
