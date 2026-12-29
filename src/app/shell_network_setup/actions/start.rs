//! Host command 588's ordered validation and commit: BC (005DCF00..5DD5DB)
//! ends in GO, C2 (0x7905D0..0x790BEB) in a StartGame request. GO and the
//! server's OnGameStart complete later, never the Start click.

use super::*;
use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
use crate::app::frontend::online_owners::MultiplayerSetupOwner;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::lan_service::LanService;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolVisit;
use crate::app::strings::Strings;
use crate::assets::csf_file::CsfArg;
use crate::skirmish_modes::ModeStartEffect;
use crate::ui::skirmish_shell::SkirmishShellState;

use super::super::chat_notice as message;

pub(super) fn request_start(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    route: ShellRoute,
    skirmish_shell_state: &mut SkirmishShellState,
    skirmish_aux: &SkirmishAuxOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    maps: &Maps,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    sim_runtime_rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
) -> anyhow::Result<()> {
    let dialog = super::super::dialog(wol.as_ref(), shell_layout, session, session_mode);
    let is_wol = dialog.wol();
    anyhow::ensure!(session.host(), "only the host starts a network game");
    anyhow::ensure!(
        protocol.as_ref().is_some_and(|protocol| !protocol.locked),
        "setup is locked"
    );
    // C2 ignores Start while its StartGame request is pending (00B77DEC).
    if super::super::start_phase(protocol.as_ref()).in_progress() {
        return Ok(());
    }
    if let Some(service)=lan_service.as_mut().filter(|_|!is_wol) {
        service.drop_stale_automation_review(session);
    }
    if !is_wol && lan_service.as_ref().is_some_and(|service|service.automation_prepared()) {
        anyhow::ensure!(crate::app::shell_wol::host_start_rules_ready(wol.as_ref(),session,process_assets),
            "Room rules are no longer ready");
        // An AI vote survives a normal Ready withdrawal. Ask again through
        // the ordinary lobby path before locking the room for GO.
        if !all_ready(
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
        ) {
            return Ok(());
        }
        let service=lan_service.as_ref().expect("checked");
        if let Err(error)=service.confirm_automation_review(session) {
            log::warn!(target:"copilot","Start held: {error:#}");
            // A send still on its way holds the Start too, with every vote in.
            let notice=if service.queued_setup_count()!=0 {
                format!("{}: {error}",crate::i18n::tr("VERA:LanAiRefused"))
            } else {
                format!("{}\n{}",crate::i18n::tr("VERA:LanAiStartHeld"),service.automation_review_text(session))
            };
            super::super::room_notice(renderer,route,multiplayer_setup,wol,dialogs,shell_layout,session,session_mode,&notice);
            return Ok(());
        }
        anyhow::ensure!(protocol.as_ref().is_some_and(|p| !p.requests.iter().any(|request|
            matches!(request,NetworkSetupRequest::PublishOptions | NetworkSetupRequest::PublishRoster))),
            "Final LAN settings publication still queued");
        let launch=session.network_setup().ok_or_else(||anyhow::anyhow!("No reviewed launch"))?;
        let seed=session.network_start_seed().ok_or_else(||anyhow::anyhow!("No reviewed seed"))?;
        let max_ahead=session.network_max_ahead_frames().ok_or_else(||anyhow::anyhow!("No reviewed timing"))?;
        queue_lan_go(protocol.as_mut().expect("setup"), launch, seed, max_ahead, true);
        shell_art.clear_map_preview();
        return Ok(());
    }
    if !crate::app::shell_wol::host_start_rules_ready(wol.as_ref(), session, process_assets) {
        return Ok(());
    }
    // Applying a pack can precede the next service poll. Project its Countries
    // before consulting mode rules or consuming any Random assignments.
    if session.room_inis().is_some() {
        process_assets.refresh_room_countries(
            true,
            shell_rules,
            skirmish_shell_state,
            multiplayer_shell_runtime,
        );
    }
    if session.campaign_room().is_some() {
        return request_campaign_start(
            game_config,
            renderer,
            shell_art,
            route,
            multiplayer_setup,
            protocol,
            wol,
            dialogs,
            shell_layout,
            lan_service,
            session,
            session_mode,
            process_assets,
            strings,
            true,
        );
    }
    super::super::remember_setup(
        wol.as_ref(),
        multiplayer_shell_runtime,
        shell_layout,
        maps,
        session,
        session_mode,
    );
    let launch = session
        .network_lobby_setup()
        .ok_or_else(|| anyhow::anyhow!("no setup"))?
        .into_owned();
    let humans = launch
        .humans
        .iter()
        .filter(|human| !human.is_observer())
        .count() as i32;
    let watch_ai = session.network_several_observers();
    if !has_minimum_players(&launch, watch_ai) {
        message(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            "TXT_ONLY_ONE",
            &[],
        );
        return Ok(());
    }
    // C2 0x790698: WOL forbids AI players in a game with observers. VERA's
    // own room lets them play while people watch.
    if is_wol
        && !session.network_several_observers()
        && humans < launch.humans.len() as i32
        && launch.ai_player_count != 0
    {
        message(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            "TXT_NO_AI_OBSERVATION",
            &[],
        );
        return Ok(());
    }
    let mut missing_map = false;
    for index in 0..launch.humans.len() {
        if index != launch.local_player_index
            && session.network_map_status(index).unwrap_or(0) == 0
        {
            let map_name = super::super::map_display_name(maps.catalog(), session)
                .unwrap_or_default()
                .to_owned();
            message(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                "GUI:HostNoMap",
                &[
                    CsfArg::Str(&launch.humans[index].name),
                    CsfArg::Str(&map_name),
                ],
            );
            missing_map = true;
        }
    }
    if missing_map {
        return Ok(());
    }
    let mode = crate::skirmish_modes::mode_by_id(maps.modes(), launch.mode.id)
        .ok_or_else(|| anyhow::anyhow!("unknown mode"))?
        .clone();
    let capacity = session.network_setup_capacity().unwrap_or(0);
    let shares = session.network_shares_bases();
    let needed = super::super::teams::starts_needed(&launch, shares, dialog.flavor);
    if is_wol {
        // C2 0x79071E..0x7908D5: allies, readiness, then capacity. VERA's
        // explicit AI rows share the map with human players, even though
        // only humans belong to the network/relay roster.
        if all_allied(session) {
            message(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                "TXT_CANNOT_ALLY",
                &[],
            );
            return Ok(());
        }
        if !all_ready(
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
        ) {
            return Ok(());
        }
        if capacity < needed {
            message(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                "TXT_SCENARIO_TOO_SMALL",
                &[CsfArg::Int(i64::from(capacity))],
            );
            return Ok(());
        }
        // VERA online/LAN clients use the shared thirty-player admission
        // owner; the original C2 six-user service limit does not apply.
        if launch.humans.len() > crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT {
            message(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                "TXT_TOO_MANY_PLAYERS",
                &[],
            );
            return Ok(());
        }
        if !mode_start(
            renderer,
            route,
            multiplayer_shell_runtime,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            &mode,
        )? {
            return Ok(());
        }
        // 0x79096A..0x790B18: a clan room starts only with two squads of
        // equal size; the observer row's node is not counted.
        if session.network_room().clan {
            let observer = session
                .network_observer_row()
                .and_then(|row| {
                    launch
                        .humans
                        .iter()
                        .find(|human| human.raw_slot_index == Some(row) && human.is_observer())
                })
                .map(|human| human.name.clone());
            if !crate::app::shell_wol::lobby::clan_teams_even(wol.as_ref(), observer.as_deref()) {
                message(
                    renderer,
                    route,
                    multiplayer_setup,
                    wol,
                    dialogs,
                    shell_layout,
                    session,
                    session_mode,
                    strings,
                    "TXT_CLAN_NOSTART",
                    &[],
                );
                return Ok(());
            }
        }
    } else {
        let capacity_ok = capacity >= needed;
        if !capacity_ok {
            message(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                "TXT_SCENARIO_TOO_SMALL",
                &[CsfArg::Int(i64::from(capacity))],
            );
        }
        // The virtual14 callback still runs after a failed capacity check
        // and may mutate roles or the retained Cooperative partner record.
        let mode_ok = mode_start(
            renderer,
            route,
            multiplayer_shell_runtime,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            &mode,
        )?;
        if !capacity_ok || !mode_ok {
            return Ok(());
        }
        if all_allied(session) {
            message(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                "TXT_CANNOT_ALLY",
                &[],
            );
            return Ok(());
        }
        if !all_ready(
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
        ) {
            return Ok(());
        }
    }
    let launch = session.network_setup().expect("validated setup").clone();
    if !is_wol {
        crate::app::lan_service::prepare_host_timing(lan_service.as_mut(), session)?;
    }
    let max_ahead_frames = if is_wol {
        // Start Game Now derives WOL timing after OnGameStart.
        None
    } else {
        Some(
            session
                .network_max_ahead_frames()
                .ok_or_else(|| anyhow::anyhow!("host start has no admitted LAN protocol timing"))?,
        )
    };
    // mode+68 before the sole 69B8C0 assignment owner (BC 5DD3BD, C2
    // 0x790B38). The callback's declared-count write can survive a false
    // result while existing AI rows remain, so commit its two effects
    // independently.
    let map = maps
        .catalog()
        .shell_maps()
        .iter()
        .find(|map| {
            launch
                .selected_map_file
                .as_deref()
                .is_some_and(|file| file.eq_ignore_ascii_case(&map.file_name))
        })
        .ok_or_else(|| anyhow::anyhow!("selected scenario is unavailable"))?;
    let preparation = multiplayer_shell_runtime.prepare_network_mode_start(&launch, map)?;
    session.apply_network_ai_preparation(preparation.declared_count, preparation.opponents)?;
    let picked = session
        .network_setup()
        .expect("mode callback retains setup")
        .clone();
    // VERA's room with Teams set gives each player still on a Random start
    // one by team before the assignment's farthest free start would.
    super::super::teams::team_starts(
        game_config,
        protocol.as_ref(),
        skirmish_aux,
        maps,
        session,
        process_assets,
        true,
    )?;
    let launch = session
        .network_setup()
        .expect("mode callback retains setup")
        .clone();
    let banned = crate::app::shell_network_setup::bans::banned_countries(
        session,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, sim_runtime_rules),
        launch.options.bans,
    );
    let resolved = multiplayer_shell_runtime.resolve_network_assignments(&launch, &banned)?;
    session.accept_network_assignments(resolved)?;
    if is_wol {
        // An online start can still fail with its room open.
        session.keep_start_draw(picked);
        // C2: slot names 77DB90 before options 5E32D0(1,1).
        queue(protocol, NetworkSetupRequest::PublishRoster);
        queue(protocol, NetworkSetupRequest::PublishOptions);
    } else {
        queue(protocol, NetworkSetupRequest::PublishOptions);
        queue(protocol, NetworkSetupRequest::PublishRoster);
    }
    // Native mode+64 follows the resolved options/name publication, before
    // preview disposal and GO. Only Cooperative consumes Scenario RNG here.
    // RESIDUAL: its C1 (0x005C2710) is not sent; nothing reads the later
    // rounds, so guests keep their own.
    // C2 then calls mode+0x24 (0x790B62), a no-op except MPCooperative's
    // 5C1CB0 flag for its later 5C2680 save step: not ported.
    let launch = session.network_setup().expect("resolved setup");
    multiplayer_shell_runtime.complete_network_mode_assignments(launch)?;
    if !is_wol && lan_service.as_ref().is_some_and(|service|service.automation_offered()) {
        lan_service.as_mut().expect("checked").prepare_automation_review(session)?;
        let notice=crate::i18n::tr("VERA:LanAiFinalReview");
        super::super::room_notice(renderer,route,multiplayer_setup,wol,dialogs,shell_layout,session,session_mode,&notice);
        return Ok(());
    }
    let users: Vec<String> = launch
        .humans
        .iter()
        .map(|human| human.name.clone())
        .collect();
    let Some(max_ahead_frames) = max_ahead_frames else {
        if let Some(protocol) = protocol.as_mut() {
            protocol.submit_start(users);
        }
        return Ok(());
    };
    let agreed_seed = session
        .network_start_seed()
        .ok_or_else(|| anyhow::anyhow!("host setup has no proposed seed"))?;
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    if let Some(protocol) = protocol.as_mut() {
        queue_lan_go(protocol, launch, agreed_seed, max_ahead_frames, false);
    }
    shell_art.clear_map_preview();
    Ok(())
}

