//! The room's Lobby visit (docs/en/lobby-protocol.md "Visiting the lobby"): a
//! player in a game room also joins the public lobby to look round it, and
//! Back to Room returns them. The visited lobby's joins, leaves and lines
//! settle here.

use crate::app::frontend::online_owners::MultiplayerSetupOwner;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_lan::ChatTargets;
use crate::app::shell_wol::service::WolServiceRequest;
use crate::app::shell_wol::{WolEffects, WolPage, WolRuntime, WolShellOwners, WolVisit};
use crate::app::strings::Strings;
use crate::ui::shell::controller::DialogController;
use crate::ui::wol_lobby::*;

use super::{
    LobbyVisit, Step, WolJoined, WolLobbyGlobals, admit_row, current_channel, in_setup_channel,
    leave_finished, lobby, lobby_mut, message_line, quick_match_runner, refill_players, request,
    request_games, request_listed, sort_lobby, switching_room,
};

/// VERA: the room's Lobby (docs/en/lobby-protocol.md "Visiting the lobby"):
/// this player also joins the public lobby to look round it. Their room
/// goes on hidden, its events still reaching it, until Back to Room.
pub fn visit_lobby(
    route: crate::app::shell_route::ShellRoute,
    protocol: Option<&crate::app::shell_network_setup::NetworkSetupProtocol>,
    mut wol: Option<&mut WolVisit>,
) {
    if quick_match_runner(wol.as_deref()) || !in_setup_channel(route, protocol, wol.as_deref()) {
        return;
    }
    let Some(runner) = lobby_mut(wol.as_deref_mut()) else {
        return;
    };
    if !matches!(runner.step, Step::Ready) || runner.visit.is_some() {
        return;
    }
    runner.step = Step::Visiting { request: None };
    request(wol, WolServiceRequest::VisitLobby);
}

/// Whether this player looks round the public lobby while their game room
/// goes on hidden ([`visit_lobby`]).
pub fn visiting(wol: Option<&WolVisit>) -> bool {
    lobby(wol).is_some_and(|lobby| lobby.visit.is_some())
}

/// VERA online: where the lobby can deliver a page to `name`: the name as
/// the public lobby this player visits lists it (case-insensitive, `true`),
/// else as the current channel does. A roommate in both visits too and sees
/// the lobby page. `None` when neither lists it, and in a match.
pub fn page_target<'a>(
    visit: &'a super::WolVisit,
    name: &str,
) -> Option<(&'a str, bool)> {
    let lobby = visit.lobby().filter(|_| !visit.in_game)?;
    let find = |members: &'a [WolMember]| {
        members
            .iter()
            .find(|member| member.name.eq_ignore_ascii_case(name))
            .map(|member| member.name.as_str())
    };
    let visited = lobby.visit.as_ref().and_then(|other| find(&other.members));
    visited.map(|name| (name, true)).or_else(|| {
        lobby.current.as_ref()?;
        find(&lobby.members).map(|name| (name, false))
    })
}

/// The lobby let this player into the public lobby as a visitor: its page
/// shows over the hidden room, with Back to Room. A repeat answer lists the
/// lobby again; one this game no longer waits for ends the visit.
pub(super) fn visit_joined(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    joined: WolJoined,
) {
    let Some(runner) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    let first = runner.visit.is_none();
    if first && !matches!(runner.step, Step::Visiting { .. }) {
        request(owners.wol.as_mut(), WolServiceRequest::EndVisit);
        return;
    }
    if first {
        runner.step = Step::Ready;
        runner.pending = None;
    }
    let listed = joined.members.clone();
    sort_lobby(
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        |lobby, sort, rank| {
            let mut members = Vec::new();
            for member in joined.members {
                insert_member(&mut members, member, sort, rank);
            }
            lobby.visit = Some(LobbyVisit {
                channel: joined.channel,
                members,
            });
            lobby.ui.set_visiting(true);
        },
    );
    request_listed(owners.wol.as_mut(), owners.wol_lobby_globals, &listed);
    show_visit(owners, rt);
    if first {
        let room = current_channel(owners.wol.as_ref())
            .map(|room| room.name)
            .unwrap_or_default();
        message_line(
            &mut owners.chat_targets(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.renderer,
            crate::i18n::tr_fill("VERA:VisitingLobby", &[("room", &room)]),
        );
    }
}

/// The lobby page over the visitor's hidden room.
fn show_visit(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>) {
    crate::app::shell_network_setup::hide_room(
        owners.chrome,
        owners.skirmish_shell_state,
        owners.multiplayer_setup,
        owners.wol.as_ref(),
        rt.dialogs,
        rt.shell_layout,
        rt.session,
        rt.session_mode,
    );
    if let Some(visit) = owners.wol.as_mut() {
        visit.page = WolPage::Lobby;
    }
    rt.dialogs.reset_to(super::WOL_LOBBY_DIALOG);
    let join = selected_admits(owners, rt);
    if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
        lobby.shown = true;
        lobby.covered = false;
        lobby.ui.set_commands(true, join, false);
    }
    refill_players(
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        owners.multiplayer_shell_runtime,
    );
    request_games(owners.wol.as_mut());
}

