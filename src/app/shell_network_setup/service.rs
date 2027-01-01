//! Decoded LAN/WOL service results. The LAN transport and controlled captures
//! share these shell boundaries; this owner applies admission and UI effects.

use super::*;
use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
use crate::app::frontend::online_owners::{MultiplayerSetupOwner, WolArtOwner};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::lan_service::LanService;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, PeerChoicesChange, SessionMode};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_lan::ChatTargets;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolVisit;
use crate::app::shell_wol::lobby::WolLobbyGlobals;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::skirmish_launch::{LaunchTeam, SkirmishLaunchSession, SkirmishLocalSlot};
use crate::ui::lan_shell::LanChatLine;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::modal::ShellBox;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::util::config::GameConfig;
use crate::util::time::Instant;

pub use crate::app::match_protocol::network_setup::{HostOptions, NetworkSetupEvent};

/// A LAN guest's room closed because its host left or stopped answering.
pub const HOST_LEFT_LABEL: &str = "VERA:HostLeftRoomClosed";

/// Plain-data transition requested by [`service_event`] for `online_driver::setup`
/// (`Layer::Entry`) to apply after flushing UI sounds.
#[must_use = "a setup service outcome runs only when online_driver::setup applies it"]
pub enum SetupServiceOutcome {
    None,
    FailExternalLaunch(&'static str),
    FailExternalLaunchAndErr {
        message: &'static str,
        error: anyhow::Error,
    },
    FinishGo {
        seed: u32,
        dialog: SetupDialog,
        external: bool,
    },
    LeaveAfterHostLeft {
        dialog: SetupDialog,
        notice: bool,
    },
    LeaveAfterKicked {
        dialog: SetupDialog,
    },
    WolNegotiatedStart {
        seed: u32,
        dialog: SetupDialog,
        external: bool,
        quick_match: bool,
    },
    WolStartAborted,
}

pub fn service_event(
    platform: &mut PlatformState,
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    route: ShellRoute,
    skirmish_shell_state: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    wol_art: &mut WolArtOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    lan_service: Option<&LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sounds: &mut UiSounds,
    event: NetworkSetupEvent,
) -> anyhow::Result<SetupServiceOutcome> {
    // The route stays NetworkSetup until the match returns, but GO's handoff
    // drops the setup protocol: later setup packets have no receiver. VERA:
    // a lobby visitor's room goes on hidden behind the lobby page.
    anyhow::ensure!(
        (route == ShellRoute::NetworkSetup
            || crate::app::shell_wol::lobby::visiting(wol.as_ref())
            || super::quick_match(protocol.as_ref())
            || super::external(protocol.as_ref()))
            && protocol.is_some(),
        "no network setup is active"
    );
    let dialog = super::dialog(wol.as_ref(), shell_layout, session, session_mode);
    if super::external(protocol.as_ref())
        && !dialog.wol()
        && matches!(
            event,
            NetworkSetupEvent::HostLeft
                | NetworkSetupEvent::ParticipantLeft { .. }
                | NetworkSetupEvent::Kicked
        )
    {
        // A direct spawn has no room to return to: a participant whose setup
        // lease expired before GO ends the launch. One whose launch differs
        // derives another scope (`DirectAdmission::derive`) and never answers.
        return Ok(SetupServiceOutcome::FailExternalLaunch(
            "a direct participant did not respond (unreachable, or its spawn.ini, \
             Options rules or VERA20k build differ)",
        ));
    }
    // LAN-only packets: WOL negotiates timing and the map after OnGameStart
    // (0x794BA0), and its host-left/kick sinks are not established.
    anyhow::ensure!(
        !dialog.wol()
            || !matches!(
                event,
                NetworkSetupEvent::Timing { .. }
                    | NetworkSetupEvent::HostGo { .. }
                    | NetworkSetupEvent::GoCompleted
                    | NetworkSetupEvent::ControlledGoCompleted
                    | NetworkSetupEvent::GoAcknowledged { .. }
                    | NetworkSetupEvent::HostLeft
                    | NetworkSetupEvent::Kicked
            ),
        "LAN setup packet in a WOL setup"
    );
    anyhow::ensure!(
        dialog.wol()
            || !matches!(
                event,
                NetworkSetupEvent::GameStarted { .. }
                    | NetworkSetupEvent::Teams(_)
                    | NetworkSetupEvent::VerifyStarted { .. }
                    | NetworkSetupEvent::PeerConnected { .. }
                    | NetworkSetupEvent::Negotiated { .. }
            ),
        "WOL setup event in a LAN setup"
    );
    match event {
        NetworkSetupEvent::ParticipantJoined(human) if dialog.wol() => {
            let name = human.name.clone();
            session.add_network_participant(human)?;
            tell_joined(
                renderer,
                route,
                multiplayer_setup,
                protocol.as_ref(),
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                dialog,
                &name,
            );
            // Join sink 0x7A6625: every acceptance clears, Accept enables.
            super::wol::clear_guest_acceptance(protocol, session)?;
            // Sink vt+0x28 plays [AudioVisual] PlayerJoined (0x750920) for a
            // remote game-channel join.
            sounds.push(UiSound::PlayerJoined);
            if dialog.host {
                // VERA: the host may wait in another window, which hears no
                // sound (the activation edge stops the primary output).
                platform.request_attention(false);
            }
            let quick_match = super::quick_match(protocol.as_ref());
            if dialog.host && quick_match {
                // 0x007A6DC2..0x007A6E50: modes 1/2 parse the matchbot's
                // Start payload [0xB73714] (0x5E3D10) and select its
                // scenario.
                match crate::app::shell_wol::quick_match::start_options(wol.as_ref()) {
                    Some(options) => {
                        let outcome = service_event(
                            platform,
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
                            wol_art,
                            dialogs,
                            shell_layout,
                            maps,
                            lan_service,
                            session,
                            session_mode,
                            rules,
                            process_assets,
                            strings,
                            sounds,
                            NetworkSetupEvent::HostSetup(options),
                        )?;
                        if !matches!(outcome, SetupServiceOutcome::None) {
                            return Ok(outcome);
                        }
                    }
                    None => log::warn!("WOL Quick Match host has no matchbot options"),
                }
            }
            if dialog.host {
                // 0x7A6E5A: 0x5E2FA0, the mode's +94 (Cooperative's C0)
                // before the observer row, names and options.
                super::cooperative::guest_joined(
                    renderer,
                    route,
                    skirmish_shell_state,
                    multiplayer_shell_runtime,
                    multiplayer_setup,
                    protocol,
                    wol,
                    dialogs,
                    shell_layout,
                    maps,
                    session,
                    session_mode,
                    strings,
                )?;
            }
            if dialog.host {
                // 0x7A6E7D..9E: observer row, slot names, options, then
                // the refreshed advertisement (0x78F000, skipped in modes
                // 1-3 at 0x7A6B0D).
                let row = session.network_observer_row().unwrap_or(8);
                let protocol = protocol.as_mut().expect("setup owns protocol");
                protocol.requests.extend([
                    NetworkSetupRequest::ObserverSlot { name, row },
                    NetworkSetupRequest::PublishRoster,
                    NetworkSetupRequest::PublishOptions,
                ]);
                if !quick_match {
                    protocol.requests.push(NetworkSetupRequest::Advertise);
                }
            }
        }
        NetworkSetupEvent::ParticipantJoined(mut human) => {
            if dialog.host {
                // 0x5E1945..0x5E1973: the mode's +1C/+28 country check.
                super::cooperative::admit_join_country(
                    multiplayer_shell_runtime,
                    session,
                    &mut human.slot,
                );
                super::bans::admit_slot(session, rules, &mut human.slot);
            }
            let name = human.name.clone();
            session.add_network_participant(human)?;
            tell_joined(
                renderer,
                route,
                multiplayer_setup,
                protocol.as_ref(),
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                dialog,
                &name,
            );
            // Type3 admission5E0770 and accepted host type6 at5E1B32.
            // This adapter is the admitted setup (membership>=2); repeated
            // discovery packets never manufacture another participant/cue.
            sounds.push(UiSound::PlayerJoined);
            if dialog.host {
                // VERA: as in a WOL room, the host may be in another window.
                platform.request_attention(false);
                // 0x5E1B5A..0x5E1BF2: the options, the 0x16 roster to every
                // guest, then 0x5E2FA0's mode +94.
                protocol
                    .as_mut()
                    .expect("setup owns protocol")
                    .republish_setup();
                super::cooperative::guest_joined(
                    renderer,
                    route,
                    skirmish_shell_state,
                    multiplayer_shell_runtime,
                    multiplayer_setup,
                    protocol,
                    wol,
                    dialogs,
                    shell_layout,
                    maps,
                    session,
                    session_mode,
                    strings,
                )?;
            }
        }
        NetworkSetupEvent::ParticipantLeft { index } => {
            let name = session
                .network_setup()
                .and_then(|launch| launch.humans.get(index))
                .map(|human| human.name.clone());
            session.remove_network_participant(index)?;
            if let Some(name) = name.as_deref()
                && let Some(chooser) = skirmish_shell_state.choose_map_modal_mut()
            {
                chooser.guest_left(name);
            }
            // Online the part sink tells it, as it knows a kick
            // (super::wol::user_left).
            if !dialog.wol()
                && let Some(name) = name
            {
                tell_room(
                    renderer,
                    route,
                    multiplayer_setup,
                    wol,
                    dialogs,
                    shell_layout,
                    session,
                    session_mode,
                    dialog,
                    "VERA:PlayerLeftRoom",
                    &name,
                );
            }
            if dialog.wol() {
                // The part sink 0x785740 played PlayerLeft and clears the
                // acceptances itself (super::wol::user_left).
                super::cooperative::guest_left(
                    game_config,
                    skirmish_shell_state,
                    skirmish_aux,
                    multiplayer_shell_runtime,
                    protocol,
                    maps,
                    session,
                    process_assets,
                )?;
                return Ok(SetupServiceOutcome::None);
            }
            // A VERA room's host moves its open spectator row after a leave;
            // online the part sink's options carry it.
            if dialog.host && session.network_several_observers() {
                protocol
                    .as_mut()
                    .expect("setup owns protocol")
                    .republish_setup();
            }
            // Original5E10F2..5E1114 plays Rules+6BC only after endpoint
            // admission/removal while membershipAC0264>=2. This adapter is
            // admitted setup (state2), not a participant-count predicate.
            // Host disappearance has already cleared native membership and
            // uses the separate silent HostLeft return below.
            sounds.push(UiSound::PlayerLeft);
            super::cooperative::guest_left(
                game_config,
                skirmish_shell_state,
                skirmish_aux,
                multiplayer_shell_runtime,
                protocol,
                maps,
                session,
                process_assets,
            )?;
        }
        NetworkSetupEvent::PlayerChoices {
            index,
            mut choices,
            mut observer,
        } => {
            // A guest's own seat and team pick keep to the room's teams.
            let refused = session.admit_network_team(index, &mut choices, &mut observer);
            let mut change = accept_peer_choices(
                wol.as_ref(),
                multiplayer_shell_runtime,
                shell_layout,
                session,
                session_mode,
                rules,
                index,
                choices,
                observer,
            )?;
            change.options |= refused;
            publish_choices(
                wol.as_ref(),
                protocol,
                shell_layout,
                session,
                session_mode,
                change,
            );
        }
        NetworkSetupEvent::Teams(moves) => {
            // Moves made before one fails still publish.
            let mut change = PeerChoicesChange::default();
            let mut result = Ok(());
            for (index, team) in moves {
                match move_team(
                    wol.as_ref(),
                    multiplayer_shell_runtime,
                    shell_layout,
                    session,
                    session_mode,
                    rules,
                    index,
                    team,
                ) {
                    Ok(moved) => {
                        change.roster |= moved.roster;
                        change.options |= moved.options;
                    }
                    Err(error) => {
                        result = Err(error);
                        break;
                    }
                }
            }
            publish_choices(
                wol.as_ref(),
                protocol,
                shell_layout,
                session,
                session_mode,
                change,
            );
            result?;
        }
        NetworkSetupEvent::PlayerReady { index, accepted } => {
            session.set_network_player_ready(index, accepted)?;
            // Native never automatically restarts when the last A1 arrives.
        }
        NetworkSetupEvent::MapStatus { index, status } => {
            // 0x5E39C0 (the K arm, 0x5E4C39): only the host screens C2/BC
            // take it (0x5E4C3D..0x5E4C57); the local node always holds its
            // map; K0 and K2 print the sender and map name. VERA: only when
            // the K is news, since online guests repeat it every revision.
            anyhow::ensure!(status <= 2, "unknown native K status");
            if !session.host() {
                return Ok(SetupServiceOutcome::None);
            }
            let launch = session
                .network_setup()
                .ok_or_else(|| anyhow::anyhow!("no admitted setup"))?;
            let status = if index == launch.local_player_index {
                1
            } else {
                status
            };
            let name = launch
                .humans
                .get(index)
                .ok_or_else(|| anyhow::anyhow!("no participant {index}"))?
                .name
                .clone();
            let news = session.report_network_map_status(index, status)?;
            let key = match status {
                0 => Some("GUI:HostNoMap"),
                2 => Some("GUI:HostMapTransfer"),
                _ => None,
            };
            if let Some(key) = key.filter(|_| news) {
                let map = super::map_display_name(maps.catalog(), session)
                    .unwrap_or_default()
                    .to_owned();
                super::chat_notice(
                    renderer,
                    route,
                    multiplayer_setup,
                    wol,
                    dialogs,
                    shell_layout,
                    session,
                    session_mode,
                    strings,
                    key,
                    &[
                        crate::assets::csf_file::CsfArg::Str(&name),
                        crate::assets::csf_file::CsfArg::Str(&map),
                    ],
                );
            }
        }
        NetworkSetupEvent::CampaignHostSetup { options, room } => {
            if super::start_phase(protocol.as_ref()).submitted()
                || crate::app::shell_wol::in_match(wol.as_ref())
            {
                return Ok(SetupServiceOutcome::None);
            }
            anyhow::ensure!(
                dialog.wol() && !dialog.host && !super::quick_match(protocol.as_ref()),
                "invalid online campaign options receiver"
            );
            room.validate()?;
            let speed = options.launch.options.game_speed;
            let verified = campaign_room::verify_current(game_config, process_assets, &room);
            session.accept_network_host_setup(
                options.launch,
                options.vacancies,
                options.map_metadata.player_capacity,
                options.observer_row,
                false,
            )?;
            if let Some(seed) = options.seed {
                session.set_network_start_seed(seed)?;
            }
            session.accept_campaign_room(Some(room), speed)?;
            if let Err(error) = &verified {
                log::info!("Online campaign files refused: {error:#}");
            }
            campaign_room::report_local_files(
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
                verified.is_ok(),
            )?;
        }
        NetworkSetupEvent::HostSetup(HostOptions {
            launch,
            map_metadata,
            vacancies,
            observer_row,
            cooperative_difficulty,
            seed,
        }) => {
            // 0x5E3E73..0x5E3E90: a WOL parse drops every option text while
            // the game runs ([0xB77DC1]) or a StartGame is pending ([0xB77E28]).
            if dialog.wol()
                && (crate::app::shell_wol::in_match(wol.as_ref())
                    || super::start_phase(protocol.as_ref()).submitted())
            {
                return Ok(SetupServiceOutcome::None);
            }
            if session.campaign_room().is_some() {
                session.accept_campaign_room(None, launch.options.game_speed)?;
            }
            // Only a Quick Match host parses options it did not author.
            let quick_match = super::quick_match(protocol.as_ref());
            anyhow::ensure!(
                !dialog.host || quick_match,
                "a host cannot receive guest-authored host setup"
            );
            if let Some(file) = launch.selected_map_file.as_deref()
                && let Err(error) = super::maps::validate_room_map_name(file)
            {
                if fail_go_handoff_with_notice(
                    multiplayer_setup,
                    protocol,
                    dialogs,
                    strings,
                    "TXT_UNABLE_PLAY_WAAUGH",
                    "TXT_UNABLE_PLAY_WAAUGH",
                ) {
                    return Ok(SetupServiceOutcome::FailExternalLaunchAndErr {
                        message: "the direct start handshake failed",
                        error,
                    });
                }
                return Err(error);
            }
            let before = session
                .network_setup()
                .ok_or_else(|| anyhow::anyhow!("no admitted setup"))?
                .clone();
            // 0x5E5411..0x5E541D: the current mode's +24 on every parse.
            if super::cooperative::current(session) {
                multiplayer_shell_runtime
                    .cooperative_parts()
                    .progress
                    .request_refresh();
            }
            let mode_changed = before.mode.id != launch.mode.id;
            let map_changed =
                session.network_map_requires_verification(&launch, &map_metadata)?;
            // ParsePacket5E51C4..5E5409 verifies only map-field changes,
            // independently of the later general-option acceptance flag.
            // A qualified local record supplies its title;
            // otherwise the accepted host metadata remains sufficient for BD.
            let local_map = if map_changed {
                launch.selected_map_file.as_deref().and_then(|file| {
                    let config = game_config?;
                    let assets = process_assets.manager()?;
                    maps.catalog()
                        .verify_network_map(file, &map_metadata, &config.paths.ra2_dir, assets)
                        .map(|verified| {
                            let loose = matches!(
                                verified.source,
                                crate::map::source::LoadedMapSource::Loose { .. }
                            );
                            (verified.title(), loose)
                        })
                })
            } else {
                None
            };
            // 0x005E7604..0x005E76E8: a WOL guest skips the loose-file test
            // only for an unofficial name holding both ".MPR" and ".YRM".
            let local_map_loose = local_map.as_ref().is_some_and(|(_, loose)| {
                let upper = launch
                    .selected_map_file
                    .as_deref()
                    .unwrap_or_default()
                    .to_ascii_uppercase();
                *loose
                    && dialog.wol()
                    && (map_metadata.official
                        || !(upper.contains(".MPR") && upper.contains(".YRM")))
            });
            let local_map = local_map.map(|(name, _)| name);
            let map_admission = if map_changed {
                let file = launch
                    .selected_map_file
                    .as_deref()
                    .filter(|file| !file.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("host options have no map"))?;
                Some(map_metadata.admission(file, local_map.is_some()))
            } else {
                None
            };
            session.accept_network_host_setup(
                launch,
                vacancies,
                map_metadata.player_capacity,
                observer_row,
                quick_match,
            )?;
            session.accept_network_map_metadata(
                map_metadata,
                local_map.as_deref(),
                map_changed,
            )?;
            if !dialog.host {
                tell_moved(
                    renderer,
                    route,
                    multiplayer_setup,
                    protocol,
                    wol,
                    dialogs,
                    shell_layout,
                    lan_service,
                    session,
                    session_mode,
                    rules,
                    strings,
                    mode_changed,
                );
            }
            // 0x5E542B..0x5E5466: a changed mode's +9C/+20, then +7C.
            if mode_changed {
                super::cooperative::mode_entered(
                    game_config,
                    skirmish_shell_state,
                    skirmish_aux,
                    multiplayer_shell_runtime,
                    protocol.as_ref(),
                    maps,
                    session,
                    process_assets,
                )?;
            }
            if let Some(admission) = map_admission {
                apply_local_map_admission(
                    renderer,
                    route,
                    multiplayer_setup,
                    protocol,
                    wol,
                    dialogs,
                    shell_layout,
                    maps,
                    session,
                    session_mode,
                    strings,
                    admission,
                )?;
            }
            // 0x005E57DA → 0x005E74E0: a material change frees the preview
            // (0x005E74E9..0x005E7513). RESIDUAL: a guest that cannot verify
            // the map does not ask the host for one (LAN 0x1B, 0x005E7586;
            // WOL P, 0x007A81B8): the map prefetch delivers its preview.
            if map_changed {
                let protocol = protocol.as_mut().expect("setup owns protocol");
                protocol.invalidate_received_preview(map_changed);
                protocol.local_map_verified = local_map.is_some();
                protocol.local_map_loose = local_map_loose;
            }
            // 0x007A7F72: modes 1-3 skip the guest's preview handling.
            if dialog.wol() && !dialog.host && !quick_match {
                super::wol::options_preview(protocol, session);
            }
            // Full options5E5AAB updates persistent Color for the local name,
            // independently of raw ColorEx and the two country preferences.
            let local_color = session
                .network_setup()
                .expect("accepted setup")
                .local_slot()
                .color_index;
            multiplayer_shell_runtime.accept_network_local_color(local_color);
            // The owner validates source identities and normalizes raw AI row
            // order before the native material-change comparison.
            // Original5E5E0A..5E5E1A combines the independent mapsame and
            // general-options flags. Map verification/K is already complete;
            // metadata or mode changes must also retire local acceptance.
            let material = map_changed
                || settings_materially_changed(
                    &before,
                    session.network_setup().expect("accepted setup"),
                )
                || multiplayer_shell_runtime.cooperative_difficulty() != cooperative_difficulty;
            multiplayer_shell_runtime.set_cooperative_difficulty(cooperative_difficulty);
            if let Some(seed) = seed {
                session.set_network_start_seed(seed)?;
            }
            if material {
                invalidate_local_acceptance(protocol, session)?;
            }
            shell_art.clear_map_preview();
            if dialog.wol() && !dialog.host && quick_match {
                super::wol::quick_match_accept(wol.as_ref(), protocol, session);
            }
        }
        NetworkSetupEvent::StartPrompt => {
            let index = session
                .network_setup()
                .ok_or_else(|| anyhow::anyhow!("no admitted setup"))?
                .local_player_index;
            let ready = session.network_player_ready(index);
            let protocol = protocol.as_mut().expect("setup owns protocol");
            if dialog.host
                || protocol.locked
                || protocol.quick_match
                || protocol.external
                || protocol.start_phase.in_progress()
            {
                return Ok(SetupServiceOutcome::None);
            }
            protocol.start_requested = true;
            // WOL 7A2750 also enables Accept before flashing it; VERA's modern
            // online room keeps refuse_local_acceptance in charge of eligibility.
            if dialog.wol() && !dialog.modern {
                protocol.accept_eligible = true;
            }
            if !ready {
                // VERA: the host waits for this player's Accept; one in
                // another window would not see it flash.
                platform.request_attention(true);
                let text = strings.label("GUI:HostGameStartJoiner", "GUI:HostGameStartJoiner");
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
                    LanChatLine {
                        text: text.encode_utf16().collect(),
                        color: u32::MAX,
                    },
                );
            }
        }
        NetworkSetupEvent::Timing {
            protocol: net_protocol,
            response_times,
        } => {
            anyhow::ensure!(
                session.host() || protocol.as_ref().is_some_and(|p| p.locked),
                "guest final timing follows the accepted GO/map preparation"
            );
            let mut reads = 0;
            session.prepare_network_timing(net_protocol, || {
                let value = response_times[reads];
                reads += 1;
                value
            })?;
        }
        NetworkSetupEvent::HostGo {
            agreed_seed,
            max_ahead_frames,
        } => {
            anyhow::ensure!(!session.host(), "host cannot receive guest-authored GO");
            let current = session.network_start_seed();
            anyhow::ensure!(
                current.is_none_or(|seed| seed == agreed_seed),
                "GO changed the admitted seed"
            );
            session.set_network_start_seed(agreed_seed)?;
            let protocol = protocol.as_mut().expect("setup owns protocol");
            protocol.locked = true;
            protocol.lan_go = Some(LanGoWait::GuestPreparing);
            protocol
                .requests
                .push(NetworkSetupRequest::PrepareMapForHandoff {
                    received_budget: max_ahead_frames,
                });
            shell_art.clear_map_preview();
        }
        NetworkSetupEvent::GoAcknowledged { source_index } => {
            anyhow::ensure!(dialog.host && !dialog.wol(), "GO reply has no LAN host receiver");
            let protocol = protocol.as_mut().expect("setup");
            if let Some(phase) = protocol.lan_go.as_mut() {
                phase.acknowledge(source_index);
            }
        }
        NetworkSetupEvent::GoCompleted => {
            anyhow::ensure!(
                protocol
                    .as_ref()
                    .is_some_and(|protocol| matches!(protocol.lan_go, Some(LanGoWait::Complete))),
                "physical GO completion preceded its native wait"
            );
            return finish_go(platform, wol.as_ref(), protocol, shell_layout, session, session_mode);
        }
        NetworkSetupEvent::ControlledGoCompleted => {
            prepare_local_map_for_handoff(
                game_config,
                multiplayer_shell_runtime,
                protocol.as_ref(),
                maps,
                session,
                process_assets,
            )?;
            return finish_go(platform, wol.as_ref(), protocol, shell_layout, session, session_mode);
        }
        NetworkSetupEvent::CooperativeCampaign(text) => {
            // The 'C' arm (0x005E43CE) follows the parse's WOL drop of every
            // option text (0x005E3E73..0x005E3E90), as HostSetup does.
            if dialog.wol()
                && (crate::app::shell_wol::in_match(wol.as_ref())
                    || super::start_phase(protocol.as_ref()).submitted())
            {
                return Ok(SetupServiceOutcome::None);
            }
            super::cooperative::campaign_received(
                skirmish_shell_state,
                multiplayer_shell_runtime,
                protocol.as_ref(),
                maps,
                session,
                &text,
            )?;
        }
        NetworkSetupEvent::HostLeft => {
            // The setup closes: only Cooperative +0x90's last step, the
            // names, matters.
            if session
                .network_setup()
                .is_some_and(|launch| launch.mode.class.uses_cooperative_setup())
            {
                multiplayer_shell_runtime.clear_network_cooperative_partners();
            }
            // LAN Type 10 (0x005E10F2..0x005E1114) keeps its silent native exit.
            let notice = !shell_layout.native_controls();
            return Ok(SetupServiceOutcome::LeaveAfterHostLeft { dialog, notice });
        }
        NetworkSetupEvent::Kicked => {
            let mut targets = ChatTargets {
                route,
                lan: None,
                multiplayer_setup,
                wol,
            };
            crate::app::shell_lan::report_error(
                renderer,
                &mut targets,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                sounds,
                "TXT_REQUEST_DENIED",
            );
            return Ok(SetupServiceOutcome::LeaveAfterKicked { dialog });
        }
        NetworkSetupEvent::GameStarted { users, pings } => {
            super::wol::game_started(wol, wol_art, protocol, dialogs, session, users, pings)?;
        }
        NetworkSetupEvent::VerifyStarted { pairs } => {
            if pairs {
                super::wol::verify_connected(protocol, 0)?;
            }
        }
        NetworkSetupEvent::PeerConnected { node } => super::wol::verify_connected(protocol, node)?,
        NetworkSetupEvent::Negotiated { result } => {
            return super::wol::negotiated(
                platform,
                shell_art,
                wol,
                protocol,
                shell_layout,
                session,
                session_mode,
                strings,
                result,
            );
        }
    }
    Ok(SetupServiceOutcome::None)
}

