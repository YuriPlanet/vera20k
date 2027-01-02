//! BC/BD and C2/C9 commands after the shared window/control input owner
//! admits them.

#[cfg(all(test, tests_app_online))]
mod map_selection_tests;
mod start;
use super::*;
use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
use crate::app::frontend::online_owners::{
    MultiplayerSetupOwner, OnlineRoomPrefsOwner, WolArtOwner,
};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::lan_service::LanService;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{
    MatchSession, NetworkRowKind, PeerChoicesChange, SessionMode,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_lan::ChatTargets;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::shell_network_setup::view::SetupViewContext;
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolVisit;
use crate::app::shell_wol::lobby::WolLobbyGlobals;
use crate::app::strings::Strings;
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition, LaunchTeam};
use crate::ui::multiplayer_setup::*;
use crate::util::play_profiles::{
    CRATE_COUNT_STEPS, CRATE_REGEN_STEPS, TIBERIUM_PERCENT_STEPS, step_value,
};
use crate::ui::shell::controller::DialogController;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::util::config::GameConfig;
use anyhow::Context;
pub use start::begin_external_lan_go;
pub(super) use start::request_campaign_start;

#[derive(Debug, PartialEq, Eq)]
enum AiDraft {
    Command,
    PathHelp,
    Unavailable,
}

/// Classify private input before either room can send chat. A pasted absolute
/// path can reach the ordinary chat length limit before its extension.
fn local_ai_draft(text: &str, lan: bool) -> Option<AiDraft> {
    let word = text.split_whitespace().next()?;
    let command = word.eq_ignore_ascii_case("/ai");
    let path = text.trim().trim_matches('"');
    let absolute = word.trim_start_matches('"').strip_prefix('/').is_some_and(|tail| tail.contains('/'))
        || path.starts_with(r"\\")
        || path.as_bytes().get(1) == Some(&b':') && matches!(path.as_bytes().get(2), Some(b'/' | b'\\'));
    let wasm = path.to_ascii_lowercase().ends_with(".wasm") && path.contains(['/', '\\']);
    if !command && !absolute && !wasm {
        return None;
    }
    Some(if !lan {
        AiDraft::Unavailable
    } else if word == "/ai" {
        AiDraft::Command
    } else {
        AiDraft::PathHelp
    })
}

/// Plain-data transition requested by [`apply_action`] for `online_driver::setup`
/// (`Layer::Entry`) to perform.
#[must_use = "a setup action outcome runs only when online_driver::setup applies it"]
pub enum SetupActionOutcome {
    None,
    LeaveBack(SetupDialog),
    ChooseMap(SetupDialog),
    OpenPageDialog,
}

/// Frozen network match start payload ready for `loading::pump::begin_loading`.
pub struct PreparedNetworkStart {
    pub startup: crate::app::match_bootstrap::LoadingStartup,
    pub accepted_random_map: Option<crate::app::shell_random_map::AcceptedRandomMapLaunch>,
    pub guest_staging: Option<crate::app::shell_random_map::AcceptedRmgStartStaging>,
}

/// While C2's StartGame request is pending (`00B77E28`), its proc skips
/// checkboxes and sliders (`0x78F823`), and Back, ChooseMap and every
/// row combo test the same flag (`0x790C5B`, `0x791033`, `0x791075`,
/// `0x791097`, `0x790D12`). VERA's online host holds the same edits, and its
/// room's own, from its Start click while the guests accept the final
/// settings. It may still leave then, or `kick` a guest from its Player list:
/// either cancels that start, so a stalled guest need not hold the room to
/// the start's deadline.
fn held_while_starting(phase: StartPhase, action: &SetupAction, kick: bool) -> bool {
    match action {
        SetupAction::Back => phase.submitted(),
        SetupAction::Select { .. } if kick => phase.submitted(),
        SetupAction::ChooseMap
        | SetupAction::UseMission(_)
        | SetupAction::Select { .. }
        | SetupAction::Toggle { .. }
        | SetupAction::Trackbar { .. }
        | SetupAction::Join { .. }
        | SetupAction::DropRow { .. }
        | SetupAction::LanAutomation(_)
        | SetupAction::Lobby => phase.in_progress(),
        _ => false,
    }
}

