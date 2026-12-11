//! The room's Lobby visit (docs/en/lobby-protocol.md "Visiting the lobby"): a
//! player in a game room also joins the public lobby to look round it, and
//! Back to Room returns them. The visited lobby's joins, leaves and lines
//! settle here.

use crate::app::AppState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::shell_wol::WolPage;
use crate::app::shell_wol::service::WolServiceRequest;
use crate::ui::wol_lobby::*;

use super::{
    LobbyVisit, Step, WolJoined, admit_row, current_channel, in_setup_channel, leave_finished,
    lobby, lobby_mut, message_line, quick_match_runner, refill_players, request, request_games,
    request_listed, sort_lobby, switching_room,
};
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_wol::WolVisit;
use crate::app::strings::Strings;
use crate::ui::shell::controller::DialogController;

/// VERA: the room's Lobby (docs/en/lobby-protocol.md "Visiting the lobby"):
/// this player also joins the public lobby to look round it. Their room
/// goes on hidden, its events still reaching it, until Back to Room.
pub(crate) fn visit_lobby(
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
pub(crate) fn visiting(wol: Option<&WolVisit>) -> bool {
    lobby(wol).is_some_and(|lobby| lobby.visit.is_some())
}

/// VERA online: where the lobby can deliver a page to `name`: the name as
/// the public lobby this player visits lists it (case-insensitive, `true`),
/// else as the current channel does. A roommate in both visits too and sees
/// the lobby page. `None` when neither lists it, and in a match.
pub(crate) fn page_target<'a>(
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
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    joined: WolJoined,
) {
    let Some(runner) = lobby_mut(frontend.wol.as_mut()) else {
        return;
    };
    let first = runner.visit.is_none();
    if first && !matches!(runner.step, Step::Visiting { .. }) {
        request(frontend.wol.as_mut(), WolServiceRequest::EndVisit);
        return;
    }
    if first {
        runner.step = Step::Ready;
        runner.pending = None;
    }
    let listed = joined.members.clone();
    sort_lobby(
        frontend.wol.as_mut(),
        &frontend.wol_lobby_globals,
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
    request_listed(frontend, &listed);
    show_visit(
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        shell_rules,
        process_assets,
        strings,
        renderer,
    );
    if first {
        let room = current_channel(frontend.wol.as_ref())
            .map(|room| room.name)
            .unwrap_or_default();
        // Read on the lobby page the visit just showed.
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen()),
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        message_line(
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules,
            process_assets,
            strings,
            renderer,
            crate::i18n::tr_fill("VERA:VisitingLobby", &[("room", &room)]),
        );
    }
}

/// The lobby page over the visitor's hidden room.
fn show_visit(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
) {
    crate::app::shell_network_setup::hide_room(
        &mut frontend.chrome,
        &mut frontend.skirmish_shell_state,
        &mut frontend.multiplayer_setup,
        frontend.wol.as_ref(),
        dialogs,
        shell_layout,
        &match_state.session,
        match_state.session_mode(),
    );
    if let Some(visit) = frontend.wol.as_mut() {
        visit.page = WolPage::Lobby;
    }
    dialogs.reset_to(super::WOL_LOBBY_DIALOG);
    // Read on the lobby page just shown.
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen()),
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    let join = selected_admits(
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules,
        process_assets,
        strings,
        renderer,
    );
    if let Some(lobby) = lobby_mut(frontend.wol.as_mut()) {
        lobby.shown = true;
        lobby.covered = false;
        lobby.ui.set_commands(true, join, false);
    }
    refill_players(
        frontend.wol.as_mut(),
        &frontend.wol_lobby_globals,
        &frontend.multiplayer_shell_runtime,
    );
    request_games(frontend.wol.as_mut());
}

/// Whether the selected game row admits Join, as a player or a spectator.
pub(super) fn selected_admits(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
) -> bool {
    lobby(frontend.wol.as_ref())
        .and_then(|lobby| lobby.ui.selected_row(GAMES))
        .is_some_and(|row| {
            admit_row(
                frontend,
                dialogs,
                shell_layout,
                maps,
                match_state,
                rules,
                process_assets,
                strings,
                renderer,
                row,
                false,
                false,
            ) || admit_row(
                frontend,
                dialogs,
                shell_layout,
                maps,
                match_state,
                rules,
                process_assets,
                strings,
                renderer,
                row,
                true,
                false,
            )
        })
}

/// Back to Room: the visitor leaves the public lobby, and their room, which
/// went on meanwhile, shows as it is now.
pub(super) fn back_to_room(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
) {
    if visit_ends(
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        maps,
        window,
        match_state,
        shell_rules,
        process_assets,
        strings,
        renderer,
    ) {
        request(frontend.wol.as_mut(), WolServiceRequest::EndVisit);
    }
}