/// The host checks a guest's `R`: in either room its slot passes the bans.
/// WOL's receiver (`0x007A8260`) then checks the country by the mode's
/// +0x1C: Cooperative's (0x5C17B0) admits its campaign's countries, the
/// other modes' (0x5D67A0) any. LAN's Type18 receiver (`0x005E0D1C`) has no
/// such check.
fn accept_peer_choices(
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    index: usize,
    mut choices: SkirmishLocalSlot,
    observer: bool,
) -> anyhow::Result<PeerChoicesChange> {
    super::bans::admit_slot(session, rules, &mut choices);
    if !super::dialog(wol, shell_layout, session, session_mode).wol() {
        return session.accept_lan_peer_choices(index, choices, observer);
    }
    let countries = super::cooperative::current(session)
        .then(|| multiplayer_shell_runtime.cooperative_player_countries())
        .flatten();
    session.accept_network_peer_choices(index, choices, observer, countries.as_deref())
}

/// `/balance`'s move of participant `index` to `team`.
fn move_team(
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    index: usize,
    team: u8,
) -> anyhow::Result<PeerChoicesChange> {
    move_player(
        wol,
        multiplayer_shell_runtime,
        shell_layout,
        session,
        session_mode,
        rules,
        index,
        LaunchTeam::Team(team),
        false,
    )
}

