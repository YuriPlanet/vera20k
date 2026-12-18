//! Presentation and transport of a completed authored campaign stage.
//! MatchSession owns the immutable options, vote, and handoff.

use crate::app::frontend::frontend_owners::ShellMessageBoxPurpose;
use crate::app::lan_service::{CampaignControlSend, LanService};
use crate::app::shell_network_setup::campaign_room;
use crate::net::global::GlobalMessage;
use crate::net::lan_messages::extended_setup::campaign::{Signal, StageChoice};
use crate::net::live_commands::LiveCommandSession;
use crate::sim::house_state::HouseOutcomeKind;
use crate::ui::shell::modal::ShellBox;

use super::session::{CampaignResult, MatchSession, NetworkReturnContext, StageHandoff, StageProgress};
use super::sim_host::SimHost;

/// What reaches the result of an authored campaign's stage.
#[derive(Debug, Clone, Copy)]
pub enum StageEvent {
    /// The stage ended.
    Finished(HouseOutcomeKind),
    /// A box was answered: `index` is the plan it asked about, `None` the
    /// box that waits for the other players.
    Answered {
        index: Option<usize>,
        response: usize,
    },
    /// The frame's turn to count votes, prepare the next stage and hand over.
    Poll { now_ms: u64 },
}

/// What the shell does about a [`StageEvent`].
#[must_use]
pub enum StageStep {
    Stay,
    /// A watcher has no say in the next stage: back to the main menu.
    WatchReturn,
    /// Leave the match's screens for the main menu and ask this there.
    Open(Option<StageBox>),
    /// Ask this in place of the box on screen.
    Ask(StageBox),
    /// The campaign ends here, with a notice for the main menu. The other
    /// players have been told.
    Leave { notice: Option<&'static str> },
    /// Everyone agreed on the next stage.
    Next(StageHandoff),
}

/// One message box of the stage result and what its answer is for.
pub struct StageBox {
    pub shell_box: ShellBox,
    pub purpose: ShellMessageBoxPurpose,
}

/// Run one event of the stage result over the transports it talks to.
pub fn advance(
    game_config: Option<&crate::util::config::GameConfig>,
    process_assets: &crate::app::process_assets::ProcessAssets,
    mut lan_service: Option<&mut LanService>,
    live_network: &mut Option<LiveCommandSession>,
    session: &mut MatchSession,
    sim_runtime: &SimHost,
    event: StageEvent,
) -> StageStep {
    let step = match event {
        StageEvent::Finished(outcome) => {
            open(game_config, process_assets, session, sim_runtime, outcome)
        }
        StageEvent::Answered { index, response } => answer(session, index, response),
        StageEvent::Poll { now_ms } => poll(
            game_config,
            lan_service.as_deref_mut(),
            live_network,
            session,
            process_assets,
            now_ms,
        ),
    };
    if matches!(step, StageStep::Leave { .. }) {
        send_abort(lan_service, live_network.as_mut(), session);
    }
    step
}

fn open(
    game_config: Option<&crate::util::config::GameConfig>,
    process_assets: &crate::app::process_assets::ProcessAssets,
    session: &mut MatchSession,
    sim_runtime: &SimHost,
    outcome: HouseOutcomeKind,
) -> StageStep {
    if session.local_connection_watches() {
        return StageStep::WatchReturn;
    }
    let captured = capture(game_config, process_assets, session, sim_runtime, outcome)
        .and_then(|result| session.open_campaign_result(result));
    if let Err(error) = captured {
        log::warn!("Cannot open campaign stage result: {error:#}");
        return StageStep::Leave {
            notice: Some("VERA:CampaignStageUnavailable"),
        };
    }
    let Some(result) = session.campaign_result() else {
        return StageStep::Open(None);
    };
    let initial = usize::from(outcome == HouseOutcomeKind::Victory && result.plans().len() > 1);
    StageStep::Open(plan_box(result, initial))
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

/// The box that asks whether to play plan `index`.
fn plan_box(result: &CampaignResult, index: usize) -> Option<StageBox> {
    let plan = result.plans().get(index)?;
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
    Some(StageBox {
        shell_box,
        purpose: ShellMessageBoxPurpose::AuthoredCampaignResult(Some(index)),
    })
}

/// The stage box's answer: 0 its choice, 2 the other route, 1 (Leave, Enter
/// or Escape) leaves the campaign; the waiting box's only button leaves too.
fn answer(session: &mut MatchSession, index: Option<usize>, response: usize) -> StageStep {
    let Some(result) = session.campaign_result() else {
        return StageStep::Stay;
    };
    match (index, response) {
        (Some(index), 2) => plan_box(result, (index + 1) % result.plans().len())
            .map_or(StageStep::Stay, StageStep::Ask),
        (Some(index), 0) => {
            let Some(choice) = result.plans().get(index).map(|plan| plan.choice) else {
                return StageStep::Stay;
            };
            session.vote_for_campaign_stage(choice);
            let tr = crate::i18n::tr;
            StageStep::Ask(StageBox {
                shell_box: ShellBox::message(
                    tr("VERA:CampaignWaitingForVotes"),
                    tr("VERA:CampaignLeaveStage"),
                    String::new(),
                    String::new(),
                ),
                purpose: ShellMessageBoxPurpose::AuthoredCampaignResult(None),
            })
        }
        _ => StageStep::Leave { notice: None },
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

fn poll(
    game_config: Option<&crate::util::config::GameConfig>,
    lan_service: Option<&mut LanService>,
    live_network: &mut Option<LiveCommandSession>,
    session: &mut MatchSession,
    process_assets: &crate::app::process_assets::ProcessAssets,
    now_ms: u64,
) -> StageStep {
    if session.campaign_result().is_none() {
        return StageStep::Stay;
    }
    if let Some(live) = live_network.as_ref() {
        session.confirm_campaign_stage_delivery(|batch| live.global().batch_delivered(batch));
    }
    let Some(result) = session.campaign_result() else {
        return StageStep::Stay;
    };
    match result.progress(session.network_connected_source_indices(), now_ms) {
        StageProgress::Commit => return commit(lan_service, live_network, session, now_ms),
        StageProgress::Abort => {
            return StageStep::Leave {
                notice: Some("VERA:CampaignStageVoteEnded"),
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
            return StageStep::Leave {
                notice: Some("VERA:CampaignStageUnavailable"),
            };
        }
    }
    let Some(local) = super::network_match::local_source(session) else {
        return StageStep::Stay;
    };
    let Some(signal) = session
        .campaign_result()
        .and_then(|result| result.outgoing(session.host(), local, now_ms))
    else {
        return StageStep::Stay;
    };
    let peers = recipients(lan_service.as_deref(), session, local);
    if !session.host() && peers.is_empty() {
        return StageStep::Stay;
    }
    if let Some(CampaignControlSend::Queued(batch)) = crate::app::lan_service::send_campaign_control(
        lan_service,
        live_network.as_mut(),
        session,
        &peers,
        signal,
    ) {
        session.confirm_campaign_stage_send(signal, now_ms, batch);
    }
    StageStep::Stay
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

fn send_abort(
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

/// Hand the room over to the stage everyone agreed on.
fn commit(
    lan_service: Option<&mut LanService>,
    live_network: &mut Option<LiveCommandSession>,
    session: &mut MatchSession,
    now_ms: u64,
) -> StageStep {
    if session.network_return_context() == Some(NetworkReturnContext::LanLobby) {
        let receipts = session.take_campaign_stage_receipts(now_ms);
        if let Err(error) = crate::app::lan_service::advance_campaign_transport(
            lan_service,
            live_network,
            receipts,
        ) {
            log::warn!("Cannot advance LAN campaign transport: {error:#}");
            return StageStep::Leave {
                notice: Some("VERA:CampaignStageUnavailable"),
            };
        }
    }
    match session.commit_campaign_stage(now_ms) {
        Ok(handoff) => StageStep::Next(handoff),
        Err(error) => {
            log::warn!("Cannot complete campaign stage handoff: {error:#}");
            StageStep::Leave {
                notice: Some("VERA:CampaignStageUnavailable"),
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

    /// A box answered after its result is gone asks nothing more and leaves
    /// nothing.
    #[test]
    fn an_answer_without_a_result_changes_nothing() {
        let mut session = MatchSession::default();
        for (index, response) in [(Some(0), 0), (Some(0), 1), (Some(0), 2), (None, 0)] {
            assert!(matches!(
                answer(&mut session, index, response),
                StageStep::Stay
            ));
        }
    }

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
