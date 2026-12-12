//! Presentation and transport of a completed authored campaign stage.
//! MatchSession owns the immutable options, vote, and handoff.

use crate::app::frontend::frontend_owners::{MainMenuOwner, ShellMessageBoxPurpose};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::lan_service::{CampaignControlSend, LanService};
use crate::app::shell_network_setup::campaign_room;
use crate::net::global::GlobalMessage;
use crate::net::lan_messages::extended_setup::campaign::{Signal, StageChoice};
use crate::net::live_commands::LiveCommandSession;
use crate::sim::house_state::HouseOutcomeKind;
use crate::ui::shell::modal::ShellBox;

use super::session::{CampaignResult, MatchSession, NetworkReturnContext, StageHandoff, StageProgress};
use super::sim_host::SimHost;

pub enum StageOpenOutcome {
    WatchReturn,
    Prepared { initial: usize },
    Failed { notice: &'static str },
}

pub enum StageAnswerAction {
    None,
    Abort { notice: Option<&'static str> },
}

pub enum StagePollAction {
    None,
    Commit,
    Abort { notice: &'static str },
}

pub enum StageCommitOutcome {
    Handoff(StageHandoff),
    Failed { notice: &'static str },
}

pub fn prepare_open(
    game_config: Option<&crate::util::config::GameConfig>,
    process_assets: &crate::app::process_assets::ProcessAssets,
    session: &mut MatchSession,
    sim_runtime: &SimHost,
    outcome: HouseOutcomeKind,
) -> StageOpenOutcome {
    if session.local_connection_watches() {
        return StageOpenOutcome::WatchReturn;
    }
    let captured = capture(game_config, process_assets, session, sim_runtime, outcome)
        .and_then(|result| session.open_campaign_result(result));
    if let Err(error) = captured {
        log::warn!("Cannot open campaign stage result: {error:#}");
        return StageOpenOutcome::Failed {
            notice: "VERA:CampaignStageUnavailable",
        };
    }
    let initial = usize::from(
        outcome == HouseOutcomeKind::Victory
            && session
                .campaign_result()
                .is_some_and(|result| result.plans().len() > 1),
    );
    StageOpenOutcome::Prepared { initial }
}

fn capture(
    game_config: Option<&crate::util::config::GameConfig>,
    process_assets: &crate::app::process_assets::ProcessAssets,
    session: &MatchSession,
    sim_runtime: &SimHost,
    outcome: HouseOutcomeKind,
) -> anyhow::Result<CampaignResult> {
    use anyhow::Context;
    let room = session
        .campaign_room()
        .context("campaign room disappeared")?;
    let manifest = campaign_room::load_manifest(game_config, process_assets, room)?;
    let sim = &sim_runtime
        .runtime()
        .context("finished campaign world disappeared")?
        .simulation;
    CampaignResult::capture(
        &manifest,
        room,
        sim,
        outcome,
        super::frame_pacer::wall_clock_ms(),
        session.network_connected_source_indices(),
    )
}

pub fn present(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    session: &MatchSession,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    index: usize,
) {
    let Some(result) = session.campaign_result() else {
        return;
    };
    let Some(plan) = result.plans().get(index) else {
        return;
    };
    let title = super::scenario_exit::outcome_title(result.outcome());
    let tr = crate::i18n::tr;
    let shell_box = ShellBox::message(
        format!("{title}\n{}", plan.title),
        tr(match plan.choice {
            StageChoice::Retry => "VERA:CampaignRetryStage",
            StageChoice::Route(_) => "VERA:CampaignContinueStage",
        }),
        tr("VERA:CampaignLeaveStage"),
        if result.plans().len() > 1 {
            tr("VERA:CampaignOtherRoute")
        } else {
            String::new()
        },
    );
    crate::app::shell_main_menu::open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        ShellMessageBoxPurpose::AuthoredCampaignResult(Some(index)),
    );
}

/// The stage box's answer: 0 its choice, 2 the other route, 1 (Leave, Enter
/// or Escape) leaves the campaign; the waiting box's only button leaves too.
pub fn answer(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    session: &mut MatchSession,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    index: Option<usize>,
    response: usize,
) -> StageAnswerAction {
    let Some(result) = session.campaign_result() else {
        return StageAnswerAction::None;
    };
    let tr = crate::i18n::tr;
    match (index, response) {
        (Some(index), 2) => {
            let next_index = (index + 1) % result.plans().len();
            present(
                window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                session,
                process_assets,
                options_profile,
                next_index,
            );
            StageAnswerAction::None
        }
        (Some(index), 0) => {
            let Some(choice) = result.plans().get(index).map(|plan| plan.choice) else {
                return StageAnswerAction::None;
            };
            session.vote_for_campaign_stage(choice);
            let shell_box = ShellBox::message(
                tr("VERA:CampaignWaitingForVotes"),
                tr("VERA:CampaignLeaveStage"),
                String::new(),
                String::new(),
            );
            crate::app::shell_main_menu::open_shell_message_box(
                window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                options_profile,
                shell_box,
                ShellMessageBoxPurpose::AuthoredCampaignResult(None),
            );
            StageAnswerAction::None
        }
        _ => StageAnswerAction::Abort { notice: None },
    }
}

pub fn receive(
    lan_service: Option<&LanService>,
    live_network: Option<&LiveCommandSession>,
    session: &mut MatchSession,
    source: usize,
    signal: Signal,
    receipt: Option<GlobalMessage>,
) {
    let from_host = crate::app::lan_service::campaign_host_source(lan_service, session)
        == Some(source);
    let relay_retry_delta = relay_retry_delta(
        session.network_return_context(),
        live_network,
        signal,
    );
    session.receive_campaign_stage_signal(
        source,
        from_host,
        signal,
        receipt,
        super::frame_pacer::wall_clock_ms(),
        relay_retry_delta,
    );
}

fn relay_retry_delta(
    context: Option<NetworkReturnContext>,
    live: Option<&LiveCommandSession>,
    signal: Signal,
) -> Option<u32> {
    if context == Some(NetworkReturnContext::Wol)
        && matches!(signal, Signal::StageBegin(_) | Signal::StageBegun(_))
    {
        live.map(|live| live.global().retry_delta())
    } else {
        None
    }
}

pub fn poll(
    game_config: Option<&crate::util::config::GameConfig>,
    lan_service: Option<&mut LanService>,
    live_network: Option<&mut LiveCommandSession>,
    session: &mut MatchSession,
    process_assets: &crate::app::process_assets::ProcessAssets,
    now_ms: u64,
) -> StagePollAction {
    if session.campaign_result().is_none() {
        return StagePollAction::None;
    }
    if let Some(live) = live_network.as_deref() {
        session.confirm_campaign_stage_delivery(|batch| live.global().batch_delivered(batch));
    }
    let Some(result) = session.campaign_result() else {
        return StagePollAction::None;
    };
    match result.progress(session.network_connected_source_indices(), now_ms) {
        StageProgress::Commit => return StagePollAction::Commit,
        StageProgress::Abort => {
            return StagePollAction::Abort {
                notice: "VERA:CampaignStageVoteEnded",
            };
        }
        StageProgress::Waiting => {}
    }
    if let Some(plan) = result.plan_to_prepare().cloned() {
        let prepared = campaign_room::prepare_stage(
            game_config,
            session,
            process_assets,
            &plan.stage,
            plan.carry,
        )
        .and_then(|room| {
            let start = campaign_room::prepare_current(game_config, session, process_assets, &room)?;
            session.stage_prepared(room, start, now_ms)
        });
        if let Err(error) = prepared {
            log::warn!("Cannot admit the next campaign stage: {error:#}");
            return StagePollAction::Abort {
                notice: "VERA:CampaignStageUnavailable",
            };
        }
    }
    let Some(local) = super::network_match::local_source(session) else {
        return StagePollAction::None;
    };
    let Some(signal) = session
        .campaign_result()
        .and_then(|result| result.outgoing(session.host(), local, now_ms))
    else {
        return StagePollAction::None;
    };
    let peers = recipients(lan_service.as_deref(), session, local);
    if !session.host() && peers.is_empty() {
        return StagePollAction::None;
    }
    if let Some(CampaignControlSend::Queued(batch)) = crate::app::lan_service::send_campaign_control(
        lan_service,
        live_network,
        session,
        &peers,
        signal,
    ) {
        session.confirm_campaign_stage_send(signal, now_ms, batch);
    }
    StagePollAction::None
}

fn recipients(lan_service: Option<&LanService>, session: &MatchSession, local: usize) -> Vec<usize> {
    if session.host() {
        session
            .network_connected_source_indices()
            .iter()
            .copied()
            .filter(|&source| source != local)
            .collect()
    } else {
        crate::app::lan_service::campaign_host_source(lan_service, session)
            .into_iter()
            .collect()
    }
}

pub fn send_abort(
    lan_service: Option<&mut LanService>,
    live_network: Option<&mut LiveCommandSession>,
    session: &MatchSession,
) {
    if let Some(local) = super::network_match::local_source(session) {
        let peers = recipients(lan_service.as_deref(), session, local);
        let _ = crate::app::lan_service::send_campaign_control(
            lan_service,
            live_network,
            session,
            &peers,
            Signal::StageAbort,
        );
    }
}

pub fn prepare_commit(
    lan_service: Option<&mut LanService>,
    live_network: &mut Option<LiveCommandSession>,
    session: &mut MatchSession,
    now_ms: u64,
) -> StageCommitOutcome {
    if session.network_return_context() == Some(NetworkReturnContext::LanLobby) {
        let receipts = session.take_campaign_stage_receipts(now_ms);
        if let Err(error) = crate::app::lan_service::advance_campaign_transport(
            lan_service,
            live_network,
            receipts,
        ) {
            log::warn!("Cannot advance LAN campaign transport: {error:#}");
            return StageCommitOutcome::Failed {
                notice: "VERA:CampaignStageUnavailable",
            };
        }
    }
    match session.commit_campaign_stage(now_ms) {
        Ok(handoff) => StageCommitOutcome::Handoff(handoff),
        Err(error) => {
            log::warn!("Cannot complete campaign stage handoff: {error:#}");
            StageCommitOutcome::Failed {
                notice: "VERA:CampaignStageUnavailable",
            }
        }
    }
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;
    use crate::net::live_commands::{LiveCommandMode, StartupAgreement};
    use crate::net::reliable::{LanConnectionConfig, LanConnections, RetryTiming};
    use crate::net::udp::{LanUdpTransport, UdpBindConfig};
    use std::net::{Ipv4Addr, SocketAddrV4};
    use std::num::NonZeroU32;

    #[test]
    fn unsequenced_wol_stage_receipts_still_have_relay_retry_timing() {
        let timing = RetryTiming::LAN_GUEST_COMPLETED_GLOBAL;
        let bind = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
        let transport = LanUdpTransport::bind(
            UdpBindConfig {
                primary: bind,
                alternate: bind,
            },
            LanConnections::new(LanConnectionConfig::default(), timing),
        )
        .unwrap();
        let rate = NonZeroU32::new(1).unwrap();
        let agreement =
            StartupAgreement::new([(0, 0)], [0], 1, 10, 30, rate, 0, 0, "", "").unwrap();
        let live =
            LiveCommandSession::new(agreement, transport, 0, 1, rate, LiveCommandMode::Wol, None)
                .unwrap();
        assert!(!live.uses_sequenced_lockstep());

        for signal in [
            Signal::StageBegin(StageChoice::Retry),
            Signal::StageBegun(StageChoice::Retry),
        ] {
            assert_eq!(
                relay_retry_delta(Some(NetworkReturnContext::Wol), Some(&live), signal),
                Some(timing.retry_delta)
            );
            assert_eq!(
                relay_retry_delta(Some(NetworkReturnContext::LanLobby), Some(&live), signal),
                None
            );
        }
    }
}