pub(in crate::app::shell_network_setup) fn request_campaign_start(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    process_assets: &ProcessAssets,
    strings: &Strings,
    check_ready: bool,
) -> anyhow::Result<()> {
    use super::super::campaign_room;
    let is_wol = super::super::dialog(wol.as_ref(), shell_layout, session, session_mode).wol();
    if is_wol && !crate::app::shell_wol::lobby_campaign_rooms(wol.as_ref()) {
        message(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            "VERA:CampaignRoomOnlineUnsupported",
            &[],
        );
        return Ok(());
    }
    let room = match campaign_room::publication(game_config, process_assets, session) {
        Ok(Some(room)) => room,
        Ok(None) => return Ok(()),
        Err(error) => {
            log::warn!("Campaign room publication refused: {error:#}");
            message(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                "VERA:CampaignRoomUnavailable",
                &[],
            );
            return Ok(());
        }
    };
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no setup"))?
        .clone();
    if launch.humans.iter().any(|human| human.is_observer()) {
        message(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            "VERA:CampaignRoomObservers",
            &[],
        );
        return Ok(());
    }
    if !is_wol && let Some(notice) = campaign_file_notice(session, &launch) {
        super::super::room_notice(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            &notice,
        );
        return Ok(());
    }
    if let Err(error) = campaign_room::prepare_current(game_config, session, process_assets, &room) {
        log::warn!("Campaign start refused: {error:#}");
        message(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            "VERA:CampaignRoomRoster",
            &[],
        );
        return Ok(());
    }
    if is_wol
        && check_ready
        && !all_ready(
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
        )
    {
        return Ok(());
    }
    session.accept_campaign_room(Some(room), launch.options.game_speed)?;
    if is_wol {
        let users = launch
            .humans
            .iter()
            .map(|human| human.name.clone())
            .collect();
        if let Some(protocol) = protocol.as_mut() {
            protocol.submit_start(users);
        }
    } else {
        if !all_ready(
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
        ) {
            return Ok(());
        }
        crate::app::lan_service::prepare_host_timing(lan_service.as_mut(), session)?;
        let seed = session
            .network_start_seed()
            .ok_or_else(|| anyhow::anyhow!("host campaign has no seed"))?;
        let max_ahead = session
            .network_max_ahead_frames()
            .ok_or_else(|| anyhow::anyhow!("host campaign has no timing"))?;
        if let Some(protocol) = protocol.as_mut() {
            queue_lan_go(protocol, &launch, seed, max_ahead, false);
        }
    }
    shell_art.clear_map_preview();
    Ok(())
}