/// The host moves participant `index` to `team`, and to the spectators or
/// into a seat as `observer` says: a guest's row as the guest's own `R`
/// would (LAN's Type18 receiver in a LAN room), the host's own as its own
/// Team list does (`actions::select`). `/balance` and VERA's room headers
/// and row lists move players through it.
pub(super) fn move_player(
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    index: usize,
    team: LaunchTeam,
    observer: bool,
) -> anyhow::Result<PeerChoicesChange> {
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no network setup"))?;
    let human = launch
        .humans
        .get(index)
        .ok_or_else(|| anyhow::anyhow!("unknown participant"))?;
    let mut choices = human.slot.clone();
    choices.team = team;
    place_player(
        wol,
        multiplayer_shell_runtime,
        shell_layout,
        session,
        session_mode,
        rules,
        index,
        choices,
        observer,
    )
}

/// VERA's host sets a player's whole row: a guest's as the guest's own
/// choices would (`accept_peer_choices`), checked as those are, its own as
/// its own, watching or playing again as a guest would.
pub(super) fn place_player(
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    index: usize,
    choices: SkirmishLocalSlot,
    observer: bool,
) -> anyhow::Result<PeerChoicesChange> {
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no network setup"))?;
    let human = launch
        .humans
        .get(index)
        .ok_or_else(|| anyhow::anyhow!("unknown participant"))?;
    if index != launch.local_player_index {
        return accept_peer_choices(
            wol,
            multiplayer_shell_runtime,
            shell_layout,
            session,
            session_mode,
            rules,
            index,
            choices,
            observer,
        );
    }
    if observer != human.is_observer() {
        return session.move_network_host(choices, observer);
    }
    let row = human
        .raw_slot_index
        .ok_or_else(|| anyhow::anyhow!("moves name seated rows"))?;
    session.set_network_row_choices(row, choices)?;
    Ok(PeerChoicesChange {
        roster: false,
        options: true,
    })
}