/// Whether the selected game row admits Join, as a player or a spectator.
pub(super) fn selected_admits(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>) -> bool {
    lobby(owners.wol.as_ref())
        .and_then(|lobby| lobby.ui.selected_row(GAMES))
        .is_some_and(|row| {
            admit_row(owners, rt, row, false, false) || admit_row(owners, rt, row, true, false)
        })
}

/// Back to Room: the visitor leaves the public lobby, and their room, which
/// went on meanwhile, shows as it is now.
pub(super) fn back_to_room(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>) {
    if visit_ends(
        rt.shell_art,
        owners.chrome,
        owners.skirmish_shell_state,
        owners.multiplayer_shell_runtime,
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        owners.network_setup_protocol.as_ref(),
        owners.multiplayer_setup,
        rt.dialogs,
        rt.shell_layout,
        rt.maps,
        &rt.platform.window,
        rt.session,
        rt.session_mode,
        rt.shell_rules,
        rt.sim_runtime.rules(),
        rt.process_assets,
        rt.strings,
        rt.renderer,
    ) {
        request(owners.wol.as_mut(), WolServiceRequest::EndVisit);
    }
}

/// Ends a visit here, for Back to Room or the room's start (the lobby ends
/// it for a start itself): the room shows again. False without a visit.
pub fn visit_ends(
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    skirmish_shell_state: &mut crate::ui::skirmish_shell::SkirmishShellState,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    mut wol: Option<&mut WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    network_setup_protocol: Option<&crate::app::shell_network_setup::NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    session: &MatchSession,
    session_mode: SessionMode,
    shell_rules: &crate::app::shell_rules::ShellRules,
    sim_rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
) -> bool {
    let Some(runner) = lobby_mut(wol.as_deref_mut()) else {
        return false;
    };
    if runner.visit.take().is_none() {
        return false;
    }
    runner.ui.set_visiting(false);
    if matches!(runner.step, Step::SwitchingRoom { .. }) {
        // The original room started before the destination admitted us.
        runner.step = Step::Ready;
        runner.pending = None;
        runner.wait = None;
        runner.message = None;
    }
    runner.shown = false;
    runner.covered = false;
    refill_players(
        wol.as_deref_mut(),
        wol_lobby_globals,
        multiplayer_shell_runtime,
    );
    crate::app::shell_network_setup::show_room(
        window,
        renderer,
        shell_art,
        chrome,
        skirmish_shell_state,
        multiplayer_shell_runtime,
        wol.as_deref(),
        wol_lobby_globals,
        network_setup_protocol,
        multiplayer_setup,
        dialogs,
        shell_layout,
        maps,
        session,
        session_mode,
        shell_rules,
        sim_rules,
        process_assets,
        strings,
    );
    true
}

/// A refused or lost visit: the player stays in their room.
pub(super) fn visit_failed(
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    renderer: &RendererState,
) {
    let Some(runner) = lobby_mut(targets.wol.as_mut()) else {
        return;
    };
    runner.step = Step::Ready;
    message_line(
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        renderer,
        crate::i18n::tr("VERA:VisitFailed"),
    );
}