/// Ends a visit here, for Back to Room or the room's start (the lobby ends
/// it for a start itself): the room shows again. False without a visit.
pub(crate) fn visit_ends(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
) -> bool {
    let Some(runner) = lobby_mut(frontend.wol.as_mut()) else {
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
        frontend.wol.as_mut(),
        &frontend.wol_lobby_globals,
        &frontend.multiplayer_shell_runtime,
    );
    crate::app::shell_network_setup::show_room(
        window,
        renderer,
        shell_art,
        &mut frontend.chrome,
        &mut frontend.skirmish_shell_state,
        &frontend.multiplayer_shell_runtime,
        frontend.wol.as_ref(),
        &frontend.wol_lobby_globals,
        frontend.network_setup_protocol.as_ref(),
        &mut frontend.multiplayer_setup,
        dialogs,
        shell_layout,
        maps,
        &match_state.session,
        match_state.session_mode(),
        shell_rules,
        match_state.sim_runtime.rules(),
        process_assets,
        strings,
    );
    true
}

/// A refused or lost visit: the player stays in their room.
pub(super) fn visit_failed(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
) {
    let Some(runner) = lobby_mut(frontend.wol.as_mut()) else {
        return;
    };
    runner.step = Step::Ready;
    message_line(
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules,
        process_assets,
        strings,
        renderer,
        crate::i18n::tr("VERA:VisitFailed"),
    );
}

/// Ends the visit with its room, as leaving it or the runner's close does:
/// the hidden room is dropped through its owner. The lobby visited, if
/// there was a visit.
pub(super) fn take_visit(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
) -> Option<LobbyVisit> {
    let runner = lobby_mut(frontend.wol.as_mut())?;
    let visit = runner.visit.take()?;
    runner.ui.set_visiting(false);
    if frontend.network_setup_protocol.is_some() {
        let session_mode = match_state.session_mode();
        crate::app::shell_network_setup::abandon_for_wol_runner(
            shell_art,
            frontend.wol.as_ref(),
            &mut frontend.multiplayer_shell_runtime,
            &mut frontend.multiplayer_setup,
            &mut frontend.network_setup_protocol,
            &mut frontend.skirmish_shell_state,
            shell_layout,
            maps,
            &mut match_state.lan_service,
            &mut match_state.session,
            session_mode,
        );
    }
    Some(visit)
}

/// The visitor's room ended or the service committed their switch to
/// another one. Keep the pending destination until its joined event.
pub(super) fn visit_room_left(state: &mut AppState) {
    if lobby(state.frontend.wol.as_ref())
        .is_some_and(|lobby| matches!(lobby.step, Step::Leaving { .. }))
    {
        take_visit(
            &mut state.shell_art,
            &mut state.frontend,
            &state.shell_layout,
            &state.maps,
            &mut state.match_state,
        );
        leave_finished(state, true);
        return;
    }
    let room = current_channel(state.frontend.wol.as_ref())
        .map(|room| room.name)
        .unwrap_or_default();
    // A committed switch and an independent room closure both emit
    // channel_left. Until the destination answers, only the departure is known.
    let key = if switching_room(state.frontend.wol.as_ref()) {
        "VERA:NoLongerInRoom"
    } else {
        "VERA:VisitedRoomClosed"
    };
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    visit_settles(
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &state.renderer,
        crate::i18n::tr_fill(key, &[("room", &room)]),
    );
}

/// The visitor's room is gone for them, kicked or closed: the lobby made
/// the public lobby they visit their channel, and its page stays, saying
/// why with `line`.
pub(super) fn visit_settles(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    line: String,
) {
    let Some(visit) = take_visit(shell_art, frontend, shell_layout, maps, match_state) else {
        return;
    };
    frontend.wol_lobby_globals.lobby_number = visit.channel.joined_lobby_number();
    let join = selected_admits(
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets,
        strings,
        renderer,
    );
    if let Some(lobby) = lobby_mut(frontend.wol.as_mut()) {
        lobby.current = Some(visit.channel);
        lobby.members = visit.members;
        lobby.ui.set_commands(true, join, false);
    }
    refill_players(
        frontend.wol.as_mut(),
        &frontend.wol_lobby_globals,
        &frontend.multiplayer_shell_runtime,
    );
    message_line(
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets,
        strings,
        renderer,
        line,
    );
}

/// Another user joined the lobby this player visits: its list takes them,
/// with their ladder record and high score, as the modern lobby's users.
pub(super) fn visit_user_joined(frontend: &mut FrontendState, member: WolMember) {
    if !visiting(frontend.wol.as_ref()) {
        return;
    }
    let key = member.name.to_ascii_lowercase();
    request(
        frontend.wol.as_mut(),
        WolServiceRequest::LadderRecords(vec![key.clone()]),
    );
    request(
        frontend.wol.as_mut(),
        WolServiceRequest::HighScores(vec![key]),
    );
    sort_lobby(
        frontend.wol.as_mut(),
        &frontend.wol_lobby_globals,
        |lobby, sort, rank| {
            if let Some(visit) = lobby.visit.as_mut() {
                insert_member(&mut visit.members, member, sort, rank);
            }
        },
    );
    refill_players(
        frontend.wol.as_mut(),
        &frontend.wol_lobby_globals,
        &frontend.multiplayer_shell_runtime,
    );
}

/// Another user left the lobby this player visits.
pub(super) fn visit_user_left(frontend: &mut FrontendState, name: String) {
    if let Some(visit) = lobby_mut(frontend.wol.as_mut()).and_then(|lobby| lobby.visit.as_mut()) {
        visit.members.retain(|member| member.name != name);
    }
    refill_players(
        frontend.wol.as_mut(),
        &frontend.wol_lobby_globals,
        &frontend.multiplayer_shell_runtime,
    );
}