/// 0x5EC9F0's advertisement 0x78F000, 0x77DB90's slot names, then 0x5E32D0's
/// options and the repaint 0x783C80, for what accepted choices changed. A
/// LAN room has no advertisement.
pub(super) fn publish_choices(
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    change: PeerChoicesChange,
) {
    let wol = super::dialog(wol, shell_layout, session, session_mode).wol();
    let protocol = protocol.as_mut().expect("setup owns protocol");
    if change.roster {
        if wol {
            protocol.requests.push(NetworkSetupRequest::Advertise);
        }
        protocol.requests.push(NetworkSetupRequest::PublishRoster);
    }
    if change.options {
        protocol.requests.push(NetworkSetupRequest::PublishOptions);
    }
}

/// VERA's room tells a guest in its own chat when the host's options move
/// it to another team, to the spectators or into a seat: the host's Team
/// list, row list or `/balance`. Where the guest asked to be is its own
/// move (`actions::commit_row`), and a new mode may reset every team, so
/// neither is told. A guest in the join queue hears its place when it joins
/// or moves up, and when a seat comes free for it.
fn tell_moved(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lan_service: Option<&LanService>,
    session: &MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    mode_changed: bool,
) {
    let several = session.network_several_observers();
    let Some(launch) = session.network_setup() else {
        return;
    };
    let local = launch.local_player();
    let place = (local.slot.team, local.is_observer());
    let queue_place = session.network_queue_place(launch.local_player_index);
    // Online the user list names the host; on LAN its admission does, and
    // VERA's rooms seat it first.
    let host_name = protocol
        .as_ref()
        .and_then(|protocol| protocol.wol_host.clone())
        .or_else(|| {
            crate::app::lan_service::admitted_host_room(lan_service).map(|(name, _)| name)
        })
        .or_else(|| {
            launch
                .humans
                .iter()
                .find(|human| human.raw_slot_index == Some(0))
                .map(|human| human.name.clone())
        })
        .unwrap_or_default();
    let Some(protocol) = protocol.as_mut() else {
        return;
    };
    let moved = protocol
        .host_placed(place)
        .filter(|_| several && !mode_changed);
    let queued = std::mem::replace(&mut protocol.queue_place, queue_place);
    let name: &dyn std::fmt::Display = &host_name;
    let text = match (moved, queue_place) {
        // A seat from the queue is the queue's, not a move of the host's.
        _ if queued.is_some() && !place.1 => crate::i18n::tr("VERA:QueueSeated"),
        (_, Some(now)) if queued != Some(now) => {
            crate::i18n::tr_fill("VERA:QueuePlace", &[("place", &now)])
        }
        (Some(HostMove::Team(team)), _) => crate::i18n::tr_fill(
            "VERA:HostMovedYouToTeam",
            &[
                ("name", name),
                ("letter", &super::view::team_letter(rules, strings, team)),
            ],
        ),
        (Some(HostMove::OffTeam), _) => {
            crate::i18n::tr_fill("VERA:HostMovedYouOffTeam", &[("name", name)])
        }
        (Some(HostMove::Spectators), _) => {
            crate::i18n::tr_fill("VERA:HostMovedYouToSpectators", &[("name", name)])
        }
        (Some(HostMove::Seat), _) => {
            crate::i18n::tr_fill("VERA:HostGaveYouSeat", &[("name", name)])
        }
        (None, _) => return,
    };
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
        LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
}