fn campaign_file_notice(session: &MatchSession, launch: &SkirmishLaunchSession) -> Option<String> {
    let names = launch
        .humans
        .iter()
        .enumerate()
        .filter(|(index, _)| session.network_map_status(*index) != Some(1))
        .map(|(_, human)| human.name.as_str())
        .collect::<Vec<_>>();
    (!names.is_empty()).then(|| {
        crate::i18n::tr_fill(
            "VERA:CampaignRoomPeerFiles",
            &[("players", &names.join(", "))],
        )
    })
}

fn queue_lan_go(
    protocol: &mut NetworkSetupProtocol,
    launch: &SkirmishLaunchSession,
    agreed_seed: u32,
    max_ahead_frames: i32,
    reviewed: bool,
) {
    let pending = (0..launch.humans.len())
        .filter(|source| *source != launch.local_player_index)
        .collect();
    protocol.requests.push(NetworkSetupRequest::Go {
        agreed_seed,
        max_ahead_frames,
    });
    protocol.locked = true;
    // The transport starts the native drain only after all GO packets
    // have entered its existing global send queue.
    protocol.lan_go = Some(super::super::LanGoWait::HostSending { pending, reviewed });
}

/// A direct spawn host's start (docs/en/spawn.md): the launcher already
/// validated the roster, teams and map, so only BC's tail runs: LAN start
/// timing, then GO to every admitted guest. GO's replies, drain and
/// completion are the ordinary LAN owners'.
pub fn begin_external_lan_go(
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        super::super::external(protocol.as_ref())
            && !super::super::dialog(wol, shell_layout, session, session_mode).wol(),
        "no direct spawn setup"
    );
    anyhow::ensure!(session.host(), "only the direct host sends GO");
    anyhow::ensure!(
        protocol.as_ref().is_some_and(|protocol| !protocol.locked),
        "setup is locked"
    );
    crate::app::lan_service::prepare_host_timing(lan_service.as_mut(), session)?;
    let max_ahead_frames = session
        .network_max_ahead_frames()
        .ok_or_else(|| anyhow::anyhow!("host start has no admitted LAN protocol timing"))?;
    let agreed_seed = session
        .network_start_seed()
        .ok_or_else(|| anyhow::anyhow!("direct setup has no seed"))?;
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    log::info!(
        "Direct spawn: every guest answered; GO with MaxAhead {max_ahead_frames}, seed {agreed_seed}"
    );
    let protocol = protocol.as_mut().expect("checked setup");
    queue_lan_go(protocol, launch, agreed_seed, max_ahead_frames, false);
    Ok(())
}