/// The host's Player list puts Open, Closed, Open Observer or an AI on a
/// guest's row, which kicks the guest (`select`).
fn kicks_guest(
    renderer: &RendererState,
    ctx: &SetupViewContext<'_>,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    action: &SetupAction,
) -> bool {
    let SetupAction::Select { control, value } = *action else {
        return false;
    };
    // 0 keeps the guest; the other two move it.
    !matches!(value, 0 | MOVE_TO_SPECTATORS | GIVE_SEAT)
        && matches!(SetupColumn::decode(control), Some((SetupColumn::Player, _)))
        && super::view(
            renderer,
            ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
        .and_then(|view| view.combo(control).map(|combo| combo.row))
        .is_some_and(|row| guest_on_row(ctx.session, row).is_some())
}

/// The guest, not the host itself, on a host's row, with its team.
fn guest_on_row(session: &MatchSession, row: u8) -> Option<(usize, LaunchTeam)> {
    let launch = session.network_setup().filter(|_| session.host())?;
    launch
        .humans
        .iter()
        .enumerate()
        .find(|(index, human)| {
            *index != launch.local_player_index && human.raw_slot_index == Some(row)
        })
        .map(|(index, human)| (index, human.slot.team))
}

fn back_action(
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &ShellLayout,
    maps: &Maps,
    lan_service: &mut Option<LanService>,
    session: &MatchSession,
    session_mode: SessionMode,
    dialog: SetupDialog,
) -> SetupActionOutcome {
    if protocol.as_ref().is_some_and(|protocol| !protocol.locked) {
        if !dialog.wol() && lan_service.is_some() {
            //5E09CD..5E0AC6 services the direct Type10 drain before
            // leaving. The visit owner bounds VERA's larger FIFO;
            // its completion resumes this ordinary Back transition.
            if let Err(error) =
                crate::app::lan_service::begin_setup_back(lan_service.as_mut(), session)
            {
                log::error!("LAN setup departure failed: {error:#}");
            } else {
                // LAN host Back (BC WndProc 005DE520, original 5DE733..5DE742)
                // calls Snapshot 5ED400 before publishing result 2. Preserve
                // that same profile before VERA's asynchronous departure lock
                // makes teardown read-only.
                if protocol.as_ref().is_some_and(|protocol| protocol.editable()) {
                    super::remember_setup(
                        wol,
                        multiplayer_shell_runtime,
                        shell_layout,
                        maps,
                        session,
                        session_mode,
                    );
                }
                super::lock_lan_departure(protocol);
            }
        } else {
            // WOL C2 Back's leave (0x7900B8) goes to the lobby's
            // service once C2 has closed (commit_back).
            if !(dialog.wol() && dialog.host) {
                queue(protocol, NetworkSetupRequest::Leave);
            }
            // C9 Back (0x791E4A..5F) closes only when the leave call
            // fails; otherwise the channel-left event closes it.
            if !(dialog.wol() && !dialog.host) {
                return SetupActionOutcome::LeaveBack(dialog);
            }
        }
    }
    SetupActionOutcome::None
}

pub fn apply_action(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    route: ShellRoute,
    rules_source: crate::app::shell_rules::RulesSource,
    skirmish_shell_state: &mut SkirmishShellState,
    skirmish_aux: &SkirmishAuxOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &mut OnlineRoomPrefsOwner,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    sim_runtime_rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    clipboard: &mut crate::app::os_clipboard::OsClipboard,
    action: SetupAction,
) -> SetupActionOutcome {
    let dialog = super::dialog(wol.as_ref(), shell_layout, session, session_mode);
    let phase = super::start_phase(protocol.as_ref());
    let rules = crate::app::shell_rules::active_rules(rules_source, shell_rules, sim_runtime_rules);
    let kick = phase.in_progress() && {
        let ctx = SetupViewContext {
            wol: wol.as_ref(),
            wol_lobby_globals,
            protocol: protocol.as_ref(),
            multiplayer_setup: multiplayer_setup.as_ref(),
            multiplayer_shell_runtime,
            skirmish_shell_state,
            session,
            session_mode,
        };
        kicks_guest(
            renderer,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
            &action,
        )
    };
    if held_while_starting(phase, &action, kick) {
        return SetupActionOutcome::None;
    }
    let refusal_notice = refused_action_notice(
        &action,
        session.host(),
        protocol.as_ref().is_some_and(|protocol| !protocol.locked),
    );
    let mut outcome = SetupActionOutcome::None;
    // VERA's `/hc` is a command to the room, never chat.
    let action = match action {
        SetupAction::Chat(text) => {
            let typed = String::from_utf16_lossy(&text);
            let lan = !dialog.wol() && session_mode == SessionMode::Lan
                && protocol.as_ref().is_some_and(|p| !p.locked && !p.external);
            if let Some(draft) = local_ai_draft(&typed, lan) {
                let notice = match draft {
                    AiDraft::Command => lan_service.as_mut()
                        .ok_or_else(|| anyhow::anyhow!("No LAN service"))
                        .and_then(|service| service.automation_command(session, &typed))
                        .unwrap_or_else(|error| format!("{} {error}", crate::i18n::tr("VERA:LanAiRefused"))),
                    AiDraft::PathHelp => crate::i18n::tr("VERA:LanAiPathHelp"),
                    AiDraft::Unavailable => crate::i18n::tr("VERA:LanAiRefused"),
                };
                super::room_notice(renderer, route, multiplayer_setup, wol, dialogs, shell_layout,
                    session, session_mode, &notice);
                return SetupActionOutcome::None;
            }
            match super::seat_credits::parse(&typed) {
                Some(command) => {
                    seat_credits(
                        renderer,
                        route,
                        multiplayer_setup,
                        protocol,
                        wol,
                        dialogs,
                        shell_layout,
                        session,
                        session_mode,
                        strings,
                        phase.in_progress(),
                        command,
                    );
                    return outcome;
                }
                None => SetupAction::Chat(text),
            }
        }
        action => action,
    };
    let result = match action {
        SetupAction::LanAutomation(control) => {
            let reply=(||->anyhow::Result<String>{
                anyhow::ensure!(session_mode==SessionMode::Lan && !dialog.wol()
                    && protocol.as_ref().is_some_and(|p|!p.locked && !p.external),"LAN automation review unavailable");
                let service=lan_service.as_mut().ok_or_else(||anyhow::anyhow!("No LAN service"))?;
                match control {
                    LAN_AI_FILE=>{
                        let edit=dialogs.control(dialog.page().dialog,CHAT)
                            .ok_or_else(||anyhow::anyhow!("No local path field"))?;
                        let draft=dialogs.gui().edit_state(edit).unwrap_or_default();
                        let typed = String::from_utf16_lossy(&draft.units);
                        let mut words = typed.split_whitespace();
                        if words.next() != Some("/ai") || words.next() != Some("file") || words.next().is_none() {
                            return Ok(crate::i18n::tr("VERA:LanAiPathHelp"));
                        }
                        let notice = service.automation_command(session, &typed)?;
                        let _ = dialogs.gui_mut().set_edit_state(edit, &Default::default());
                        Ok(notice)
                    }
                    LAN_AI_REVIEW=>Ok(service.automation_review_text(session)),
                    LAN_AI_ACCEPT=>{service.accept_automation_review(session)?;Ok(service.automation_review_text(session))},
                    LAN_AI_OFF=>{service.clear_automation_review(session)?;Ok(service.automation_review_text(session))},
                    _=>anyhow::bail!("Unknown automation control"),
                }
            })();
            let notice=reply.unwrap_or_else(|error|format!("{}: {error}",crate::i18n::tr("VERA:LanAiRefused")));
            super::room_notice(renderer,route,multiplayer_setup,wol,dialogs,shell_layout,session,session_mode,&notice);
            Ok(())
        }
        SetupAction::Start => start::request_start(
            game_config,
            renderer,
            shell_art,
            route,
            skirmish_shell_state,
            skirmish_aux,
            multiplayer_shell_runtime,
            multiplayer_setup,
            protocol,
            wol,
            dialogs,
            shell_layout,
            maps,
            lan_service,
            session,
            session_mode,
            rules_source,
            shell_rules,
            sim_runtime_rules,
            process_assets,
            strings,
        ),
        SetupAction::Accept => accept(
            renderer,
            wol.as_ref(),
            wol_lobby_globals,
            protocol,
            multiplayer_setup.as_ref(),
            multiplayer_shell_runtime,
            skirmish_shell_state,
            dialogs,
            shell_layout,
            maps,
            session,
            session_mode,
            rules,
            process_assets,
            strings,
        ),
        SetupAction::Back => {
            outcome = back_action(
                wol.as_ref(),
                multiplayer_shell_runtime,
                protocol,
                shell_layout,
                maps,
                lan_service,
                session,
                session_mode,
                dialog,
            );
            Ok(())
        }
        SetupAction::ChooseMap => {
            if (session.campaign_room().is_none() || dialog.wol())
                && session.host()
                && protocol.as_ref().is_some_and(|protocol| !protocol.locked)
            {
                outcome = SetupActionOutcome::ChooseMap(dialog);
            }
            Ok(())
        }
        SetupAction::UseMission(pick) => {
            if route != ShellRoute::NetworkSetup
                || !dialog.modern
                || !dialog.wol()
                || !session.host()
                || !protocol
                    .as_ref()
                    .is_some_and(|p| !p.locked && !p.quick_match)
            {
                return SetupActionOutcome::None;
            }
            super::campaign_room::select(
                game_config,
                renderer,
                route,
                multiplayer_setup,
                protocol,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                process_assets,
                strings,
                super::campaign_room::Edit::Mission(pick),
            )
        }
        SetupAction::ToggleReady => {
            let ready = session
                .network_setup()
                .is_some_and(|launch| session.network_player_ready(launch.local_player_index));
            if !super::ready_policy::ready_toggle(wol.as_ref(), protocol.as_ref(), dialog) {
                Ok(())
            } else if ready {
                super::ready_policy::withdraw(protocol, session)
            } else {
                accept(
                    renderer,
                    wol.as_ref(),
                    wol_lobby_globals,
                    protocol,
                    multiplayer_setup.as_ref(),
                    multiplayer_shell_runtime,
                    skirmish_shell_state,
                    dialogs,
                    shell_layout,
                    maps,
                    session,
                    session_mode,
                    rules,
                    process_assets,
                    strings,
                )
            }
        }
        SetupAction::Toggle {
            control: crate::ui::multiplayer_setup::AUTO_READY,
        } => {
            super::ready_policy::switch_auto_ready(wol.as_ref(), protocol, room_prefs, dialog);
            Ok(())
        }
        SetupAction::Toggle { control } => toggle(
            renderer,
            wol.as_ref(),
            wol_lobby_globals,
            protocol,
            multiplayer_setup.as_ref(),
            multiplayer_shell_runtime,
            skirmish_shell_state,
            dialogs,
            shell_layout,
            maps,
            session,
            session_mode,
            rules,
            process_assets,
            strings,
            control,
        ),
        SetupAction::Trackbar { control, value } => trackbar(
            renderer,
            route,
            wol,
            wol_lobby_globals,
            protocol,
            multiplayer_setup,
            multiplayer_shell_runtime,
            room_prefs,
            skirmish_shell_state,
            dialogs,
            shell_layout,
            maps,
            session,
            session_mode,
            rules,
            process_assets,
            strings,
            control,
            value,
        ),
        SetupAction::Select { control, value } => select(
            game_config,
            renderer,
            route,
            wol,
            wol_lobby_globals,
            protocol,
            multiplayer_setup,
            multiplayer_shell_runtime,
            skirmish_shell_state,
            skirmish_aux,
            dialogs,
            shell_layout,
            maps,
            session,
            session_mode,
            rules,
            process_assets,
            strings,
            control,
            value,
        ),
        SetupAction::Join { control } => join(
            renderer,
            wol.as_ref(),
            wol_lobby_globals,
            protocol,
            multiplayer_setup.as_ref(),
            multiplayer_shell_runtime,
            skirmish_shell_state,
            dialogs,
            shell_layout,
            maps,
            session,
            session_mode,
            rules,
            process_assets,
            strings,
            control,
        ),
        SetupAction::DropRow { row, group } => drop_row(
            renderer,
            wol.as_ref(),
            wol_lobby_globals,
            protocol,
            multiplayer_setup.as_ref(),
            multiplayer_shell_runtime,
            skirmish_shell_state,
            dialogs,
            shell_layout,
            maps,
            session,
            session_mode,
            rules,
            process_assets,
            strings,
            row,
            group,
        ),
        SetupAction::Chat(text) if dialog.wol() => {
            super::wol::chat(
                renderer,
                route,
                multiplayer_setup,
                protocol,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                text,
            );
            Ok(())
        }
        SetupAction::Emote => {
            super::wol::emote(
                renderer,
                route,
                multiplayer_setup,
                protocol,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
            );
            Ok(())
        }
        // 0x00790C8D (C2) and 0x0079235F (C9): the modal page dialog 0xCF.
        SetupAction::RosterPage { forward } => {
            let pages = {
                let ctx = SetupViewContext {
                    wol: wol.as_ref(),
                    wol_lobby_globals,
                    protocol: protocol.as_ref(),
                    multiplayer_setup: multiplayer_setup.as_ref(),
                    multiplayer_shell_runtime,
                    skirmish_shell_state,
                    session,
                    session_mode,
                };
                super::view(
                    renderer,
                    &ctx,
                    dialogs,
                    shell_layout,
                    maps,
                    rules,
                    process_assets,
                    strings,
                )
                .filter(|view| !view.locked)
                .map(|view| view.pages)
            };
            if let Some(pages) = pages
                && let Some(ui) = multiplayer_setup.as_mut()
            {
                ui.page_rows(&pages, forward);
                crate::app::input::multiplayer_setup::drop_pointer(dialog, dialogs, true);
            }
            Ok(())
        }
        SetupAction::GameOptions(open) => {
            crate::app::input::multiplayer_setup::drop_pointer(dialog, dialogs, true);
            if let Some(ui) = multiplayer_setup.as_mut() {
                ui.show_game_options(open);
            }
            Ok(())
        }
        SetupAction::CopyAddress => {
            if !dialog.host || !dialog.modern || dialog.wol()
                || session_mode != SessionMode::Lan
                || phase.in_progress()
                || !protocol.as_ref().is_some_and(|p| !p.locked && !p.external)
            {
                return SetupActionOutcome::None;
            }
            let Some(service) = lan_service.as_mut() else {
                return SetupActionOutcome::None;
            };
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            let address = service.address_for_clipboard();
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            let address = service.lan_share_address()
                .ok_or_else(|| crate::i18n::tr("VERA:ClipboardUnavailable"));
            let message = match address {
                Ok(addr) if clipboard.copy_text(&addr) => crate::i18n::tr("VERA:AddressCopied"),
                Ok(_) => crate::i18n::tr("VERA:ClipboardUnavailable"),
                Err(message) => message,
            };
            super::room_notice(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                &message,
            );
            Ok(())
        }
        SetupAction::Lobby => {
            crate::app::shell_wol::lobby::visit_lobby(route, protocol.as_ref(), wol.as_mut());
            Ok(())
        }
        SetupAction::MapOffer { download } => {
            crate::app::input::multiplayer_setup::drop_pointer(dialog, dialogs, false);
            let Some(ui) = multiplayer_setup.as_mut() else {
                return SetupActionOutcome::None;
            };
            if download {
                if let Some(offer) = ui.map_offer.as_mut() {
                    offer.downloading = true;
                }
            } else {
                // Without the map the player cannot play here.
                ui.map_offer = None;
                outcome = back_action(
                    wol.as_ref(),
                    multiplayer_shell_runtime,
                    protocol,
                    shell_layout,
                    maps,
                    lan_service,
                    session,
                    session_mode,
                    dialog,
                );
            }
            Ok(())
        }
        SetupAction::Page => {
            outcome = SetupActionOutcome::OpenPageDialog;
            Ok(())
        }
        SetupAction::Chat(text) => {
            // Original BC/BD chat is admitted even during its GO input lock.
            let name = session.local_player_name().unwrap_or_default().to_owned();
            let display = format!("[{name}] {}", String::from_utf16_lossy(&text));
            let mut targets = ChatTargets {
                route,
                lan: None,
                multiplayer_setup,
                wol,
            };
            crate::app::shell_lan::append_room_chat(
                renderer,
                &mut targets,
                dialogs,
                shell_layout,
                session,
                session_mode,
                crate::ui::lan_shell::LanChatLine {
                    text: display.encode_utf16().collect(),
                    color: 0x40ffff,
                },
            );
            queue(protocol, NetworkSetupRequest::Chat(text));
            Ok(())
        }
    };
    if let Err(error) = result {
        log::warn!("network setup command refused: {error:#}");
        if let Some(key) = refusal_notice {
            super::room_notice(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                &crate::i18n::tr(key),
            );
        }
    }
    outcome
}

fn refused_action_notice(action: &SetupAction, host: bool, unlocked: bool) -> Option<&'static str> {
    (host && unlocked && matches!(action, SetupAction::Start)).then_some("VERA:StartRefusedSetup")
}