/// VERA's room tells everyone in it who came in (`VERA:PlayerJoinedRoom`)
/// and who left (`VERA:PlayerLeftRoom`); gamemd's rooms only play
/// [AudioVisual] PlayerJoined and PlayerLeft.
pub(super) fn tell_room(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    dialog: SetupDialog,
    key: &str,
    name: &str,
) {
    if !dialog.modern {
        return;
    }
    let text = crate::i18n::tr_fill(key, &[("name", &name)]);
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
        LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
}

/// VERA's room tells a join once it has settled (`quiet_joins_until`).
fn tell_joined(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: Option<&NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    dialog: SetupDialog,
    name: &str,
) {
    let quiet = protocol
        .and_then(|protocol| protocol.quiet_joins_until)
        .is_some_and(|until| Instant::now() < until);
    if !quiet {
        tell_room(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            dialog,
            "VERA:PlayerJoinedRoom",
            name,
        );
    }
}

/// Verify through the existing map owner before the transport queues Type13.
/// A missing or mismatched map is not a successful local handoff. Returns
/// `Err((error, true))` when an external direct launch must also fail.
pub fn prepare_lan_guest_handoff(
    game_config: Option<&GameConfig>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    dialogs: &mut DialogController,
    maps: &Maps,
    session: &mut MatchSession,
    process_assets: &ProcessAssets,
    strings: &Strings,
) -> Result<(), (anyhow::Error, bool)> {
    if !protocol
        .as_ref()
        .is_some_and(|protocol| matches!(protocol.lan_go, Some(LanGoWait::GuestPreparing)))
    {
        return Err((anyhow::anyhow!("no guest GO map preparation is pending"), false));
    }
    if let Err(error) = prepare_local_map_for_handoff(
        game_config,
        multiplayer_shell_runtime,
        protocol.as_ref(),
        maps,
        session,
        process_assets,
    ) {
        let external = fail_go_handoff_with_notice(
            multiplayer_setup,
            protocol,
            dialogs,
            strings,
            "TXT_UNABLE_PLAY_WAAUGH",
            "TXT_UNABLE_PLAY_WAAUGH",
        );
        return Err((error, external));
    }
    protocol.as_mut().expect("checked setup").lan_go = Some(LanGoWait::GuestSending);
    Ok(())
}

/// Which notice a failed GO handoff opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoFailure {
    /// The handoff could not go on.
    Handoff,
    /// GO's delivery failed: the other system is not responding.
    Delivery,
}