/// Ends the visit with its room, as leaving it or the runner's close does:
/// the hidden room is dropped through its owner. The lobby visited, if
/// there was a visit.
pub(super) fn take_visit(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
) -> Option<LobbyVisit> {
    let runner = lobby_mut(owners.wol.as_mut())?;
    let visit = runner.visit.take()?;
    runner.ui.set_visiting(false);
    if owners.network_setup_protocol.is_some() {
        crate::app::shell_network_setup::abandon_for_wol_runner(
            rt.shell_art,
            owners.wol.as_ref(),
            owners.multiplayer_shell_runtime,
            owners.multiplayer_setup,
            owners.network_setup_protocol,
            owners.skirmish_shell_state,
            rt.shell_layout,
            rt.maps,
            rt.lan_service,
            rt.session,
            rt.session_mode,
        );
    }
    Some(visit)
}

/// The visitor's room ended or the service committed their switch to
/// another one. Keep the pending destination until its joined event.
pub(super) fn visit_room_left(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    if lobby(owners.wol.as_ref())
        .is_some_and(|lobby| matches!(lobby.step, Step::Leaving { .. }))
    {
        take_visit(owners, rt);
        leave_finished(owners, rt, effects, true);
        return;
    }
    let room = current_channel(owners.wol.as_ref())
        .map(|room| room.name)
        .unwrap_or_default();
    // A committed switch and an independent room closure both emit
    // channel_left. Until the destination answers, only the departure is known.
    let key = if switching_room(owners.wol.as_ref()) {
        "VERA:NoLongerInRoom"
    } else {
        "VERA:VisitedRoomClosed"
    };
    visit_settles(
        owners,
        rt,
        crate::i18n::tr_fill(key, &[("room", &room)]),
    );
}

/// The visitor's room is gone for them, kicked or closed: the lobby made
/// the public lobby they visit their channel, and its page stays, saying
/// why with `line`.
pub(super) fn visit_settles(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    line: String,
) {
    let Some(visit) = take_visit(owners, rt) else {
        return;
    };
    owners.wol_lobby_globals.lobby_number = visit.channel.joined_lobby_number();
    let join = selected_admits(owners, rt);
    if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
        lobby.current = Some(visit.channel);
        lobby.members = visit.members;
        lobby.ui.set_commands(true, join, false);
    }
    refill_players(
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        owners.multiplayer_shell_runtime,
    );
    message_line(
        &mut owners.chat_targets(),
        rt.dialogs,
        rt.shell_layout,
        rt.session,
        rt.session_mode,
        rt.renderer,
        line,
    );
}

/// Another user joined the lobby this player visits: its list takes them,
/// with their ladder record and high score, as the modern lobby's users.
pub(super) fn visit_user_joined(
    mut wol: Option<&mut WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    member: WolMember,
) {
    if !visiting(wol.as_deref()) {
        return;
    }
    let key = member.name.to_ascii_lowercase();
    request(
        wol.as_deref_mut(),
        WolServiceRequest::LadderRecords(vec![key.clone()]),
    );
    request(wol.as_deref_mut(), WolServiceRequest::HighScores(vec![key]));
    if let Some(visit) = wol.as_deref_mut() {
        visit.queue_locale(&member.name);
        visit.flush_locale_queue();
    }
    sort_lobby(wol.as_deref_mut(), wol_lobby_globals, |lobby, sort, rank| {
        if let Some(visit) = lobby.visit.as_mut() {
            insert_member(&mut visit.members, member, sort, rank);
        }
    });
    refill_players(wol, wol_lobby_globals, multiplayer_shell_runtime);
}

/// Another user left the lobby this player visits.
pub(super) fn visit_user_left(
    mut wol: Option<&mut WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    name: String,
) {
    if let Some(visit) = lobby_mut(wol.as_deref_mut()).and_then(|lobby| lobby.visit.as_mut()) {
        visit.members.retain(|member| member.name != name);
    }
    refill_players(wol, wol_lobby_globals, multiplayer_shell_runtime);
}