pub(super) fn queue(protocol: &mut Option<NetworkSetupProtocol>, request: NetworkSetupRequest) {
    if let Some(protocol) = protocol.as_mut() {
        protocol.requests.push(request);
    }
}

fn toggle(
    renderer: &RendererState,
    wol: Option<&WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_setup: Option<&MultiplayerSetupState>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    control: u16,
) -> anyhow::Result<()> {
    let current = {
        let ctx = SetupViewContext {
            wol,
            wol_lobby_globals,
            protocol: protocol.as_ref(),
            multiplayer_setup,
            multiplayer_shell_runtime,
            skirmish_shell_state,
            session,
            session_mode,
        };
        super::view(
            renderer,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
        .ok_or_else(|| anyhow::anyhow!("no setup"))?
    };
    anyhow::ensure!(current.enabled(control), "disabled checkbox");
    let mut options = session
        .network_setup()
        .expect("view has setup")
        .options
        .clone();
    match control {
        0x54E => {
            crate::skirmish_launch::click_short_game(&mut options.short_game, &mut options.bases)
        }
        BASES => crate::skirmish_launch::click_bases(&mut options.bases, &mut options.short_game),
        // C2's other hidden session checkboxes: Multi-Engineer (0x78FB2B),
        // Harvester Truce (0x78FBBB) and Fog of War (0x78FC07).
        MULTI_ENGINEER => options.multi_engineer = !options.multi_engineer,
        HARVESTER_TRUCE => options.harvester_truce = !options.harvester_truce,
        // VERA's own, under Harvester Truce.
        NO_HARVESTER_AUTO_ATTACK => {
            options.no_harvester_auto_attack = !options.no_harvester_auto_attack
        }
        FOG_OF_WAR => options.fog_of_war = !options.fog_of_war,
        0x3E8 => options.mcv_redeploy = !options.mcv_redeploy,
        0x54D => options.crates = !options.crates,
        0x69A => options.super_weapons = !options.super_weapons,
        0x69D => options.build_off_ally = !options.build_off_ally,
        // VERA's room adds these in its Game Options.
        BRIDGES => options.bridges_destroyable = !options.bridges_destroyable,
        ALLYING => options.ally_change_allowed = !options.ally_change_allowed,
        NO_YURI => options.bans.yuri = !options.bans.yuri,
        NO_FRANCE => options.bans.france = !options.bans.france,
        NO_SPY => options.bans.spy = !options.bans.spy,
        NO_STOLEN_TECH => options.bans.stolen_tech = !options.bans.stolen_tech,
        TERRAIN_DEFORMATION => {
            let rules = &mut options.host_rules;
            rules.terrain_deformation = !rules.terrain_deformation;
        }
        BUILDING_QUEUE => {
            let rules = &mut options.host_rules;
            rules.building_production_queue = !rules.building_production_queue;
        }
        crate::ui::multiplayer_setup::FIX_ORIGINAL_BUGS => {
            let rules = &mut options.host_rules;
            rules.fix_original_bugs = !rules.fix_original_bugs;
        }
        crate::ui::multiplayer_setup::UNIT_REBALANCE => {
            let rules = &mut options.host_rules;
            rules.unit_rebalance = !rules.unit_rebalance;
        }
        crate::ui::multiplayer_setup::DROPSHIP_LOADOUT => {
            let rules = &mut options.host_rules;
            rules.dropship_loadout = !rules.dropship_loadout;
        }
        crate::ui::multiplayer_setup::COMPUTER_TAKEOVER => {
            options.computer_takeover = !options.computer_takeover;
        }
        VERA_PATHFINDING => {
            let rules = &mut options.host_rules;
            rules.retail_pathfinding = !rules.retail_pathfinding;
        }
        _ => anyhow::bail!("unknown setup checkbox"),
    }
    session.set_network_options(options)?;
    super::bans::clear_banned_rows(session, rules)?;
    host_option_edited(wol, protocol, shell_layout, session, session_mode)?;
    queue(protocol, NetworkSetupRequest::PublishOptions);
    Ok(())
}

/// C2 checkbox and slider handlers (`0x78F9C1`, `0x78FA97`) clear every
/// remote acceptance at once (`005E9850`); BC leaves that to peers' A0.
pub(super) fn host_option_edited(
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
) -> anyhow::Result<()> {
    if super::dialog(wol, shell_layout, session, session_mode).wol() {
        super::wol::clear_guest_acceptance(protocol, session)?;
    }
    Ok(())
}

/// The host's `/hc` ([`super::seat_credits`]): the room publishes the
/// seats' new credits, and the host's chat log says what each player starts
/// with, or why the room did not take it.
fn seat_credits(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    starting: bool,
    command: Result<super::seat_credits::Command, super::seat_credits::Refusal>,
) {
    // Quick Match plays the original game, and a cooperative mission its
    // campaign's money.
    let elsewhere = super::cooperative::current(session) || super::quick_match(protocol.as_ref());
    let line = match super::seat_credits::run(session, elsewhere, starting, command) {
        Ok(Ok(changed)) => {
            if changed {
                if let Err(error) =
                    host_option_edited(wol.as_ref(), protocol, shell_layout, session, session_mode)
                {
                    log::warn!("seat credits: {error:#}");
                }
                queue(protocol, NetworkSetupRequest::PublishOptions);
            }
            let launch = session.network_setup().expect("the room took the command");
            super::seat_credits::summary_line(launch, |row| {
                if let Some(human) = launch
                    .humans
                    .iter()
                    .find(|human| human.raw_slot_index == Some(row))
                {
                    return human.name.clone();
                }
                let key = match session.network_display_ai(row) {
                    Some(AiDifficulty::Easy) => "GUI:AIEasy",
                    Some(AiDifficulty::Normal) => "GUI:AINormal",
                    Some(AiDifficulty::Vera) => "VERA:DifficultyVera",
                    Some(AiDifficulty::Hard) | None => "GUI:AIHard",
                };
                strings.label(key, key)
            })
        }
        Ok(Err(refusal)) => super::seat_credits::refusal_line(refusal),
        Err(error) => {
            log::warn!("seat credits refused: {error:#}");
            super::seat_credits::refusal_line(super::seat_credits::Refusal::NotHere)
        }
    };
    super::room_notice(
        renderer,
        route,
        multiplayer_setup,
        wol,
        dialogs,
        shell_layout,
        session,
        session_mode,
        &line,
    );
}

fn trackbar(
    renderer: &RendererState,
    route: ShellRoute,
    wol: &mut Option<WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &mut OnlineRoomPrefsOwner,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    control: u16,
    value: i32,
) -> anyhow::Result<()> {
    let current = {
        let ctx = SetupViewContext {
            wol: wol.as_ref(),
            wol_lobby_globals,
            protocol: protocol.as_ref(),
            multiplayer_setup: multiplayer_setup.as_ref(),
            multiplayer_shell_runtime,
            skirmish_shell_state,
            session,
            session_mode,
        };
        super::view(
            renderer,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
        .ok_or_else(|| anyhow::anyhow!("no setup"))?
    };
    anyhow::ensure!(current.enabled(control), "disabled slider");
    let range = current
        .trackbars
        .iter()
        .find(|bar| bar.id == control)
        .ok_or_else(|| anyhow::anyhow!("unknown setup slider"))?
        .range;
    let value = range.stepped(range.set_up(value));
    if control == DIFFICULTY && session.campaign_room().is_some() {
        return super::campaign_room::set_difficulty(
            renderer,
            route,
            multiplayer_setup,
            protocol,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            value,
        );
    }
    if control == DIFFICULTY {
        multiplayer_shell_runtime.set_cooperative_difficulty(value);
    } else if control == TEAM_COUNT {
        // 1 is Off.
        let teams = u8::try_from(value).ok().filter(|teams| *teams >= 2);
        if session
            .network_setup()
            .is_some_and(|launch| launch.options.teams == teams)
        {
            return Ok(());
        }
        return super::teams::set_teams(protocol, session, teams).and_then(|()| {
            host_option_edited(wol.as_ref(), protocol, shell_layout, session, session_mode)
        });
    } else if control == ROOM_SIZE {
        // The room's Max players, which the online lobby lists; the next
        // Create Game starts from it.
        let people = u8::try_from(value).unwrap_or(u8::MAX);
        if session.network_people_limit() == Some(people) {
            return Ok(());
        }
        session.set_network_people_limit(people)?;
        room_prefs.set_room_players(session.network_people_limit().unwrap_or(people));
        if super::dialog(wol.as_ref(), shell_layout, session, session_mode).wol() {
            queue(protocol, NetworkSetupRequest::Advertise);
        }
        return Ok(());
    } else {
        let mut options = session
            .network_setup()
            .expect("view has setup")
            .options
            .clone();
        let before = options.clone();
        match control {
            SPEED => {
                options.game_speed =
                    crate::ui::shell::game_speed::SpeedContext::Network.stored_speed(value)
            }
            CREDITS => {
                let credits = skirmish_shell_state
                    .trackbar_bounds()
                    .credits_from_visual_position(value);
                if options.starting_credits == credits {
                    return Ok(());
                }
                options.starting_credits = credits;
            }
            UNITS => options.unit_count = value,
            // 1 is Off.
            SUPERWEAPON_LIMIT => {
                let limit = crate::rules::personal_rules::admitted_superweapon_limit(value);
                if options.host_rules.superweapon_limit == limit {
                    return Ok(());
                }
                options.host_rules.superweapon_limit = limit;
            }
            TECH_LEVEL => options.tech_level = value,
            CRATE_MAXIMUM => {
                let value = step_value(&CRATE_COUNT_STEPS, value);
                options.host_rules.crate_maximum = (value != 0).then_some(value);
            }
            CRATE_MINIMUM => {
                let value = step_value(&CRATE_COUNT_STEPS, value);
                options.host_rules.crate_minimum = (value != 0).then_some(value);
            }
            CRATE_REGEN => {
                let value = step_value(&CRATE_REGEN_STEPS, value);
                options.host_rules.crate_regen_minutes = (value != 0).then_some(value);
            }
            TIBERIUM_VALUE_PERCENT => {
                let percent = step_value(&TIBERIUM_PERCENT_STEPS, value) as u16;
                options.host_rules.tiberium_value_percent = (percent != 100).then_some(percent);
            }
            TIBERIUM_GROWTH_PERCENT => {
                let percent = step_value(&TIBERIUM_PERCENT_STEPS, value) as u16;
                options.host_rules.tiberium_growth_percent = (percent != 100).then_some(percent);
            }
            _ => anyhow::bail!("unknown setup slider"),
        }
        // A drag sends only when its value moves.
        if options == before {
            return Ok(());
        }
        session.set_network_options(options)?;
    }
    host_option_edited(wol.as_ref(), protocol, shell_layout, session, session_mode)?;
    queue(protocol, NetworkSetupRequest::PublishOptions);
    Ok(())
}

fn select(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    route: ShellRoute,
    wol: &mut Option<WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    skirmish_aux: &SkirmishAuxOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    control: u16,
    value: i32,
) -> anyhow::Result<()> {
    let current = {
        let ctx = SetupViewContext {
            wol: wol.as_ref(),
            wol_lobby_globals,
            protocol: protocol.as_ref(),
            multiplayer_setup: multiplayer_setup.as_ref(),
            multiplayer_shell_runtime,
            skirmish_shell_state,
            session,
            session_mode,
        };
        super::view(
            renderer,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
        .ok_or_else(|| anyhow::anyhow!("no setup"))?
    };
    let combo = current
        .combo(control)
        .filter(|combo| combo.visible && combo.enabled && !current.locked)
        .ok_or_else(|| anyhow::anyhow!("disabled setup combo"))?;
    anyhow::ensure!(
        combo.choices.iter().any(|choice| choice.value == value),
        "selection no longer belongs to this popup"
    );
    let room_role = session.campaign_room().is_some()
        && matches!(
            SetupColumn::decode(control),
            Some((SetupColumn::Country, _))
        );
    if matches!(control, CAMPAIGN_SERIES | CAMPAIGN_STAGE) || room_role {
        return super::campaign_room::select(
            game_config,
            renderer,
            route,
            multiplayer_setup,
            protocol,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            process_assets,
            strings,
            super::campaign_room::Edit::Combo {
                control,
                row: combo.row,
                value,
            },
        );
    }
    // The team bar's lists: the caption and a grey item do nothing.
    if matches!(control, TEAM_MENU | SEAT_MENU) {
        if combo
            .choices
            .iter()
            .any(|choice| choice.value == value && !choice.greyed)
        {
            return super::team_menus::select(
                game_config,
                wol.as_ref(),
                protocol,
                multiplayer_shell_runtime,
                skirmish_aux,
                shell_layout,
                maps,
                session,
                session_mode,
                rules,
                process_assets,
                control,
                value,
            );
        }
        return Ok(());
    }
    if let Some(page_row) = team_add_ai_row(control) {
        let group = current.headers[page_row]
            .as_ref()
            .map(|header| header.group);
        return add_ai(
            wol.as_ref(),
            protocol,
            shell_layout,
            session,
            session_mode,
            group,
            combo.row,
            value,
        );
    }
    let (column, _) =
        SetupColumn::decode(control).ok_or_else(|| anyhow::anyhow!("unknown setup combo"))?;
    let row = usize::from(combo.row);
    // VERA's host moves a guest as the guest's own choices would: into a
    // seat or to the spectators from its Player list; its side, colour,
    // start and team from the rest of its row, below.
    let guest = guest_on_row(session, combo.row);
    if let Some((index, team)) = guest {
        let observer = match value {
            MOVE_TO_SPECTATORS => Some(true),
            GIVE_SEAT => Some(false),
            _ => None,
        };
        if let Some(observer) = observer.filter(|_| column == SetupColumn::Player) {
            let change = super::service::move_player(
                wol.as_ref(),
                multiplayer_shell_runtime,
                shell_layout,
                session,
                session_mode,
                rules,
                index,
                team,
                observer,
            )?;
            super::service::publish_choices(
                wol.as_ref(),
                protocol,
                shell_layout,
                session,
                session_mode,
                change,
            );
            return Ok(());
        }
    }
    if column == SetupColumn::Player {
        // 0x5EC9F0 returns at once when the row keeps its item.
        if value == 0 || combo.selected.map(|index| combo.choices[index].value) == Some(value) {
            return Ok(());
        }
        let kind = match value {
            2 => NetworkRowKind::Open,
            3 => NetworkRowKind::Closed,
            4 => NetworkRowKind::Ai(AiDifficulty::Easy),
            5 => NetworkRowKind::Ai(AiDifficulty::Normal),
            6 => NetworkRowKind::Ai(AiDifficulty::Hard),
            8 => NetworkRowKind::Ai(AiDifficulty::Vera),
            7 => NetworkRowKind::OpenObserver,
            _ => anyhow::bail!("unknown setup row type"),
        };
        if let Some(peer) = session.choose_network_row_kind(row as u8, kind)? {
            let keep_out = session.network_several_observers();
            queue(
                protocol,
                NetworkSetupRequest::Kick {
                    name: peer.name,
                    keep_out,
                },
            );
        }
        // Then online ([0xAC116C]) the advertisement 0x78F000: the game
        // record and user limit count Open Observer rows.
        if super::dialog(wol.as_ref(), shell_layout, session, session_mode).wol() {
            queue(protocol, NetworkSetupRequest::Advertise);
        }
        queue(protocol, NetworkSetupRequest::PublishOptions);
        //5EC9F0 ->5DAF30 publishes the changed row bindings independently
        //of the options' participant array, including kicked/unbound nodes.
        queue(protocol, NetworkSetupRequest::PublishRoster);
        return Ok(());
    }
    let mut slot = session
        .network_row_choices(row as u8)
        .ok_or_else(|| anyhow::anyhow!("setup row has no choices"))?;
    match column {
        // Observer (-3) asks to watch and keeps the side.
        SetupColumn::Country if value == -3 => {}
        SetupColumn::Country => {
            slot.country_random = value == -2;
            if value >= 0 {
                slot.country = LaunchCountry::from_country_index(value as u32);
            }
        }
        SetupColumn::Color => {
            slot.color_random = value == -2;
            if value >= 0 {
                slot.color_index = value as u8;
            }
        }
        SetupColumn::Start => {
            slot.start_position = LaunchStartPosition::from_shell_value(value)
                .ok_or_else(|| anyhow::anyhow!("start outside the shell's start domain"))?
        }
        SetupColumn::Team => {
            slot.team = LaunchTeam::from_shell_value(value)
                .ok_or_else(|| anyhow::anyhow!("team outside the shell's team domain"))?
        }
        SetupColumn::Player => unreachable!(),
    }
    // A VERA room's guest watches with Observer and plays with a side; the
    // host edits only a seated guest's row.
    let observer = if column == SetupColumn::Country {
        value == -3
    } else if guest.is_some() {
        false
    } else {
        session
            .network_setup()
            .expect("view has setup")
            .local_player()
            .is_observer()
    };
    if let Some((index, _)) = guest {
        let change = super::service::place_player(
            wol.as_ref(),
            multiplayer_shell_runtime,
            shell_layout,
            session,
            session_mode,
            rules,
            index,
            slot,
            observer,
        )?;
        super::service::publish_choices(
            wol.as_ref(),
            protocol,
            shell_layout,
            session,
            session_mode,
            change,
        );
        return Ok(());
    }
    commit_row(
        wol.as_ref(),
        protocol,
        multiplayer_shell_runtime,
        shell_layout,
        session,
        session_mode,
        row as u8,
        slot,
        observer,
    )
}

/// Writes the choices of a row this player edits, then sends them: a
/// guest's own to the host, which answers with its options; the host's in
/// its options.
fn commit_row(
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    row: u8,
    slot: crate::skirmish_launch::SkirmishLocalSlot,
    observer: bool,
) -> anyhow::Result<()> {
    session.set_network_row_choices(row, slot.clone())?;
    let launch = session.network_setup().expect("editable setup");
    let local = launch.local_player().raw_slot_index == Some(row);
    if local {
        multiplayer_shell_runtime.update_local_preferences(launch.local_player(), launch.mode.id);
    }
    if session.host() {
        // Leave Queue is the host choosing to watch again. It changes
        // the queue without changing roles. AI edits do neither.
        let leaves_queue = observer
            && session
                .network_queue_place(launch.local_player_index)
                .is_some();
        if local && (launch.local_player().is_observer() != observer || leaves_queue) {
            let change = session.move_network_host(slot, observer)?;
            super::service::publish_choices(
                wol,
                protocol,
                shell_layout,
                session,
                session_mode,
                change,
            );
            return Ok(());
        }
        queue(protocol, NetworkSetupRequest::PublishOptions);
        return Ok(());
    }
    if let Some(protocol) = protocol.as_mut() {
        // The host's answer may put the guest here (`service::tell_moved`).
        protocol.asked_place = Some((slot.team, observer));
        protocol.requests.push(NetworkSetupRequest::PlayerChoices {
            row,
            slot,
            observer,
        });
    }
    Ok(())
}

/// VERA's header Join: the player moves to the header's team as its Team
/// list does, a spectator into a free seat on it as a side in its Side list
/// does; the spectators' Watch asks to watch as Observer there does.
fn join(
    renderer: &RendererState,
    wol: Option<&WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_setup: Option<&MultiplayerSetupState>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    control: u16,
) -> anyhow::Result<()> {
    let current = {
        let ctx = SetupViewContext {
            wol,
            wol_lobby_globals,
            protocol: protocol.as_ref(),
            multiplayer_setup,
            multiplayer_shell_runtime,
            skirmish_shell_state,
            session,
            session_mode,
        };
        super::view(
            renderer,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
        .ok_or_else(|| anyhow::anyhow!("no setup"))?
    };
    anyhow::ensure!(current.enabled(control), "Join is not offered");
    let group = current
        .header_button(control)
        .ok_or_else(|| anyhow::anyhow!("no header Join"))?
        .group;
    let local = session
        .network_setup()
        .expect("view has setup")
        .local_player();
    let row = local
        .raw_slot_index
        .ok_or_else(|| anyhow::anyhow!("the local player has no row"))?;
    let mut slot = local.slot.clone();
    let observer = match group {
        SetupGroup::Team(team) => {
            slot.team = LaunchTeam::Team(team);
            false
        }
        SetupGroup::Players => {
            slot.team = session.network_default_team();
            false
        }
        SetupGroup::NoTeam => anyhow::bail!("no team has no Join"),
        SetupGroup::ClosedSeats => anyhow::bail!("closed seats have no Join"),
        SetupGroup::Spectators => true,
    };
    commit_row(
        wol,
        protocol,
        multiplayer_shell_runtime,
        shell_layout,
        session,
        session_mode,
        row,
        slot,
        observer,
    )
}

/// The host drops a dragged roster row on another box ([`put_on_team`]).
fn drop_row(
    renderer: &RendererState,
    wol: Option<&WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_setup: Option<&MultiplayerSetupState>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    row: u8,
    group: SetupGroup,
) -> anyhow::Result<()> {
    let current = {
        let ctx = SetupViewContext {
            wol,
            wol_lobby_globals,
            protocol: protocol.as_ref(),
            multiplayer_setup,
            multiplayer_shell_runtime,
            skirmish_shell_state,
            session,
            session_mode,
        };
        super::view(
            renderer,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
        .ok_or_else(|| anyhow::anyhow!("no setup"))?
    };
    let page_row = current
        .headers
        .iter()
        .position(|header| header.as_ref().is_some_and(|header| header.group == group));
    anyhow::ensure!(
        page_row.is_some_and(|header| current.drop_group(row, header) == Some(group)),
        "the row does not drop there"
    );
    let team = match group {
        SetupGroup::Team(team) => LaunchTeam::Team(team),
        SetupGroup::Players => session.network_default_team(),
        _ => LaunchTeam::None,
    };
    let observer = group == SetupGroup::Spectators;
    let change = put_on_team(
        wol,
        multiplayer_shell_runtime,
        shell_layout,
        session,
        session_mode,
        rules,
        row,
        team,
        observer,
    )?;
    super::service::publish_choices(wol, protocol, shell_layout, session, session_mode, change);
    Ok(())
}

/// The host puts roster row `row` on `team`, or to watch keeping its team:
/// a person as the host's Team list or Seat and Move to spectators would
/// move them (`service::move_player`), an AI as its Team list would. The
/// caller publishes the change.
pub(super) fn put_on_team(
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    row: u8,
    team: LaunchTeam,
    observer: bool,
) -> anyhow::Result<PeerChoicesChange> {
    let launch = session.network_setup().context("no setup")?;
    if let Some(index) = launch
        .humans
        .iter()
        .position(|human| human.raw_slot_index == Some(row))
    {
        let team = if observer {
            launch.humans[index].slot.team
        } else {
            team
        };
        return super::service::move_player(
            wol,
            multiplayer_shell_runtime,
            shell_layout,
            session,
            session_mode,
            rules,
            index,
            team,
            observer,
        );
    }
    let mut slot = session
        .network_row_choices(row)
        .ok_or_else(|| anyhow::anyhow!("the AI's row has no choices"))?;
    slot.team = team;
    session.set_network_row_choices(row, slot)?;
    Ok(PeerChoicesChange {
        roster: false,
        options: true,
    })
}

/// The host's Add AI on a box header: an AI of the picked difficulty in
/// the list's row, the room's AI seat
/// (`MatchSession::network_ai_seat`), on the
/// header's team (with Teams Off, the mode's default). It publishes as the
/// Player list's AI does.
fn add_ai(
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    group: Option<SetupGroup>,
    row: u8,
    value: i32,
) -> anyhow::Result<()> {
    let team = match group {
        Some(SetupGroup::Team(team)) => LaunchTeam::Team(team),
        Some(SetupGroup::Players) => session.network_default_team(),
        _ => anyhow::bail!("Add AI belongs to a box header"),
    };
    let difficulty = match value {
        0 => return Ok(()),
        4 => AiDifficulty::Easy,
        5 => AiDifficulty::Normal,
        6 => AiDifficulty::Hard,
        8 => AiDifficulty::Vera,
        _ => anyhow::bail!("unknown AI difficulty"),
    };
    anyhow::ensure!(
        session.network_ai_seat() == Some(row),
        "Add AI's seat is no longer free"
    );
    session.choose_network_row_kind(row, NetworkRowKind::Ai(difficulty))?;
    let mut slot = session
        .network_row_choices(row)
        .ok_or_else(|| anyhow::anyhow!("the AI's row has no choices"))?;
    slot.team = team;
    session.set_network_row_choices(row, slot)?;
    if super::dialog(wol, shell_layout, session, session_mode).wol() {
        queue(protocol, NetworkSetupRequest::Advertise);
    }
    queue(protocol, NetworkSetupRequest::PublishOptions);
    queue(protocol, NetworkSetupRequest::PublishRoster);
    Ok(())
}

pub(super) fn accept(
    renderer: &RendererState,
    wol: Option<&WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_setup: Option<&MultiplayerSetupState>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) -> anyhow::Result<()> {
    let current = {
        let ctx = SetupViewContext {
            wol,
            wol_lobby_globals,
            protocol: protocol.as_ref(),
            multiplayer_setup,
            multiplayer_shell_runtime,
            skirmish_shell_state,
            session,
            session_mode,
        };
        super::view(
            renderer,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
        .ok_or_else(|| anyhow::anyhow!("no setup"))?
    };
    // VERA's room greys its Accept where the game accepts by itself, so the
    // eligibility is the view's, not the button's.
    anyhow::ensure!(
        !current.locked && !current.dialog.host && current.accept_enabled,
        "Accept is not eligible"
    );
    let index = session
        .network_setup()
        .expect("view has setup")
        .local_player_index;
    session.set_network_player_ready(index, true)?;
    if let Some(protocol) = protocol.as_mut() {
        protocol.start_requested = false;
    }
    queue(protocol, NetworkSetupRequest::Ready(true));
    Ok(())
}

fn validate_commit_countries(
    session: &crate::app::match_runtime::session::MatchSession,
    process_assets: &mut ProcessAssets,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    skirmish: &mut crate::ui::skirmish_shell::SkirmishShellState,
    multiplayer: &mut crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    is_campaign: bool,
) -> anyhow::Result<()> {
    // Always flush any pending room-INI install or clear before validating or
    // persisting preferences: no-op when `room_countries_changed` is false.
    process_assets.refresh_room_countries(true, shell_rules, skirmish, multiplayer);
    if !is_campaign && let Some(launch) = session.network_setup() {
        multiplayer
            .validate_network_countries(launch)
            .context("network country identity")?;
    }
    Ok(())
}

/// The lobby's watch admission and playable starts freeze the same world.
/// Each caller owns the return from a refusal and passing the prepared start
/// to `loading::pump::begin_loading`.
pub fn prepare_commit_start(
    game_config: Option<&GameConfig>,
    shell_art: &mut ShellArt,
    skirmish_shell_state: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    wol_art: &mut WolArtOwner,
    shell_layout: &ShellLayout,
    lan_service: Option<&LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    agreed_seed: u32,
) -> anyhow::Result<PreparedNetworkStart> {
    let campaign = super::campaign_room::prepared_start(game_config, session, process_assets)?;
    validate_commit_countries(
        session,
        process_assets,
        shell_rules,
        skirmish_shell_state,
        multiplayer_shell_runtime,
        campaign.is_some(),
    )?;
    if !super::quick_match(protocol.as_ref()) && !super::external(protocol.as_ref()) {
        super::persist_setup_preferences(
            wol.as_ref(),
            multiplayer_shell_runtime,
            shell_layout,
            session,
            session_mode,
        );
    }
    // The host's random map keeps the start staging its generator wrote
    // (Scenario +0x1140, 0x0059647B..0x00596565), as skirmish's does. A
    // guest's comes from the host's last 'W' (Scenario +0x11C0); without
    // one it has none, and the load is refused.
    // RESIDUAL: a native guest without a 'W' assigns starts from whatever
    // Scenario +0x11C0 last held.
    let selected = session
        .network_setup()
        .and_then(|launch| launch.selected_map_file.clone());
    let (accepted_random_map, mut guest_staging) = if campaign.is_some() {
        (None, None)
    } else if session.host() {
        (
            skirmish_aux
                .random_map_retention_mut()
                .take_acceptance_for_loading(selected.as_deref()),
            None,
        )
    } else {
        (
            None,
            crate::app::shell_random_map::AcceptedRmgStartStaging::from_retained_staging(
                &multiplayer_shell_runtime.start_staging(),
                selected.as_deref(),
            ),
        )
    };
    if campaign.is_none()
        && accepted_random_map.is_none()
        && guest_staging.is_none()
        && matches!(session_mode, SessionMode::Lan | SessionMode::Wol)
        && selected.as_deref().is_some_and(|file| {
            file.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED)
        })
    {
        // A network rematch reuses the accepted W table after the first match
        // consumed its presentation preview. Full_Init6873E6 copies these
        // same Scenario+11C0 cells; it does not require regenerating a preview.
        let staging = multiplayer_shell_runtime.start_staging();
        guest_staging = Some(
            crate::app::shell_random_map::AcceptedRmgStartStaging::from_scenario_staging(&staging),
        );
    }
    // VERA's LAN room comes back after the match; the original one does not.
    use crate::app::match_runtime::session::NetworkRoomReturn;
    let dialog = super::dialog(wol.as_ref(), shell_layout, session, session_mode);
    let dropships = session.hosts_network_dropships();
    let room_return = if !dialog.modern || super::external(protocol.as_ref()) {
        NetworkRoomReturn::Lobby
    } else if dialog.wol() {
        if super::quick_match(protocol.as_ref()) {
            NetworkRoomReturn::Lobby
        } else {
            NetworkRoomReturn::Wol {
                dropships,
                cooperative: None,
                campaign: None,
            }
        }
    } else if dialog.host {
        NetworkRoomReturn::LanHost {
            dropships,
            campaign: None,
        }
    } else {
        crate::app::lan_service::admitted_host_room(lan_service)
            .map(|(host, game_id)| NetworkRoomReturn::LanGuest {
                host,
                game_id,
                until: None,
            })
            .unwrap_or_default()
    };
    let startup = session
        .freeze_network_start(agreed_seed, campaign)
        .context("network start")?;
    session.set_network_room_return(room_return);
    if session_mode == SessionMode::Wol {
        crate::app::shell_wol::match_started(wol.as_mut(), wol_art);
    }
    multiplayer_setup.set(None);
    *protocol = None;
    shell_art.clear_map_preview();
    Ok(PreparedNetworkStart {
        startup,
        accepted_random_map,
        guest_staging,
    })
}

pub fn open_choose_map(
    config: &crate::app::config::Config,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    protocol: Option<&NetworkSetupProtocol>,
    dialogs: &mut DialogController,
    maps: &mut Maps,
    session: &MatchSession,
    session_mode: SessionMode,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
) {
    // The shared chooser remains a transaction over the selected map. The
    // admitted setup is not edited until Use Map commits its result, and the
    // offline Skirmish dialog's retained selection is never touched.
    let Some(launch) = session.network_setup() else {
        return;
    };
    let mode_id = launch.mode.id;
    let record_index = launch.selected_map_file.as_deref().and_then(|file| {
        maps.catalog()
            .records()
            .iter()
            .position(|record| record.file_name.eq_ignore_ascii_case(file))
    });
    let setup_open = protocol.is_some_and(|p| !p.quick_match);
    let campaigns = protocol
        .filter(|p| {
            session_mode == SessionMode::Wol
                && session.host()
                && !p.quick_match
                && !p.locked
                && !p.campaign_catalog.is_empty()
        })
        .map(|p| {
            super::campaign_room::chooser(
                &p.campaign_catalog,
                session.campaign_room(),
                strings,
                process_assets,
            )
        });
    crate::app::shell_skirmish::open_choose_map_modal(
        config,
        renderer,
        None,
        chrome,
        skirmish_shell_state,
        multiplayer_shell_runtime,
        dialogs,
        maps,
        session,
        session_mode,
        setup_open,
        process_assets,
        strings,
        mode_id,
        record_index,
        campaigns,
    );
}

/// Use Map commits the shared chooser transaction into the admitted session.
/// Cancel leaves every accepted choice untouched. False keeps the chooser
/// open to confirm a change in who would lose a seat.
pub fn commit_map_selection(
    game_config: Option<&GameConfig>,
    shell_art: &mut ShellArt,
    wol: Option<&WolVisit>,
    skirmish_shell_state: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    process_assets: &ProcessAssets,
    mode_id: i32,
    map_index: usize,
    row: Option<usize>,
) -> anyhow::Result<bool> {
    anyhow::ensure!(
        protocol.as_ref().is_some_and(|p| !p.locked),
        "setup is locked"
    );
    let mode = crate::skirmish_modes::mode_by_id(maps.modes(), mode_id)
        .ok_or_else(|| anyhow::anyhow!("unknown chosen game mode"))?;
    let map = maps
        .catalog()
        .shell_maps()
        .get(map_index)
        .ok_or_else(|| anyhow::anyhow!("unknown chosen map"))?;
    let file = map.file_name.clone();
    let metadata = super::local_map_metadata(game_config, maps.catalog(), process_assets, &file)?;
    let mode_changed = session
        .network_setup()
        .is_none_or(|launch| launch.mode.id != mode_id);
    let leaving_campaign = session.campaign_room().is_some();
    let changed = leaving_campaign
        || session
            .network_setup()
            .and_then(|launch| launch.selected_map_file.as_deref())
            .is_none_or(|current| !current.eq_ignore_ascii_case(&file))
        || session
            .network_map_metadata()
            .is_none_or(|current| current.display_name != metadata.display_name);
    // A guest can join while the question is open or the chooser slides out.
    // Only approve the changes the host actually saw.
    let selection = crate::ui::skirmish_shell::ChooseMapSelection {
        mode: mode_id.into(),
        record_index: Some(map_index),
    };
    let Some(change) = session.choose_network_map(
        crate::skirmish_launch::SkirmishLaunchMode::from_game_mode(mode),
        file.clone(),
        map.player_capacity,
        metadata,
        |before, after| skirmish_shell_state.accepts_map_seat_changes(selection, before, after),
    )?
    else {
        return Ok(false);
    };
    if leaving_campaign {
        super::invalidate_network_agreement(protocol, session)?;
    }
    for human in change.removed {
        queue(
            protocol,
            NetworkSetupRequest::Kick {
                name: human.name,
                keep_out: false,
            },
        );
    }
    skirmish_aux.random_map_retention_mut().select_map(&file);
    multiplayer_shell_runtime.set_preferred_game_mode(mode_id);
    shell_art.clear_map_preview();
    if let Some(protocol) = protocol.as_mut() {
        protocol.invalidate_received_preview(change.verify_map);
    }
    if super::dialog(wol, shell_layout, session, session_mode).wol() {
        // C2 ChooseMap 0x790F68: acceptance clears only for a new
        // filename or title; the advertisement always follows (78F000).
        if changed {
            super::wol::clear_guest_acceptance(protocol, session)?;
        }
        queue(protocol, NetworkSetupRequest::Advertise);
    }
    // Use Map (`0x005E7160`) writes `[0xA8B254]` (0x005E7370), then runs
    // the mode's slots on LAN and WOL alike.
    super::note_scenario(multiplayer_shell_runtime, maps, session);
    super::cooperative::map_used(
        skirmish_shell_state,
        multiplayer_shell_runtime,
        protocol,
        maps,
        session,
        mode_changed,
        row.unwrap_or(0),
    )?;
    queue(protocol, NetworkSetupRequest::PublishOptions);
    if change.publish_roster {
        queue(protocol, NetworkSetupRequest::PublishRoster);
    }
    Ok(true)
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;

    #[test]
    fn local_wasm_drafts_stay_out_of_room_chat() {
        for draft in ["/ai off", " /ai file folder/Guest.wasm"] {
            assert_eq!(local_ai_draft(draft, true), Some(AiDraft::Command));
            assert_eq!(local_ai_draft(draft, false), Some(AiDraft::Unavailable));
        }
        for draft in ["/AI file guest.wasm", r#""C:\Bots\Training Guest.WASM""#,
            "/games/bots/Guest.wasm", "/games/bots/long truncation", r"C:\Bots\truncated"] {
            assert_eq!(local_ai_draft(draft, true), Some(AiDraft::PathHelp));
            assert_eq!(local_ai_draft(draft, false), Some(AiDraft::Unavailable));
        }
        for chat in ["ready", "I use Guest.wasm", "/air support", "east/west", "/hc 10/20"] {
            assert_eq!(local_ai_draft(chat, true), None, "{chat}");
            assert_eq!(local_ai_draft(chat, false), None, "{chat}");
        }
    }

    fn watching_host(full: bool) -> (MatchSession, Option<NetworkSetupProtocol>) {
        use crate::app::match_runtime::session::NetworkReturnContext;
        let mut launch = crate::skirmish_launch::battle_session("TWO.MAP", &[]);
        launch.humans[0].set_observer(true);
        let mode = launch.mode.clone();
        let mut room = MatchSession::default();
        room.enter_network(NetworkReturnContext::LanLobby);
        room.accept_network_setup(launch, true, Some(0), true)
            .unwrap();
        room.select_network_map(mode, "TWO.MAP".into(), 2).unwrap();
        room.set_network_teams(None).unwrap();
        room.set_network_spectators(true).unwrap();
        for row in 1..=if full { 2 } else { 1 } {
            room.choose_network_row_kind(row, NetworkRowKind::Ai(AiDifficulty::Normal))
                .unwrap();
        }
        let mut protocol = NetworkSetupProtocol::new(
            SetupDialog {
                flavor: SetupFlavor::Lan,
                host: true,
                modern: true,
            },
            false,
        );
        protocol.take_service_requests();
        (room, Some(protocol))
    }

    #[test]
    fn editing_an_ai_country_neither_seats_nor_queues_a_watching_host() {
        for full in [true, false] {
            let (mut room, mut protocol) = watching_host(full);
            let before = room.network_setup().unwrap().local_player().clone();
            let mut slot = room.network_row_choices(1).unwrap();
            slot.country = LaunchCountry::from_country_index(1);
            slot.country_random = false;
            commit_row(
                None,
                &mut protocol,
                &mut MultiplayerShellRuntime::new_for_test_with_lan_ini(b""),
                &ShellLayout::default(),
                &mut room,
                SessionMode::Lan,
                1,
                slot.clone(),
                false,
            )
            .unwrap();
            assert_eq!(room.network_row_choices(1), Some(slot));
            assert_eq!(room.network_setup().unwrap().local_player(), &before);
            assert!(room.network_queue().is_empty());
            assert_eq!(
                protocol.as_mut().unwrap().take_service_requests(),
                [NetworkSetupRequest::PublishOptions]
            );
        }
    }

    #[test]
    fn a_watching_host_can_leave_the_queue_without_seating_or_removing_a_guest() {
        let (mut room, mut protocol) = watching_host(true);
        let host = room.network_setup().unwrap().local_player().clone();
        let mut guest = host.clone();
        guest.name = "Watcher".into();
        guest.raw_slot_index = Some(3);
        room.add_network_participant(guest.clone()).unwrap();
        let mut runtime = MultiplayerShellRuntime::new_for_test_with_lan_ini(b"");
        let mut choose = |session: &mut MatchSession, row, observer| {
            let mut slot = session.network_row_choices(row).unwrap();
            if row == 1 {
                slot.color_random = false;
                slot.color_index = 3;
            }
            commit_row(
                None,
                &mut protocol,
                &mut runtime,
                &ShellLayout::default(),
                session,
                SessionMode::Lan,
                row,
                slot,
                observer,
            )
            .unwrap();
            protocol.as_mut().unwrap().take_service_requests()
        };
        choose(&mut room, 0, false);
        room.accept_lan_peer_choices(1, guest.slot, false).unwrap();
        assert_eq!(room.network_queue_place(0), Some(1));
        assert_eq!(room.network_queue_place(1), Some(2));
        // An AI color edit carries the host's current observer flag.
        assert_eq!(
            choose(&mut room, 1, true),
            [NetworkSetupRequest::PublishOptions]
        );
        assert_eq!(room.network_row_choices(1).unwrap().color_index, 3);
        assert_eq!(room.network_queue_place(0), Some(1));
        assert_eq!(
            choose(&mut room, 0, true),
            [NetworkSetupRequest::PublishOptions]
        );
        assert_eq!(room.network_setup().unwrap().local_player(), &host);
        assert_eq!(room.network_queue_place(0), None);
        assert_eq!(room.network_queue_place(1), Some(1));
        room.choose_network_row_kind(2, NetworkRowKind::Open)
            .unwrap();
        assert_eq!(room.network_queue_next(), Some(1));
    }

    /// VERA's online host keeps its room still from its Start click, as C2
    /// does once StartGame is out, but may leave or kick a stalled guest
    /// while the guests accept.
    #[test]
    fn a_preparing_start_holds_the_hosts_edits_but_not_its_back_or_kick() {
        let edit = SetupAction::Select {
            control: 0,
            value: 0,
        };
        let mission =
            SetupAction::UseMission(crate::ui::skirmish_shell::map_browser::MissionPick {
                series: "series".into(),
                stage: "second".into(),
            });
        assert!(held_while_starting(StartPhase::Preparing, &mission, false));
        assert!(held_while_starting(StartPhase::Submitted, &mission, false));
        let drag = SetupAction::DropRow {
            row: 1,
            group: SetupGroup::Spectators,
        };
        let back = SetupAction::Back;
        assert!(held_while_starting(StartPhase::Preparing, &edit, false));
        assert!(held_while_starting(StartPhase::Preparing, &drag, false));
        assert!(!held_while_starting(StartPhase::Preparing, &back, false));
        assert!(!held_while_starting(StartPhase::Preparing, &edit, true));
        assert!(held_while_starting(StartPhase::Submitted, &back, false));
        assert!(held_while_starting(StartPhase::Submitted, &edit, true));
        assert!(!held_while_starting(StartPhase::Idle, &edit, false));
    }

    #[test]
    fn refused_start_action_posts_start_refused_notice_only_for_start() {
        assert_eq!(
            refused_action_notice(&SetupAction::Start, true, true),
            Some("VERA:StartRefusedSetup")
        );
        assert_eq!(
            refused_action_notice(&SetupAction::Start, false, true),
            None
        );
        assert_eq!(
            refused_action_notice(&SetupAction::Start, true, false),
            None
        );
        assert_eq!(
            refused_action_notice(&SetupAction::Accept, true, true),
            None
        );
        assert_eq!(refused_action_notice(&SetupAction::Back, true, true), None);
        assert_eq!(
            refused_action_notice(
                &SetupAction::Select {
                    control: 0,
                    value: 0,
                },
                true,
                true,
            ),
            None
        );
    }

    #[test]
    fn validate_commit_countries_flushes_pending_room_countries_before_validation() {
        use crate::app::frontend::skirmish_session::{
            MultiplayerShellRuntime, cooperative::CooperativeError, skirmish_global_defaults,
        };
        use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
        use crate::assets::asset_manager::{
            AssetManager, MediaArchiveMode, test_support::audio_test_install,
        };
        use crate::rules::room_inis::OfficialRuleset;
        use crate::skirmish_launch::{LaunchCountry, SkirmishLaunchSession};

        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tests/fixtures/lobby/official_ruleset.json",
        ))
        .unwrap();
        let official: OfficialRuleset = serde_json::from_value(fixture["pin"].clone()).unwrap();
        let downloaded = fixture["pack"].as_str().unwrap().as_bytes();
        let dir = audio_test_install("commit-country-flush");
        std::fs::write(
            dir.path().join("expandmd01.mix"),
            crate::map::source::test_support::make_new_format_mix_bytes(&[
                ("rulesmd.ini", b"[Countries]\n0=PersonalOnly\n"),
                ("artmd.ini", b"[TESTTANK]\nVoxel=no\n"),
                ("aimd.ini", b"[AI]\nValue=1\n"),
            ]),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("VERA.INI"),
            "[MultiPlayer]\nSide=PersonalOnly\n",
        )
        .unwrap();
        let assets =
            AssetManager::with_mod(dir.path(), None, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        let (startup_rules, _) = process.initialize_sources_if_needed(&assets).unwrap();
        let mut shell = crate::app::shell_rules::ShellRules::new(startup_rules);
        let mut skirmish = crate::ui::skirmish_shell::SkirmishShellState::default();
        let mut multiplayer = MultiplayerShellRuntime::initialize(
            7,
            &mut process,
            Some(dir.path()),
            None,
            shell.rules(),
            skirmish_global_defaults(&skirmish),
        );
        process.return_from_loading(assets);

        let launch_fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let mut setup: SkirmishLaunchSession =
            serde_json::from_value(launch_fixture["launch"].clone()).unwrap();
        setup.humans[0].slot.country = LaunchCountry::from_country_index(1);
        setup.mode.override_file = "MPBattleMD.ini".into();

        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(setup.clone(), false, None, false)
            .unwrap();
        session.select_official_ruleset(official.clone()).unwrap();
        let pack = official
            .verify_download(downloaded, "MPBattleMD.ini")
            .unwrap();
        session.accept_room_inis(std::sync::Arc::new(pack)).unwrap();
        assert!(process.sync_room_inis(session.room_ini_inputs()).unwrap());

        // Without an intervening poll, the guest still holds only its personal 1-country roster.
        assert!(matches!(
            multiplayer.validate_network_countries(session.network_setup().unwrap()),
            Err(CooperativeError::InvalidCountryIndex { index: 1, count: 1 })
        ));

        // No-slide commit flushes the verified 2-country room roster before validating.
        validate_commit_countries(
            &session,
            &mut process,
            &mut shell,
            &mut skirmish,
            &mut multiplayer,
            false,
        )
        .unwrap();
        assert_eq!(
            process.multiplayer_countries().collect::<Vec<_>>(),
            [
                ("Americans", Some("First official")),
                ("French", Some("Second official")),
            ]
        );

        // Out-of-range indices are still rejected against the flushed room roster,
        // while campaign rooms skip country-index validation.
        let mut invalid = setup;
        invalid.humans[0].slot.country = LaunchCountry::from_country_index(2);
        session
            .accept_network_setup(invalid.clone(), false, None, false)
            .unwrap();
        let error = validate_commit_countries(
            &session,
            &mut process,
            &mut shell,
            &mut skirmish,
            &mut multiplayer,
            false,
        )
        .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<CooperativeError>(),
            Some(CooperativeError::InvalidCountryIndex { index: 2, count: 2 })
        ));
        validate_commit_countries(
            &session,
            &mut process,
            &mut shell,
            &mut skirmish,
            &mut multiplayer,
            true,
        )
        .unwrap();

        // Clearing room INIs back to the personal 1-country install on the same frame
        // must also flush before validation even when `session.room_inis()` is `None`.
        let mut personal_setup = invalid;
        personal_setup.humans[0].slot.country = LaunchCountry::from_country_index(1);
        session.leave_network();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(personal_setup, false, None, false)
            .unwrap();
        assert!(session.room_inis().is_none());
        assert!(process.sync_room_inis(session.room_ini_inputs()).unwrap());
        let restored_error = validate_commit_countries(
            &session,
            &mut process,
            &mut shell,
            &mut skirmish,
            &mut multiplayer,
            false,
        )
        .unwrap_err();
        assert!(matches!(
            restored_error.downcast_ref::<CooperativeError>(),
            Some(CooperativeError::InvalidCountryIndex { index: 1, count: 1 })
        ));
    }
}