impl GoFailure {
    /// The notice's string label and its fallback text.
    pub fn notice(self) -> (&'static str, &'static str) {
        match self {
            Self::Handoff => ("TXT_UNABLE_PLAY_WAAUGH", "TXT_UNABLE_PLAY_WAAUGH"),
            Self::Delivery => (
                "TXT_SYSTEM_NOT_RESPONDING",
                "The other system is not responding.",
            ),
        }
    }
}

/// Record a GO handoff failure and open its notice modal, returning `true`
/// when an external direct launch must terminate instead.
pub fn fail_go_handoff_with_notice(
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    dialogs: &mut DialogController,
    strings: &Strings,
    label: &str,
    fallback: &str,
) -> bool {
    fail_go_handoff_with_message(
        multiplayer_setup,
        protocol,
        dialogs,
        strings,
        strings.label(label, fallback),
    )
}

/// Record a GO handoff failure with a preformatted notice message, returning
/// `true` when an external direct launch must terminate instead.
pub fn fail_go_handoff_with_message(
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    dialogs: &mut DialogController,
    strings: &Strings,
    message: String,
) -> bool {
    if protocol.as_ref().is_some_and(|protocol| {
        matches!(
            protocol.lan_go,
            Some(LanGoWait::Failed | LanGoWait::HandingOff)
        )
    }) {
        return false;
    }
    if super::external(protocol.as_ref()) {
        if let Some(protocol) = protocol.as_mut() {
            protocol.lan_go = Some(LanGoWait::Failed);
        }
        return true;
    }
    let ok = strings.label("TXT_OK", "OK");
    multiplayer_setup.as_mut().expect("setup interaction").notice =
        Some(ShellBox::notice(message, ok));
    let protocol = protocol.as_mut().expect("setup owner");
    protocol.return_after_notice = true;
    protocol.lan_go = Some(LanGoWait::Failed);
    dialogs.push(crate::ui::shell::descriptor::DialogResourceId(0xCE));
    false
}

fn prepare_local_map_for_handoff(
    game_config: Option<&GameConfig>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    protocol: Option<&NetworkSetupProtocol>,
    maps: &Maps,
    session: &mut MatchSession,
    process_assets: &ProcessAssets,
) -> anyhow::Result<()> {
    // DD8A0 calls6951F0 again after GO, independently of the setup's earlier
    // title/K probe. Only this successful local-file path canonicalizes the
    // accepted filename at695451..695479.
    if let Some(room) = session.campaign_room() {
        return super::campaign_room::verify_current(game_config, process_assets, room);
    }
    // A direct spawn's map is the launcher's file beside spawn.ini, loaded
    // by the same owner as a relay spawn's; no host options describe it.
    if session.host() || super::external(protocol) {
        return Ok(());
    }
    let file = session
        .network_setup()
        .and_then(|launch| launch.selected_map_file.as_deref())
        .ok_or_else(|| anyhow::anyhow!("map preparation requires a selected map"))?;
    // VERA prefetches through the same verified source/preview owners while
    // setup is editable. DD8A0's post-GO local-file probe must not reject bytes
    // already received and admitted before GO; keep the logical scenario name
    // and retained physical source used by freeze_network_start/the loader.
    if let Some(source) = session.network_local_map_source() {
        let metadata = session
            .network_map_metadata()
            .ok_or_else(|| anyhow::anyhow!("map preparation requires host metadata"))?;
        anyhow::ensure!(
            source.physical_identity()
                == Some((
                    usize::try_from(metadata.byte_length)?,
                    metadata.source_sha256.as_str()
                ))
                && session.network_local_map_effective_digest()
                    == Some(metadata.effective_digest.as_str()),
            "retained map source differs from accepted options"
        );
        if crate::map::rmg::is_seed_selection(file) {
            anyhow::ensure!(
                session.network_random_map_preview().is_some(),
                "generated map preview has not been verified"
            );
            super::maps::checked_staging(
                &multiplayer_shell_runtime.start_staging().to_w_text(),
                metadata.player_capacity,
            )?;
        }
        return Ok(());
    }
    // 0x006951F0 always fails for RandMap.Sed (0x0069520A), so a random map
    // completes GO only from the prefetched source above.
    anyhow::ensure!(
        !file.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED),
        "a random map is always transferred"
    );
    let metadata = session
        .network_map_metadata()
        .ok_or_else(|| anyhow::anyhow!("map preparation requires host metadata"))?;
    let config =
        game_config.ok_or_else(|| anyhow::anyhow!("map preparation requires the retail root"))?;
    let assets = process_assets
        .manager()
        .ok_or_else(|| anyhow::anyhow!("map preparation requires active retail sources"))?;
    let file = maps
        .catalog()
        .verify_network_map(file, metadata, &config.paths.ra2_dir, assets)
        .ok_or_else(|| {
            anyhow::anyhow!("map preparation completed without the advertised local map")
        })?
        .record
        .file_name
        .clone();
    session.accept_prepared_network_map_filename(file)
}

pub(super) fn install_received_preview_image(
    protocol: &mut Option<NetworkSetupProtocol>,
    mut image: crate::map::preview::DecodedPreview,
) -> anyhow::Result<()> {
    // CreatePreviewSurface writes the colours into the 16-bit surface.
    let format = crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION;
    for pixel in image.rgba.as_chunks_mut::<4>().0 {
        let [r, g, b] = format.storage_roundtrip_rgb8([pixel[0], pixel[1], pixel[2]]);
        *pixel = [r, g, b, pixel[3]];
    }
    let protocol = protocol.as_mut().expect("setup owns protocol");
    protocol.accept_preview_bounds(None);
    protocol.received_preview_count += 1;
    protocol.received_preview = Some((protocol.received_preview_count, image));
    Ok(())
}

fn apply_local_map_admission(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    admission: crate::app::match_runtime::session::NetworkMapAdmission,
) -> anyhow::Result<()> {
    let status = admission.status();
    let index = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no admitted setup"))?
        .local_player_index;
    session.set_network_map_status(index, status)?;
    let protocol = protocol.as_mut().expect("setup owns protocol");
    protocol.accept_eligible = admission.accept_eligible();
    protocol
        .requests
        .push(NetworkSetupRequest::MapStatus(status));
    // Original map possession result prints the localized map name;
    // K2 is eligible because the service can transfer the missing map.
    if let Some(key) = match status {
        0 => Some("GUI:JoinerNoMap"),
        2 => Some("GUI:JoinerMapTransfer"),
        _ => None,
    } {
        let map_name = super::map_display_name(maps.catalog(), session).unwrap_or_default();
        let text = crate::assets::csf_file::format_csf(
            &strings.label(key, key),
            &[crate::assets::csf_file::CsfArg::Str(map_name)],
        );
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
            LanChatLine {
                text: text.encode_utf16().collect(),
                color: u32::MAX,
            },
        );
    }
    Ok(())
}

/// Verified map prefetch uses the editable lobby's existing progress owner
/// before either LAN GO or WOL negotiation starts.
pub fn set_network_map_progress(
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &MatchSession,
    progress: Option<(u32, u32)>,
) {
    if let Some(protocol) = protocol.as_mut() {
        protocol.transfer_progress = progress;
        if progress.is_some() && !session.host() {
            protocol.accept_eligible = false;
        }
    }
}