/// VERA's shared LAN/online admission allows a human to play the ordinary
/// skirmish AI without creating another network participant. Observers and
/// a stale declared AI count cannot stand in for an actual opponent slot,
/// and players sharing a House count once, except in Cooperative: Start
/// adds its AI rows after this check (mode+68, `0x005C30C0`), so its two
/// partners count even on one start. VERA's own room (`watch_ai`) also
/// starts with everyone watching while two or more AI play.
fn has_minimum_players(launch: &SkirmishLaunchSession, watch_ai: bool) -> bool {
    let players = launch.human_start_owners().count();
    (players >= 1 || watch_ai) && players + launch.opponents.len() >= 2
}

fn all_allied(session: &MatchSession) -> bool {
    session
        .network_setup()
        .expect("validated setup")
        .all_allied()
}

/// Readiness (BC; C2 0x7907E0 from the WOL user records): an unready node
/// asks every peer to accept and prints the host line.
fn all_ready(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
) -> bool {
    let count = session
        .network_setup()
        .expect("validated setup")
        .humans
        .len();
    if (0..count).all(|index| session.network_player_ready(index)) {
        return true;
    }
    queue(protocol, NetworkSetupRequest::RequestAcceptance);
    // VERA's room keeps Start pressable as the host's call for Accept, so it
    // names who it still waits for instead of gamemd's general line.
    if super::super::dialog(wol.as_ref(), shell_layout, session, session_mode).modern {
        let launch = session.network_setup().expect("validated setup");
        let names = (0..count)
            .filter(|&index| !session.network_player_ready(index))
            .map(|index| launch.humans[index].name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let text = crate::i18n::tr_fill("VERA:StartWaitingFor", &[("names", &names)]);
        super::super::room_notice(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            &text,
        );
        return false;
    }
    message(
        renderer,
        route,
        multiplayer_setup,
        wol,
        dialogs,
        shell_layout,
        session,
        session_mode,
        strings,
        "GUI:HostGameStartHost",
        &[],
    );
    false
}

/// mode+14 (BC and C2 0x79091D): its effect commits, an error key prints.
fn mode_start(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    wol: &mut Option<WolVisit>,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    mode: &crate::skirmish_modes::SkirmishGameMode,
) -> anyhow::Result<bool> {
    let launch = session
        .network_setup()
        .expect("validated setup")
        .clone();
    let roles: Vec<_> = launch
        .humans
        .iter()
        .map(|human| human.role.native_value())
        .collect();
    match mode
        .class
        .validate_setup_start(launch.options.bases, &roles)
    {
        Ok(ModeStartEffect::None) => {}
        Ok(ModeStartEffect::FreeForAllSourceRoles) => {
            for (index, role) in launch.free_for_all_source_roles() {
                session.accept_network_human_role(index, role)?;
            }
        }
        Ok(ModeStartEffect::CooperativePartners) => {
            multiplayer_shell_runtime.bind_network_cooperative_partners(&launch);
        }
        Err(key) => {
            if let Some(key) = key {
                message(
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
                    &[],
                );
            }
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;

    fn fixture() -> SkirmishLaunchSession {
        let profile = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        serde_json::from_value(profile["launch"].clone()).unwrap()
    }

    #[test]
    fn lan_campaign_start_reports_which_player_lacks_matching_files() {
        let mut launch = fixture();
        launch.humans[0].name = "Host".into();
        let mut guest = launch.humans[0].clone();
        guest.name = "GuestWithoutFiles".into();
        guest.raw_slot_index = Some(2);
        launch.humans.push(guest);
        let mut session = MatchSession::default();
        session.enter_network(crate::app::match_runtime::session::NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(launch.clone(), true, None, false)
            .unwrap();
        session.set_network_map_status(0, 1).unwrap();
        session.set_network_map_status(1, 2).unwrap();
        let notice =
            campaign_file_notice(&session, &launch).expect("failed file proof is reported");
        assert!(notice.contains("GuestWithoutFiles"));
        assert!(!notice.contains("{players}"));
        session.set_network_map_status(1, 1).unwrap();
        assert_eq!(campaign_file_notice(&session, &launch), None);
    }

    #[test]
    fn one_human_can_start_against_an_actual_ai_slot() {
        let mut launch = fixture();
        assert_eq!(launch.humans.len(), 1);
        assert_eq!(launch.opponents.len(), 1);
        assert!(has_minimum_players(&launch, false));

        launch.opponents.clear();
        assert_eq!(launch.ai_player_count, 1);
        assert!(
            !has_minimum_players(&launch, false),
            "a declared count without an AI House is not an opponent"
        );
    }

    #[test]
    fn observers_do_not_replace_playing_humans_or_opponents() {
        let mut launch = fixture();
        launch.humans[0].set_observer(true);
        assert!(!has_minimum_players(&launch, false));
        // VERA's room starts with everyone watching two or more AI.
        assert!(!has_minimum_players(&launch, true));
        let mut second = launch.opponents[0].clone();
        second.raw_slot_index += 1;
        launch.opponents.push(second);
        assert!(!has_minimum_players(&launch, false));
        assert!(has_minimum_players(&launch, true));

        let mut player = fixture().local_player().clone();
        player.name = "Guest".into();
        player.raw_slot_index = Some(2);
        launch.humans.push(player);
        launch.opponents.clear();
        assert!(!has_minimum_players(&launch, false));

        // VERA shared control: two players on one start are one House.
        launch.humans[0].set_observer(false);
        assert!(!has_minimum_players(&launch, false));
    }

    /// Start adds Cooperative's AI rows after this check, so its two
    /// partners count even when they share one start's House; one alone
    /// still cannot start, nor can two on one start in Battle.
    #[test]
    fn cooperative_partners_on_one_start_may_start() {
        let mut launch = fixture();
        launch.mode.class = crate::skirmish_modes::MpModeClass::Cooperative;
        launch.opponents.clear();
        launch.humans[0].slot.start_position =
            crate::skirmish_launch::LaunchStartPosition::Position(0);
        assert!(!has_minimum_players(&launch, false));
        let mut partner = launch.local_player().clone();
        partner.name = "Partner".into();
        partner.raw_slot_index = Some(1);
        launch.humans.push(partner);
        let leaders: Vec<_> = launch
            .humans_with_house_leaders()
            .map(|(.., leader)| leader)
            .collect();
        assert_eq!(leaders, [0, 0]);
        assert!(has_minimum_players(&launch, false));
        launch.mode.class = crate::skirmish_modes::MpModeClass::Battle;
        assert!(!has_minimum_players(&launch, false));
    }
}