pub fn accept_network_map_source(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    source: crate::map::source::LoadedMapSource,
    effective_digest: String,
) -> anyhow::Result<()> {
    session.accept_verified_network_map_source(source, effective_digest)?;
    let protocol_ref = protocol
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("no editable network setup"))?;
    protocol_ref.accept_verified_map_source();
    apply_local_map_admission(
        renderer,
        route,
        multiplayer_setup,
        protocol,
        wol,
        dialogs,
        shell_layout,
        maps,
        session,
        session_mode,
        strings,
        crate::app::match_runtime::session::NetworkMapAdmission::Present,
    )?;
    // VERA: a Quick Match guest accepts with the host's options
    // (`0x007A7F72`), but the online lobby verifies the map after them and
    // VERA's live service refuses an acceptance before then; the verified
    // map accepts again.
    if super::quick_match(protocol.as_ref()) && !session.host() {
        super::wol::quick_match_accept(wol.as_ref(), protocol, session);
    }
    Ok(())
}

fn finish_go(
    platform: &mut PlatformState,
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
) -> anyhow::Result<SetupServiceOutcome> {
    anyhow::ensure!(
        session.network_max_ahead_frames().is_some(),
        "GO completion requires final response-time timing, independently of the received budget"
    );
    let protocol_ref = protocol
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("no setup protocol"))?;
    anyhow::ensure!(protocol_ref.locked, "no accepted GO is pending");
    // Keep dequeue deferred until the transition removes this protocol.
    protocol_ref.lan_go = Some(LanGoWait::HandingOff);
    protocol_ref.transfer_progress = None;
    let seed = session
        .network_start_seed()
        .ok_or_else(|| anyhow::anyhow!("GO has no admitted seed"))?;
    // VERA: a guest's match starts without a click. Call back a player in
    // another window now, restored and in front: a hidden window's slide
    // waits for its frames.
    platform.bring_to_front();
    let external = super::external(protocol.as_ref());
    let dialog = super::dialog(wol, shell_layout, session, session_mode);
    Ok(SetupServiceOutcome::FinishGo {
        seed,
        dialog,
        external,
    })
}

/// Apply an authoritative revision through the same admission/protocol owners as
/// native unacceptance. Existing map-transfer eligibility remains decisive.
pub fn invalidate_network_agreement(
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut MatchSession,
) -> anyhow::Result<()> {
    session.invalidate_network_agreement()?;
    let local_map = session
        .network_setup()
        .and_then(|launch| session.network_map_status(launch.local_player_index));
    if let Some(protocol) = protocol.as_mut() {
        protocol.start_requested = false;
        protocol.accept_eligible = local_map == Some(1) && protocol.transfer_progress.is_none();
        protocol.ready.rearm_accept_call();
        protocol
            .requests
            .retain(|request| !matches!(request, NetworkSetupRequest::Ready(_)));
    }
    Ok(())
}

fn invalidate_local_acceptance(
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut MatchSession,
) -> anyhow::Result<()> {
    let index = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no admitted setup"))?
        .local_player_index;
    let ready = session.network_player_ready(index);
    if ready {
        session.set_network_player_ready(index, false)?;
    }
    let protocol = protocol.as_mut().expect("setup owns protocol");
    protocol.start_requested = false;
    // VERA: a guest in another window is called again for these settings.
    protocol.ready.rearm_accept_call();
    if ready {
        protocol.requests.push(NetworkSetupRequest::Ready(false));
    }
    Ok(())
}

/// MPGameOptions5E3D10's material-change report consumed by5E3AB0.
/// Human color and AI color/difficulty are deliberately outside this test.
/// VERA's room adds its own options: bridges, allying, the bans, No
/// Harvester Auto-Attack, Upgrade Crate Limit, Extra Upgrade Crates, Computer
/// Takeover and the seats' own starting credits.
fn settings_materially_changed(old: &SkirmishLaunchSession, new: &SkirmishLaunchSession) -> bool {
    let a = &old.options;
    let b = &new.options;
    a.game_speed != b.game_speed
        || a.starting_credits != b.starting_credits
        || a.unit_count != b.unit_count
        || a.short_game != b.short_game
        || a.super_weapons != b.super_weapons
        || a.build_off_ally != b.build_off_ally
        || a.mcv_redeploy != b.mcv_redeploy
        || a.crates != b.crates
        || a.bridges_destroyable != b.bridges_destroyable
        || a.ally_change_allowed != b.ally_change_allowed
        || a.bans != b.bans
        || a.no_harvester_auto_attack != b.no_harvester_auto_attack
        || a.upgrade_crate_limit != b.upgrade_crate_limit
        || a.extra_upgrade_crates != b.extra_upgrade_crates
        || a.computer_takeover != b.computer_takeover
        || a.host_rules != b.host_rules
        || a.seat_credits != b.seat_credits
        || old.humans.len() != new.humans.len()
        || old
            .humans
            .iter()
            .zip(&new.humans)
            .any(|(a, b)| choices_material(&a.slot, &b.slot) || a.role != b.role)
        || old.opponents.len() != new.opponents.len()
        || old.opponents.iter().zip(&new.opponents).any(|(a, b)| {
            a.raw_slot_index != b.raw_slot_index
                || (!a.country_random && a.country != b.country)
                || a.country_random != b.country_random
                || a.start_position != b.start_position
                || a.team != b.team
        })
}
fn choices_material(a: &SkirmishLocalSlot, b: &SkirmishLocalSlot) -> bool {
    (!a.country_random && a.country != b.country)
        || a.country_random != b.country_random
        || a.start_position != b.start_position
        || a.team != b.team
}

pub fn poll(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    route: ShellRoute,
    wol: &mut Option<WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) -> Option<Instant> {
    auto_accept(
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
    );
    call_for_accept(
        platform,
        wol.as_ref(),
        protocol,
        shell_layout,
        session,
        session_mode,
    );
    tell_ready_mode(
        renderer,
        route,
        wol,
        protocol,
        multiplayer_setup,
        dialogs,
        shell_layout,
        session,
        session_mode,
    );
    seat_queue(
        wol.as_ref(),
        protocol,
        multiplayer_shell_runtime,
        shell_layout,
        session,
        session_mode,
        rules,
    );
    point_out_briefing(
        config,
        renderer,
        route,
        wol,
        protocol.as_ref(),
        multiplayer_setup,
        dialogs,
        shell_layout,
        maps,
        session,
        session_mode,
        process_assets,
        strings,
    );
    let go = poll_go(protocol.as_ref());
    // A direct spawn's LAN service renews setup leases and waits for its
    // peers before GO; keep the frame loop servicing it.
    let direct = (super::external(protocol.as_ref())
        && !super::dialog(wol.as_ref(), shell_layout, session, session_mode).wol())
    .then(|| Instant::now() + std::time::Duration::from_millis(16));
    go.into_iter().chain(direct).min()
}

/// VERA's game room (`SetupDialog::modern`) presses Accept for a guest
/// whenever the player could, while the room's Auto-ready is on (the old
/// ways, and every room whose options cannot carry it): after joining,
/// after every host change, and for the final settings Start publishes.
/// With Auto-ready off the player accepts (`ready_policy`). Quick Match and
/// external launches have no setup dialog.
fn auto_accept(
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
) {
    let dialog = super::dialog(wol, shell_layout, session, session_mode);
    if !dialog.modern
        || dialog.host
        || super::quick_match(protocol.as_ref())
        || super::external(protocol.as_ref())
        || protocol.as_ref().is_none_or(|protocol| protocol.locked)
        || !super::room_policy(wol, protocol.as_ref(), dialog)
            .ready_mode
            .automatic()
        || !super::view::accept_enabled(wol, protocol.as_ref(), session)
    {
        return;
    }
    if let Err(error) = super::actions::accept(
        renderer,
        wol,
        wol_lobby_globals,
        protocol,
        multiplayer_setup,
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
    ) {
        log::warn!("automatic Accept refused: {error:#}");
    }
}

/// VERA: a guest in another window hears nothing when the room begins to
/// wait for its Accept (Auto-ready off), so it flashes the taskbar button,
/// bounces the Dock icon or marks the window urgent until the player is
/// back ([`PlatformState::request_attention`]).
fn call_for_accept(
    platform: &mut PlatformState,
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
) {
    let dialog = super::dialog(wol, shell_layout, session, session_mode);
    let window_active = platform.focus.window_active();
    if super::ready_policy::accept_awaited(wol, protocol, session, dialog, window_active) {
        platform.request_attention(true);
    }
}

/// VERA's room tells a guest once, and again each time the host switches
/// it, that the room waits for the guest's own Accept
/// (`VERA:RoomManualReady`): its guests do not accept by themselves.
fn tell_ready_mode(
    renderer: &RendererState,
    route: ShellRoute,
    wol: &mut Option<WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
) {
    let dialog = super::dialog(wol.as_ref(), shell_layout, session, session_mode);
    if !dialog.modern || dialog.host {
        return;
    }
    let mode = super::room_policy(wol.as_ref(), protocol.as_ref(), dialog).ready_mode;
    let Some(protocol) = protocol.as_mut() else {
        return;
    };
    if protocol.quick_match
        || protocol.external
        || protocol.ready.tell(mode).is_none()
        || mode != crate::app::match_protocol::room_policy::ReadyMode::Manual
    {
        return;
    }
    let text = crate::i18n::tr("VERA:RoomManualReady");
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
        LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
}

/// VERA's join queue in the host's game: each free seat goes to the queue's
/// first spectator, as the host's Seat in its Player list does
/// ([`move_player`]): on the team with the fewest players while Teams is
/// set. A seat frees when a
/// player leaves or starts watching, or the host adds a seat or takes an AI
/// out.
fn seat_queue(
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) {
    if super::start_phase(protocol.as_ref()).in_progress()
        || protocol.as_ref().is_none_or(|protocol| protocol.locked)
    {
        return;
    }
    let mut change = PeerChoicesChange::default();
    let mut seated = Vec::new();
    while let Some(index) = session.network_queue_next() {
        // Each spectator once: one this could not seat stays in the queue.
        if seated.contains(&index) {
            break;
        }
        seated.push(index);
        match move_player(
            wol,
            multiplayer_shell_runtime,
            shell_layout,
            session,
            session_mode,
            rules,
            index,
            LaunchTeam::None,
            false,
        ) {
            Ok(moved) => {
                change.roster |= moved.roster;
                change.options |= moved.options;
            }
            Err(error) => {
                log::warn!("the join queue could not seat a spectator: {error:#}");
                break;
            }
        }
    }
    if change != PeerChoicesChange::default() {
        publish_choices(wol, protocol, shell_layout, session, session_mode, change);
    }
}

/// VERA's line pointing a player in its game room at the map's briefing
/// (`map::basic::briefing_text`), which a press on the map preview shows
/// (`frontend::preview_zoom`).
const BRIEFING_HINT: &str = "VERA:MapHasBriefing";

/// VERA's game room tells the player in their own chat, once per map, that
/// the room's map has a briefing: when they enter the room on such a map and
/// when the room changes to one. Nothing is sent to the others.
fn point_out_briefing(
    config: &crate::app::config::Config,
    renderer: &RendererState,
    route: ShellRoute,
    wol: &mut Option<WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &MatchSession,
    session_mode: SessionMode,
    process_assets: &ProcessAssets,
    strings: &Strings,
) {
    if route != ShellRoute::NetworkSetup
        || !super::dialog(wol.as_ref(), shell_layout, session, session_mode).modern
        || super::quick_match(protocol)
        || super::external(protocol)
        || protocol.is_none()
    {
        return;
    }
    let Some(index) = super::view::local_map_index(protocol, maps, session) else {
        return;
    };
    let Some(record) = maps.catalog().records().get(index) else {
        return;
    };
    if !multiplayer_setup
        .as_mut()
        .is_some_and(|ui| ui.first_briefing_check(&record.file_name))
        || crate::app::map_library::briefing(config, maps, process_assets, strings, index).is_none()
    {
        return;
    }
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
        LanChatLine {
            text: crate::i18n::tr(BRIEFING_HINT).encode_utf16().collect(),
            color: u32::MAX,
        },
    );
}

/// The service could not take the local acceptance. It stays withdrawn
/// until the room changes (a new revision or a verified map makes Accept
/// eligible again), so the automatic Accept never repeats a refused request.
pub fn refuse_local_acceptance(
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut MatchSession,
) -> anyhow::Result<()> {
    let index = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no admitted setup"))?
        .local_player_index;
    session.set_network_player_ready(index, false)?;
    if let Some(protocol) = protocol.as_mut() {
        protocol.accept_eligible = false;
    }
    Ok(())
}

fn poll_go(protocol: Option<&NetworkSetupProtocol>) -> Option<Instant> {
    let phase = protocol?.lan_go.as_ref()?;
    let now = super::super::match_runtime::frame_pacer::frame_bucket(
        super::super::match_runtime::frame_pacer::wall_clock_ms(),
    );
    let buckets = match phase {
        LanGoWait::HostReplies { timer, .. } => timer.remaining(now),
        LanGoWait::HostSending { .. }
        | LanGoWait::HostDrain { .. }
        | LanGoWait::GuestPreparing
        | LanGoWait::GuestSending
        | LanGoWait::GuestDrain => 1,
        LanGoWait::Complete | LanGoWait::HandingOff | LanGoWait::Failed => return None,
    };
    // Scheduling is a derived view; only transport observations advance GO.
    Some(Instant::now() + std::time::Duration::from_millis(u64::from(buckets) * 16))
}

/// Verified RandMap.img keeps the existing preview surface owner. Its local
/// path is retained separately from the shared logical scenario name.
pub fn accept_network_random_map_preview(
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut MatchSession,
    seed_digest: &str,
    source: crate::map::source::LoadedMapSource,
    image: crate::map::preview::DecodedPreview,
) -> anyhow::Result<()> {
    session.accept_network_random_map_preview(seed_digest, source)?;
    install_received_preview_image(protocol, image)
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;

    #[test]
    fn changing_the_pathfinder_retires_guest_acceptance_in_either_direction() {
        let rooms = crate::test_fixture::json("tests/fixtures/lobby/options.json");
        let before: SkirmishLaunchSession =
            serde_json::from_value(rooms["rooms"]["generated_map_for_thirty"]["launch"].clone())
                .unwrap();
        let mut after = before.clone();
        after.options.host_rules.retail_pathfinding = true;
        assert!(!settings_materially_changed(&before, &before));
        assert!(settings_materially_changed(&before, &after));
        assert!(settings_materially_changed(&after, &before));
    }
}
