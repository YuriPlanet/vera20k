//! The frozen campaign's ballot and next admission share NetworkPhase.
//! Presentation can choose a route and transport can deliver a record. Neither
//! can approve a transition, add a voter, or select new stage content.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::app::match_bootstrap::{LoadingStartup, PreparedCampaignStart};
use crate::app::match_protocol::campaign_room::CampaignRoom;
use crate::map::campaign_manifest::CampaignManifest;
use crate::net::global::{GlobalBatch, GlobalMessage};
use crate::net::lan_messages::extended_setup::campaign::{Signal, StageChoice};
use crate::sim::campaign_carry_over::StageCarryOver;
use crate::sim::house_state::HouseOutcomeKind;
use crate::sim::world::Simulation;

use super::{
    CampaignQuorum, CampaignResume, MatchSession, NetworkPhase, NetworkReturnContext,
    NetworkRoomReturn,
};

const VOTE_TIMEOUT_MS: u64 = 120_000;
const HANDOFF_TIMEOUT_MS: u64 = 15_000;
/// Online a player can drop out in the middle of the handoff, and the others
/// wait half a minute for them.
const ONLINE_HANDOFF_TIMEOUT_MS: u64 = 60_000;
const VOTE_RETRY_MS: u64 = 1_000;
/// Online, what a player has not answered is said again this often: a
/// reliable message is given up after ten seconds, so one sent to a player
/// who was cut off for longer is lost.
const HANDOFF_RETRY_MS: u64 = 3_000;

fn wol_stage_ack_grace_ms(retry_delta: u32) -> u64 {
    // Reliable global sends retry after retry_delta + 1 wall buckets of
    // 16 ms. Keep two retry opportunities and time for the return trip.
    ((u64::from(retry_delta) + 1) * 16 * 3).max(1_000)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagePlan {
    pub choice: StageChoice,
    pub stage: String,
    pub title: String,
    pub carry: StageCarryOver,
}

/// The vote on what follows a completed stage. One player leads it
/// (`CampaignQuorum`): they count the votes and, once everyone waited for has
/// voted for the same stage, hand it to the others in four steps (Prepare,
/// Accepted, Begin, Begun).
///
/// Online any of them can drop out meanwhile, the lead too, and come back.
/// Nobody takes back what they said, so whoever leads next goes on from what
/// is known. A lead who comes back still leads: both counted the votes of the
/// others, so both chose the same stage, and both are answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignResult {
    outcome: HouseOutcomeKind,
    plans: Vec<StagePlan>,
    ending_hash: u64,
    deadline_ms: u64,
    /// Everyone who played the stage to its end. The next one is prepared for
    /// all of them, missing or not, so that every game prepares the same.
    playing_sources: Vec<usize>,
    /// The players go back to their online room after the vote, where its
    /// host sees to who plays on. A direct match goes straight on with this
    /// very roster, so there a player who leaves ends the vote.
    online: bool,
    votes: BTreeMap<usize, StageChoice>,
    /// The vote's time is up, and it goes on without the players who dropped
    /// out earlier in the match and have not voted.
    overtime: bool,
    choice: Option<StageChoice>,
    /// Who still counts of those who were waited for at the choice.
    members: Vec<usize>,
    /// This game hands the stage to the others.
    leads: bool,
    /// Who handed it to this game, while they are waited for.
    led_by: Option<usize>,
    /// The next stage's recipe: as this game was told it, or prepared it.
    next: Option<[u8; 32]>,
    prepared: Option<(CampaignRoom, PreparedCampaignStart)>,
    accepted: BTreeSet<usize>,
    begun: BTreeSet<usize>,
    begun_receipts: Vec<GlobalMessage>,
    /// What this game owes each player who leads.
    answers: BTreeMap<usize, Signal>,
    last_said_ms: Option<u64>,
    begin_sent: bool,
    receipt_batches: Vec<GlobalBatch>,
    begin: bool,
    wol_ack_grace_until_ms: Option<u64>,
    aborted: bool,
}

pub enum StageHandoff {
    Lan(LoadingStartup),
    Wol,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum StageProgress {
    Waiting,
    Commit,
    Abort,
}

impl CampaignResult {
    /// The verified manifest supplies all route targets. The completed world
    /// supplies carry-over for branches, while Retry reuses the entry record.
    pub fn capture(
        manifest: &CampaignManifest,
        room: &CampaignRoom,
        sim: &Simulation,
        outcome: HouseOutcomeKind,
        now_ms: u64,
        playing_sources: &[usize],
    ) -> anyhow::Result<Self> {
        use anyhow::Context;
        let stage = manifest
            .stage(room.stage())
            .context("current stage is absent")?;
        let locale = crate::i18n::selected_language();
        let mut plans = vec![StagePlan {
            choice: StageChoice::Retry,
            stage: stage.id.clone(),
            title: stage.title(&locale).to_owned(),
            carry: room.carry_over().clone(),
        }];
        let carry = sim.save_stage_carry_over(&stage.carry_over)?;
        // The parser resolves every edge before a stage is admitted. Retain
        // canonical branch order even when titles and interface languages differ.
        for (index, (label, &target)) in stage.routes.iter().enumerate() {
            if label == "retry" {
                continue;
            }
            let next = manifest
                .stages
                .get(target)
                .context("route target is absent")?;
            plans.push(StagePlan {
                choice: StageChoice::Route(u16::try_from(index)?),
                stage: next.id.clone(),
                title: next.title(&locale).to_owned(),
                carry: carry.clone(),
            });
        }
        Ok(Self::new(
            outcome,
            plans,
            sim.state_hash(),
            now_ms,
            playing_sources.to_vec(),
        ))
    }

    fn new(
        outcome: HouseOutcomeKind,
        plans: Vec<StagePlan>,
        ending_hash: u64,
        now_ms: u64,
        playing_sources: Vec<usize>,
    ) -> Self {
        Self {
            outcome,
            plans,
            ending_hash,
            deadline_ms: now_ms.saturating_add(VOTE_TIMEOUT_MS),
            playing_sources,
            online: false,
            votes: BTreeMap::new(),
            overtime: false,
            choice: None,
            members: Vec::new(),
            leads: false,
            led_by: None,
            next: None,
            prepared: None,
            accepted: BTreeSet::new(),
            begun: BTreeSet::new(),
            begun_receipts: Vec::new(),
            answers: BTreeMap::new(),
            last_said_ms: None,
            begin_sent: false,
            receipt_batches: Vec::new(),
            begin: false,
            wol_ack_grace_until_ms: None,
            aborted: false,
        }
    }

    pub fn outcome(&self) -> HouseOutcomeKind {
        self.outcome
    }

    pub fn plans(&self) -> &[StagePlan] {
        &self.plans
    }

    pub fn playing_sources(&self) -> &[usize] {
        &self.playing_sources
    }

    fn ready_to_commit(&self, now_ms: u64) -> bool {
        self.begin
            && !self.aborted
            && self
                .wol_ack_grace_until_ms
                .is_none_or(|until| now_ms >= until)
    }

    pub fn progress(&self, playing: &[usize], now_ms: u64) -> StageProgress {
        if self.aborted || (!self.online && playing != self.playing_sources) {
            StageProgress::Abort
        } else if self.begin {
            // The receive pump admits the Begin before polling local time.
            // WOL keeps acknowledging duplicates on the old relay briefly
            // after that decision, even if the vote deadline is now past.
            if self.ready_to_commit(now_ms) {
                StageProgress::Commit
            } else {
                StageProgress::Waiting
            }
        } else if now_ms >= self.deadline_ms {
            StageProgress::Abort
        } else {
            StageProgress::Waiting
        }
    }

    fn accepts(&self, source: usize, choice: StageChoice) -> bool {
        self.playing_sources.contains(&source)
            && self.plans.iter().any(|plan| plan.choice == choice)
            && !self.aborted
            && !self.begin
    }

    fn handoff_timeout_ms(&self) -> u64 {
        if self.online {
            ONLINE_HANDOFF_TIMEOUT_MS
        } else {
            HANDOFF_TIMEOUT_MS
        }
    }

    /// Whose word this vote waits for.
    fn voters(&self, quorum: &CampaignQuorum) -> CampaignQuorum {
        quorum.only(|source| {
            if self.choice.is_some() {
                self.members.contains(&source)
            } else {
                self.playing_sources.contains(&source)
                    && !(self.overtime && self.dropped_out(quorum, source))
            }
        })
    }

    fn dropped_out(&self, quorum: &CampaignQuorum, source: usize) -> bool {
        source != quorum.local && quorum.lapsed(source) && !self.votes.contains_key(&source)
    }

    fn unanimity(&self, voters: &CampaignQuorum) -> Option<StageChoice> {
        let choice = self.votes.get(&voters.local).copied()?;
        voters
            .awaited
            .iter()
            .all(|source| self.votes.get(source) == Some(&choice))
            .then_some(choice)
    }

    /// Goes on from what is known with those who are waited for now.
    fn update(&mut self, quorum: &CampaignQuorum, now_ms: u64) {
        if self.aborted || self.begin {
            return;
        }
        if self.choice.is_none()
            && !self.overtime
            && now_ms >= self.deadline_ms
            && self
                .playing_sources
                .iter()
                .any(|&source| self.dropped_out(quorum, source))
        {
            self.overtime = true;
            self.deadline_ms = now_ms.saturating_add(self.handoff_timeout_ms());
        }
        let voters = self.voters(quorum);
        self.led_by = self.led_by.filter(|lead| voters.awaited.contains(lead));
        self.answers.retain(|lead, _| quorum.awaited.contains(lead));
        if !self.leads && self.led_by.is_none() && voters.leads() {
            self.choice = self.choice.or_else(|| self.unanimity(&voters));
            if self.choice.is_some() {
                self.leads = true;
                self.last_said_ms = None;
                self.deadline_ms = self
                    .deadline_ms
                    .max(now_ms.saturating_add(self.handoff_timeout_ms()));
            }
        }
        if self.choice.is_some() {
            self.members = voters.awaited;
        }
        if self.leads && self.prepared.is_some() {
            self.begin = self.members.iter().all(|source| {
                *source == quorum.local || (self.begin_sent && self.begun.contains(source))
            });
        }
    }

    pub fn plan_to_prepare(&self) -> Option<&StagePlan> {
        if self.prepared.is_some() {
            return None;
        }
        let choice = self.choice?;
        self.plans.iter().find(|plan| plan.choice == choice)
    }

    /// What this game has to say now, and to whom.
    pub fn outgoing(&self, quorum: &CampaignQuorum, now_ms: u64) -> Option<(Vec<usize>, Signal)> {
        if let Some((&lead, &answer)) = self.answers.first_key_value() {
            return Some((vec![lead], answer));
        }
        if self.aborted || self.begin {
            return None;
        }
        let due = |retry_ms| {
            self.last_said_ms
                .is_none_or(|said_ms| now_ms.saturating_sub(said_ms) >= retry_ms)
        };
        if !self.leads {
            // A reliable packet may have arrived while the lead was still
            // finishing its result audio. Repeat the same ballot until a
            // lead confirms the choice. Its source cannot change its vote.
            let lead = self.voters(quorum).lead();
            let vote = self.votes.get(&quorum.local).copied()?;
            return (self.led_by.is_none() && lead != quorum.local && due(VOTE_RETRY_MS))
                .then(|| (vec![lead], Signal::StageVote(vote)));
        }
        self.prepared.as_ref()?;
        let choice = self.choice?;
        let missing = |said: &BTreeSet<usize>| -> Vec<usize> {
            self.members
                .iter()
                .copied()
                .filter(|source| *source != quorum.local && !said.contains(source))
                .collect()
        };
        let unprepared = missing(&self.accepted);
        let (recipients, signal, first) = if unprepared.is_empty() {
            let signal = Signal::StageBegin(choice);
            (missing(&self.begun), signal, !self.begin_sent)
        } else {
            let signal = Signal::StagePrepare {
                choice,
                ending: self.ending_hash,
                next: self.next?,
            };
            (unprepared, signal, self.last_said_ms.is_none())
        };
        (first || (self.online && due(HANDOFF_RETRY_MS))).then_some((recipients, signal))
    }

    pub fn told_of_leaving(&self, quorum: &CampaignQuorum) -> Vec<usize> {
        let voters = self.voters(quorum);
        match self.led_by {
            _ if self.leads => voters.peers(),
            Some(lead) => vec![lead],
            None => voters.told_of_leaving(),
        }
    }

    fn record_vote(&mut self, source: usize, choice: StageChoice) {
        if self.accepts(source, choice) {
            self.votes.entry(source).or_insert(choice);
        }
    }

    /// Takes in what another player says. True for their first Begun.
    fn receive(
        &mut self,
        quorum: &CampaignQuorum,
        source: usize,
        signal: Signal,
        answer_until_ms: u64,
    ) -> bool {
        if !self.playing_sources.contains(&source) || self.begin {
            return false;
        }
        let voters = self.voters(quorum);
        let lead = self.led_by.unwrap_or(voters.lead());
        // Direct play has one lead, its host, who cannot drop out unnoticed.
        let may_lead = self.online || source == lead;
        match signal {
            Signal::StageVote(choice) => self.record_vote(source, choice),
            Signal::StagePrepare {
                choice,
                ending,
                next,
            } if may_lead && self.votes.get(&quorum.local) == Some(&choice) => {
                if ending != self.ending_hash || self.next.is_some_and(|known| known != next) {
                    self.aborted = true;
                    return false;
                }
                if self.choice.is_none() {
                    self.members = voters.awaited;
                    if !self.members.contains(&source) {
                        self.members.push(source);
                    }
                }
                self.choice = Some(choice);
                self.next = Some(next);
                self.deadline_ms = self.deadline_ms.max(answer_until_ms);
                if !self.leads {
                    self.led_by = Some(source);
                }
                if self.prepared.is_some() {
                    self.answers.insert(source, Signal::StageAccepted(choice));
                }
            }
            Signal::StageAccepted(choice)
                if self.leads && self.prepared.is_some() && self.choice == Some(choice) =>
            {
                self.accepted.insert(source);
            }
            Signal::StageBegin(choice)
                if may_lead
                    && self.prepared.is_some()
                    && !self.answers.contains_key(&source)
                    && self.choice == Some(choice) =>
            {
                self.answers.insert(source, Signal::StageBegun(choice));
                self.deadline_ms = self.deadline_ms.max(answer_until_ms);
            }
            Signal::StageBegun(choice)
                if self.leads && self.begin_sent && self.choice == Some(choice) =>
            {
                return self.begun.insert(source);
            }
            // Online the relay may have said that they left before this came,
            // so they need not be waited for. One it once lost touch with
            // leaves alone: the others go on.
            Signal::StageAbort if (may_lead || voters.leads()) && !quorum.lapsed(source) => {
                self.aborted = true;
            }
            _ => {}
        }
        false
    }

    fn confirm_send(
        &mut self,
        recipients: &[usize],
        signal: Signal,
        local: usize,
        now_ms: u64,
        batch: GlobalBatch,
    ) {
        match signal {
            Signal::StageAccepted(_) | Signal::StageBegun(_) => {
                self.answers
                    .retain(|lead, answer| *answer != signal || !recipients.contains(lead));
                if matches!(signal, Signal::StageBegun(_)) {
                    self.receipt_batches.push(batch);
                }
                return;
            }
            Signal::StageBegin(_) => {
                self.begin_sent = true;
                self.begun.insert(local);
            }
            _ => {}
        }
        self.last_said_ms = Some(now_ms);
    }

    /// A guest begins once the transport reports its StageBegun ACKed.
    fn confirm_delivery(&mut self, delivered: impl Fn(GlobalBatch) -> bool) {
        self.begin |= self.receipt_batches.iter().any(|&batch| delivered(batch));
    }

    fn verify_start(
        &mut self,
        room: CampaignRoom,
        startup: PreparedCampaignStart,
        local: usize,
        now_ms: u64,
    ) -> anyhow::Result<()> {
        let plan = self
            .plan_to_prepare()
            .ok_or_else(|| anyhow::anyhow!("no admitted vote"))?;
        anyhow::ensure!(plan.stage == room.stage() && &plan.carry == room.carry_over());
        let choice = plan.choice;
        // This recipe includes both digests of the destination map, the
        // manifest, role grants through that manifest and the exact carry.
        let mut digest = crate::util::sha256::Sha256::new();
        digest.update(&serde_json::to_vec(&room)?);
        let next = digest.finalize();
        anyhow::ensure!(
            self.next.is_none_or(|told| told == next),
            "the next stage differs from the admitted recipe"
        );
        self.next = Some(next);
        self.prepared = Some((room, startup));
        self.accepted.insert(local);
        if let Some(lead) = self.led_by {
            self.answers.insert(lead, Signal::StageAccepted(choice));
        }
        // Guests remain receptive past the lead's handoff deadline. A late
        // Begin is either consumed at this phase or refused by startup.
        let timeout = self.handoff_timeout_ms() * if self.leads { 1 } else { 2 };
        self.deadline_ms = now_ms.saturating_add(timeout);
        Ok(())
    }
}

impl MatchSession {
    pub fn open_campaign_result(
        &mut self,
        mut result: CampaignResult,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(!self.local_connection_watches(), "watchers do not vote");
        let network = self
            .network
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("no campaign visit"))?;
        let NetworkPhase::Frozen {
            startup,
            connections,
            room_return,
            campaign_abort_pending,
            ..
        } = &network.phase
        else {
            anyhow::bail!("a campaign result follows its frozen start");
        };
        anyhow::ensure!(
            startup.authored_campaign().is_some(),
            "not a campaign start"
        );
        anyhow::ensure!(
            result.playing_sources == connections.playing_sources,
            "the result roster changed"
        );
        result.aborted |= *campaign_abort_pending;
        result.online = network.return_context == NetworkReturnContext::Wol;
        network.phase = NetworkPhase::CampaignResult {
            startup: Arc::clone(startup),
            connections: connections.clone(),
            result: Box::new(result),
            room_return: room_return.clone(),
        };
        Ok(())
    }

    pub fn campaign_result(&self) -> Option<&CampaignResult> {
        match &self.network.as_ref()?.phase {
            NetworkPhase::CampaignResult { result, .. } => Some(result),
            _ => None,
        }
    }

    fn campaign_result_mut(&mut self) -> Option<&mut CampaignResult> {
        match &mut self.network.as_mut()?.phase {
            NetworkPhase::CampaignResult { result, .. } => Some(result),
            _ => None,
        }
    }

    pub fn vote_for_campaign_stage(&mut self, choice: StageChoice) {
        let Some(local) = super::super::network_match::local_source(self) else {
            return;
        };
        if let Some(result) = self.campaign_result_mut() {
            result.record_vote(local, choice);
        }
    }

    pub fn update_campaign_vote(&mut self, quorum: &CampaignQuorum, now_ms: u64) {
        if let Some(result) = self.campaign_result_mut() {
            result.update(quorum, now_ms);
        }
    }

    pub fn receive_campaign_stage_signal(
        &mut self,
        quorum: &CampaignQuorum,
        from: usize,
        signal: Signal,
        receipt: Option<GlobalMessage>,
        now_ms: u64,
        relay_retry_delta: Option<u32>,
    ) {
        let wol_ack_grace_ms = relay_retry_delta
            .filter(|_| self.network_return_context() == Some(NetworkReturnContext::Wol))
            .map(wol_stage_ack_grace_ms);
        // Even a late Prepare or Begin gives this game time for its answer.
        let answer_until_ms =
            now_ms.saturating_add(wol_ack_grace_ms.unwrap_or(0).max(HANDOFF_TIMEOUT_MS));
        let online = self.network_return_context() == Some(NetworkReturnContext::Wol);
        if let Some(result) = self.campaign_result_mut() {
            if result.receive(quorum, from, signal, answer_until_ms) {
                result.wol_ack_grace_until_ms =
                    wol_ack_grace_ms.map(|grace| now_ms.saturating_add(grace));
                if let Some(receipt) = receipt {
                    result.begun_receipts.push(receipt);
                }
            }
        } else if signal == Signal::StageAbort
            && (online || quorum.leads() || quorum.lead() == from)
            && !quorum.lapsed(from)
            && let Some(NetworkPhase::Frozen {
                startup,
                connections,
                campaign_abort_pending,
                ..
            }) = self.network.as_mut().map(|network| &mut network.phase)
            && startup.authored_campaign().is_some()
            && connections.playing_sources.contains(&from)
        {
            // The sender may reach the result dialog while this peer is
            // still finishing its outcome. Honor the abort at the result,
            // without interrupting the simulation or accepting a new vote.
            *campaign_abort_pending = true;
        }
    }

    pub fn take_campaign_stage_receipts(&mut self, now_ms: u64) -> Vec<GlobalMessage> {
        self.campaign_result_mut()
            .filter(|result| result.ready_to_commit(now_ms))
            .map(|result| std::mem::take(&mut result.begun_receipts))
            .unwrap_or_default()
    }

    pub fn confirm_campaign_stage_send(
        &mut self,
        recipients: &[usize],
        signal: Signal,
        now_ms: u64,
        batch: GlobalBatch,
    ) {
        let Some(local) = super::super::network_match::local_source(self) else {
            return;
        };
        if let Some(result) = self.campaign_result_mut() {
            result.confirm_send(recipients, signal, local, now_ms, batch);
        }
    }

    pub fn confirm_campaign_stage_delivery(&mut self, delivered: impl Fn(GlobalBatch) -> bool) {
        if let Some(result) = self.campaign_result_mut() {
            result.confirm_delivery(delivered);
        }
    }

    pub fn stage_prepared(
        &mut self,
        room: CampaignRoom,
        startup: PreparedCampaignStart,
        now_ms: u64,
    ) -> anyhow::Result<()> {
        let local = super::super::network_match::local_source(self)
            .ok_or_else(|| anyhow::anyhow!("no local playing source"))?;
        let result = self
            .campaign_result_mut()
            .ok_or_else(|| anyhow::anyhow!("no campaign result"))?;
        result.verify_start(room, startup, local, now_ms)
    }

    pub fn commit_campaign_stage(&mut self, now_ms: u64) -> anyhow::Result<StageHandoff> {
        let network = self
            .network
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("no campaign visit"))?;
        let NetworkPhase::CampaignResult {
            startup,
            connections,
            result,
            ..
        } = &network.phase
        else {
            anyhow::bail!("no campaign result");
        };
        anyhow::ensure!(
            result.ready_to_commit(now_ms),
            "campaign stage did not pass handoff"
        );
        anyhow::ensure!(
            result.online || connections.playing_sources == result.playing_sources,
            "campaign roster changed after handoff"
        );
        let lan_launch = if network.return_context == NetworkReturnContext::LanLobby {
            let (room, prepared) = result
                .prepared
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("no prepared campaign stage"))?;
            let previous = startup.launch_session();
            let local = &previous.local_player().name;
            let mut launch = previous.clone();
            launch.humans = self.campaign_launch_humans().cloned().collect();
            anyhow::ensure!(
                launch.humans.len() == room.player_names().count()
                    && launch
                        .humans
                        .iter()
                        .all(|human| room.source(&human.name).is_some()),
                "campaign continuation differs from the connected roster"
            );
            launch.local_player_index = launch
                .humans
                .iter()
                .position(|human| human.name == *local)
                .ok_or_else(|| anyhow::anyhow!("local player is not continuing the campaign"))?;
            launch.selected_map_file = Some(prepared.map_name.clone());
            launch.use_live_house_rows();
            Some(launch)
        } else {
            None
        };
        let network = self.network.as_mut().expect("admitted campaign visit");
        let NetworkPhase::CampaignResult {
            startup,
            mut connections,
            mut result,
            room_return,
        } = std::mem::replace(&mut network.phase, NetworkPhase::lobby())
        else {
            unreachable!("checked phase");
        };
        let (room, prepared) = result.prepared.take().expect("committed campaign plan");
        match lan_launch {
            Some(launch) => {
                connections.playing_sources = (0..launch.humans.len()).collect();
                network
                    .endpoints
                    .retain(|name, _| launch.humans.iter().any(|human| human.name == *name));
                let startup = Arc::new(
                    crate::app::match_bootstrap::PreparedNetworkStartup::new(
                        launch,
                        startup.seed.value,
                        startup.mode(),
                        self.host,
                        startup.max_ahead_frames(),
                        super::WolStartTerms::default(),
                    )
                    .with_campaign(prepared),
                );
                network.campaign_room = Some(room);
                network.loading_reports.clear();
                network.phase = NetworkPhase::Frozen {
                    startup: Arc::clone(&startup),
                    connections,
                    room_return,
                    campaign_abort_pending: false,
                    begun: false,
                };
                Ok(StageHandoff::Lan(LoadingStartup::Network(startup)))
            }
            None => {
                network.phase = NetworkPhase::Lobby {
                    room_return: NetworkRoomReturn::Wol {
                        dropships: room_return.dropships(),
                        cooperative: None,
                        campaign: Some(Box::new(CampaignResume { room, voted: true })),
                    },
                };
                Ok(StageHandoff::Wol)
            }
        }
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    fn manifest() -> CampaignManifest {
        CampaignManifest::read(
            "campaigns/test/campaign.ini",
            concat!(
                "[Stage Opening]\nMap=OPEN.MAP\n",
                "[Routes Opening]\nDetour=Detour\nWin=Finale\n",
                "[CarryOver Opening]\nHouse.Alpha=Credits\nHouse.Bravo=Credits\n",
                "[Stage Detour]\nMap=DETOUR.MAP\n",
                "[Stage Finale]\nMap=FINAL.MAP\n",
            )
            .as_bytes(),
        )
        .unwrap()
    }

    fn room(manifest: &CampaignManifest, stage: &str, carry: StageCarryOver) -> CampaignRoom {
        serde_json::from_value(serde_json::json!({
            "series": "test",
            "stage": stage,
            "manifest_sha256": manifest.digest,
            "map_sha256": "b".repeat(64),
            "effective_map_digest": "c".repeat(64),
            "attempt": 2,
            "player_limit": 2,
            "difficulty": 1,
            "playing_sources": [
                { "player": "Guest", "role": "Guest" },
                { "player": "Host", "role": "Host" }
            ],
            "carry_over": carry,
        }))
        .unwrap()
    }

    fn sent_batch() -> GlobalBatch {
        crate::net::global::GlobalChannel::new(
            Default::default(),
            crate::net::reliable::RetryTiming::LAN_GUEST_COMPLETED_GLOBAL,
        )
        .send_reliable_batch(b"", &["127.0.0.1:4001".parse().unwrap()])
        .unwrap()
    }

    fn result() -> CampaignResult {
        CampaignResult::new(
            HouseOutcomeKind::Defeat,
            vec![StagePlan {
                choice: StageChoice::Retry,
                stage: "Opening".to_owned(),
                title: "Opening".to_owned(),
                carry: StageCarryOver::default(),
            }],
            49,
            0,
            vec![0, 1],
        )
    }

    /// What the game of player `local` knows while it hears everyone in
    /// `playing`.
    fn quorum(playing: &[usize], local: usize, host: usize) -> CampaignQuorum {
        CampaignQuorum::new(playing, 0, 0, local, Some(host))
    }

    fn solo_room(manifest: &CampaignManifest, stage: &str) -> CampaignRoom {
        let mut setup =
            serde_json::to_value(room(manifest, stage, StageCarryOver::default())).unwrap();
        setup["player_limit"] = 1.into();
        setup["playing_sources"] = serde_json::json!([{ "player": "Host", "role": "" }]);
        serde_json::from_value(setup).unwrap()
    }

    fn lan_campaign_fixture(
        manifest: &CampaignManifest,
        room: CampaignRoom,
        remote_guest: bool,
    ) -> MatchSession {
        let profile = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
            serde_json::from_value(profile["launch"].clone()).unwrap();
        launch.humans[0].name = "Host".into();
        launch.opponents.clear();
        launch.ai_player_count = 0;
        if remote_guest {
            let mut guest = launch.humans[0].clone();
            guest.name = "Guest".into();
            guest.raw_slot_index = Some(1);
            launch.humans.insert(0, guest);
            launch.local_player_index = 1;
        }
        let start = campaign_fixture_start(manifest, &room);
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(launch, true, None, false)
            .unwrap();
        session
            .bind_network_endpoint("Host", "127.0.0.1:4001".parse().unwrap())
            .unwrap();
        if remote_guest {
            session
                .bind_network_endpoint("Guest", "127.0.0.1:4002".parse().unwrap())
                .unwrap();
        }
        session.accept_campaign_room(Some(room), 3).unwrap();
        session.prepare_network_timing(2, || 0).unwrap();
        session.freeze_network_start(19, Some(start)).unwrap();
        session
    }

    fn campaign_fixture_start(
        manifest: &CampaignManifest,
        room: &CampaignRoom,
    ) -> PreparedCampaignStart {
        let idx = manifest.stage_index(room.stage()).unwrap();
        let stage = &manifest.stages[idx];
        let authored = crate::sim::scenario_bootstrap::AuthoredCampaignStart::from_stage(
            stage,
            idx,
            1,
            room.carry_over().clone(),
        )
        .unwrap();
        // The implicit House is intentionally different from the fallback.
        let map = crate::rules::ini_parser::IniFile::from_str(
            "[Basic]\nPlayer=Bravo\n[Houses]\n0=Alpha\n1=Bravo\n",
        );
        let roster = crate::map::houses::parse_house_roster(&map, &[], None);
        let primary_houses = authored.primary_house_names(&roster, &map).unwrap();
        PreparedCampaignStart {
            authored,
            primary_houses,
            map_source: crate::map::source::LoadedMapSource::LegacyFallback {
                label: stage.map.clone(),
            },
            map_name: stage.map.clone(),
            map_effective_digest: "c".repeat(64),
            local_source: room.source("Host"),
            game_speed: 3,
        }
    }

    #[test]
    fn roleless_basic_player_remains_the_source_owner_in_the_result() {
        let manifest = manifest();
        let opening = solo_room(&manifest, "Detour");
        let mut session = lan_campaign_fixture(&manifest, opening.clone(), false);
        assert_eq!(session.network_source_owner(0).as_deref(), Some("Bravo"));
        let result = CampaignResult::capture(
            &manifest,
            &opening,
            &Simulation::new(),
            HouseOutcomeKind::Defeat,
            0,
            &[0],
        )
        .unwrap();
        session.open_campaign_result(result).unwrap();
        assert_eq!(session.network_source_owner(0).as_deref(), Some("Bravo"));
    }

    #[test]
    fn lan_handoff_reindexes_the_surviving_player_and_discards_the_departed_endpoint() {
        let manifest = CampaignManifest::read(
            "campaign.ini",
            &b"[Stage Opening]\nMap=OPEN.MAP\n[Roles Opening]\nGuest=Alpha\nHost=Bravo\n[Routes Opening]\nWin=Finale\n[Stage Finale]\nMap=FINAL.MAP\n"[..],
        ).unwrap();
        let opening = room(&manifest, "Opening", StageCarryOver::default());
        let mut session = lan_campaign_fixture(&manifest, opening.clone(), true);
        let endpoint = session.network_endpoint(1).unwrap();
        let departed = session.network_endpoint(0).unwrap();
        assert!(session.disconnect_network_participant(0));
        let result = CampaignResult::capture(
            &manifest,
            &opening,
            &Simulation::new(),
            HouseOutcomeKind::Victory,
            0,
            &[1],
        )
        .unwrap();
        let choice = result.plans()[1].choice;
        session.open_campaign_result(result).unwrap();
        session.vote_for_campaign_stage(choice);
        let alone = quorum(&[1], 1, 1);
        session.update_campaign_vote(&alone, 9);
        let next = solo_room(&manifest, "Finale");
        let start = campaign_fixture_start(&manifest, &next);
        session.stage_prepared(next, start, 10).unwrap();
        session.update_campaign_vote(&alone, 11);
        assert_eq!(
            session.campaign_result().unwrap().outgoing(&alone, 11),
            None
        );
        let StageHandoff::Lan(LoadingStartup::Network(next)) =
            session.commit_campaign_stage(11).unwrap()
        else {
            panic!("expected LAN continuation");
        };
        let launch = next.launch_session();
        assert_eq!(launch.humans.len(), 1);
        assert_eq!(launch.local_player_index, 0);
        assert_eq!(launch.local_player().name, "Host");
        assert_eq!(launch.selected_map_file.as_deref(), Some("FINAL.MAP"));
        assert_eq!(session.network_connected_source_indices(), &[0]);
        assert_eq!(session.network_endpoint(0), Some(endpoint));
        assert_eq!(session.network_endpoint_source(departed), None);
        assert_eq!(session.network.as_ref().unwrap().endpoints.len(), 1);
        assert_eq!(session.network_source_owner(0).as_deref(), Some("Bravo"));
    }

    /// The opening mission, won with 310 credits for Alpha and 470 for Bravo.
    fn won_opening(manifest: &CampaignManifest) -> CampaignResult {
        let mut sim = Simulation::new();
        for (name, credits) in [("Alpha", 310), ("Bravo", 470)] {
            let owner = sim.intern(name);
            let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, true, 0, 0);
            house.economy_mut_for_test().set_credits_for_test(credits);
            sim.register_house(house);
        }
        CampaignResult::capture(
            manifest,
            &room(manifest, "Opening", StageCarryOver::default()),
            &sim,
            HouseOutcomeKind::Victory,
            0,
            &[0, 1],
        )
        .unwrap()
    }

    /// What the host of a room gets back, online or on the local network.
    fn host_return(online: bool, campaign: Option<CampaignResume>) -> NetworkRoomReturn {
        let campaign = campaign.map(Box::new);
        if online {
            NetworkRoomReturn::Wol {
                dropships: true,
                cooperative: None,
                campaign,
            }
        } else {
            NetworkRoomReturn::LanHost {
                dropships: true,
                campaign,
            }
        }
    }

    /// The host's game once `room`'s mission is to be loaded.
    fn hosted_mission(
        manifest: &CampaignManifest,
        room: CampaignRoom,
        online: bool,
    ) -> MatchSession {
        let mut session = lan_campaign_fixture(manifest, room, true);
        if online {
            session.network.as_mut().unwrap().return_context = NetworkReturnContext::Wol;
        }
        session.set_network_room_return(host_return(online, None));
        session
    }

    fn back_in_lobby(mut session: MatchSession) -> NetworkRoomReturn {
        session.return_to_network_lobby().unwrap();
        assert!(session.campaign_room().is_none(), "no room is open yet");
        session.take_network_room_return()
    }

    /// The room comes back on the mission whose start was called off, the
    /// first or a later one with what it carried over, and its host starts it.
    /// A mission that began is over, however it was left.
    #[test]
    fn a_called_off_start_keeps_its_mission_and_one_that_began_does_not() {
        let manifest = manifest();
        let won = won_opening(&manifest).plans()[2].clone();
        assert!(!won.carry.is_empty());
        for (stage, carry) in [
            ("Opening", StageCarryOver::default()),
            (won.stage.as_str(), won.carry.clone()),
        ] {
            let mission = room(&manifest, stage, carry);
            for online in [false, true] {
                let mut session = hosted_mission(&manifest, mission.clone(), online);
                let kept = CampaignResume {
                    room: mission.clone(),
                    voted: false,
                };
                assert_eq!(
                    back_in_lobby(session.clone()),
                    host_return(online, Some(kept))
                );
                session.note_match_begun();
                assert_eq!(back_in_lobby(session), host_return(online, None));
            }
            // A guest on the local network goes back to the host's room, and
            // who has none to go back to stays without one.
            let guest = NetworkRoomReturn::LanGuest {
                host: "Host".into(),
                game_id: 7,
                until: None,
            };
            for unchanged in [guest, NetworkRoomReturn::Lobby] {
                let mut session = hosted_mission(&manifest, mission.clone(), false);
                session.set_network_room_return(unchanged.clone());
                assert_eq!(back_in_lobby(session), unchanged);
            }
        }
    }

    /// A player who leaves while the others load calls the start off.
    #[test]
    fn a_player_lost_while_loading_leaves_the_mission_in_the_room() {
        let manifest = manifest();
        let mission = room(&manifest, "Opening", StageCarryOver::default());
        let mut session = hosted_mission(&manifest, mission.clone(), true);
        assert!(session.retire_network_start_on_departure(0));
        let kept = CampaignResume {
            room: mission,
            voted: false,
        };
        assert_eq!(back_in_lobby(session), host_return(true, Some(kept)));
    }

    /// The mission after a vote has a start of its own, which can be called
    /// off although the one before had begun. On the local network it loads at
    /// once, online the voted room opens for it first.
    #[test]
    fn the_mission_after_a_vote_can_be_called_off_too() {
        let manifest = manifest();
        for online in [false, true] {
            let opening = room(&manifest, "Opening", StageCarryOver::default());
            let mut session = hosted_mission(&manifest, opening, online);
            session.note_match_begun();

            let mut result = won_opening(&manifest);
            let won = result.plans()[2].clone();
            let next = room(&manifest, &won.stage, won.carry);
            let host = quorum(&[0, 1], 1, 1);
            result.record_vote(0, won.choice);
            result.record_vote(1, won.choice);
            result.update(&host, 0);
            let start = campaign_fixture_start(&manifest, &next);
            result.verify_start(next.clone(), start, 1, 0).unwrap();
            result.receive(&host, 0, Signal::StageAccepted(won.choice), 0);
            let begin = result.outgoing(&host, 0).unwrap();
            result.confirm_send(&begin.0, begin.1, 1, 0, sent_batch());
            session.open_campaign_result(result).unwrap();
            assert_eq!(
                back_in_lobby(session.clone()),
                host_return(online, None),
                "the players have not agreed yet"
            );

            let begun = Signal::StageBegun(won.choice);
            session.receive_campaign_stage_signal(&host, 0, begun, None, 1, None);
            session.update_campaign_vote(&host, 1);
            session.commit_campaign_stage(1).unwrap();
            let kept = CampaignResume {
                room: next,
                voted: online,
            };
            assert_eq!(
                back_in_lobby(session.clone()),
                host_return(online, Some(kept))
            );
            if !online {
                session.note_match_begun();
                assert_eq!(back_in_lobby(session), host_return(online, None));
            }
        }
    }

    #[test]
    fn a_called_off_start_of_an_ordinary_room_brings_no_campaign() {
        for online in [false, true] {
            let mut session = MatchSession::default();
            session.enter_network(if online {
                NetworkReturnContext::Wol
            } else {
                NetworkReturnContext::LanLobby
            });
            session
                .accept_network_setup(super::super::tests::network_fixture(), true, None, false)
                .unwrap();
            session.prepare_network_timing(2, || 0).unwrap();
            session.freeze_network_start(73, None).unwrap();
            session.set_network_room_return(host_return(online, None));
            assert_eq!(back_in_lobby(session), host_return(online, None));
        }
    }

    #[test]
    fn a_watcher_cannot_vote_or_change_the_ballot_after_it_leaves() {
        let mut result = result();
        let host = quorum(&[0, 1], 0, 0);
        let vote = Signal::StageVote(StageChoice::Retry);
        result.record_vote(0, StageChoice::Retry);
        result.receive(&host, 2, vote, 0);
        result.update(&host, 1);
        assert!(result.plan_to_prepare().is_none());
        result.receive(&host, 2, Signal::StageAbort, 0);
        assert_eq!(
            result.progress(&[0, 1], VOTE_TIMEOUT_MS - 1),
            StageProgress::Waiting
        );
        result.receive(&host, 1, vote, 0);
        result.update(&host, 2);
        assert_eq!(result.plan_to_prepare().unwrap().stage, "Opening");
        // Direct play goes on with this very roster, or not at all. Online
        // the room sees to who plays on.
        assert_eq!(
            result.progress(&[0], VOTE_TIMEOUT_MS - 1),
            StageProgress::Abort
        );
        result.online = true;
        assert_eq!(
            result.progress(&[0], VOTE_TIMEOUT_MS - 1),
            StageProgress::Waiting
        );
    }

    #[test]
    fn a_different_terminal_hash_aborts_the_campaign_handoff() {
        let mut result = result();
        let choice = StageChoice::Retry;
        result.record_vote(1, choice);
        result.receive(
            &quorum(&[0, 1], 1, 0),
            0,
            Signal::StagePrepare {
                choice,
                ending: 50,
                next: [7; 32],
            },
            0,
        );
        assert_eq!(result.progress(&[0, 1], 1), StageProgress::Abort);
        assert!(!result.ready_to_commit(1));
    }

    #[test]
    fn stage_abort_received_during_outcome_is_honored_when_the_result_opens() {
        let manifest = manifest();
        let room = room(&manifest, "Opening", StageCarryOver::default());
        let mut host = lan_campaign_fixture(&manifest, room, true);
        let quorum = quorum(&[0, 1], 1, 1);
        host.receive_campaign_stage_signal(&quorum, 2, Signal::StageAbort, None, 1, None);
        let mut watcher_attempt = host.clone();
        watcher_attempt.open_campaign_result(result()).unwrap();
        assert_eq!(
            watcher_attempt
                .campaign_result()
                .unwrap()
                .progress(&[0, 1], 1),
            StageProgress::Waiting
        );

        host.receive_campaign_stage_signal(&quorum, 0, Signal::StageAbort, None, 2, None);
        assert!(
            host.campaign_result().is_none(),
            "do not interrupt the outcome"
        );
        host.open_campaign_result(result()).unwrap();
        assert_eq!(
            host.campaign_result().unwrap().progress(&[0, 1], 3),
            StageProgress::Abort
        );
    }

    #[test]
    fn wol_host_keeps_the_old_relay_for_a_retried_last_stage_begun() {
        let manifest = manifest();
        let room = room(&manifest, "Opening", StageCarryOver::default());
        let mut session = lan_campaign_fixture(&manifest, room.clone(), true);
        session.network.as_mut().unwrap().return_context = NetworkReturnContext::Wol;
        let choice = StageChoice::Retry;
        let host = quorum(&[0, 1], 1, 1);
        let mut result = result();
        result.record_vote(0, choice);
        result.record_vote(1, choice);
        result.update(&host, 0);
        let start = campaign_fixture_start(&manifest, &room);
        result.verify_start(room, start, 1, 0).unwrap();
        result.receive(&host, 0, Signal::StageAccepted(choice), 0);
        let begin = result.outgoing(&host, 0).unwrap();
        assert_eq!(begin, (vec![0], Signal::StageBegin(choice)));
        result.confirm_send(&begin.0, begin.1, 1, 0, sent_batch());
        session.open_campaign_result(result).unwrap();

        let retry_delta = crate::net::reliable::RetryTiming::LAN_GUEST_COMPLETED_GLOBAL.retry_delta;
        let received_at = 1_000;
        session.receive_campaign_stage_signal(
            &host,
            0,
            Signal::StageBegun(choice),
            None,
            received_at,
            Some(retry_delta),
        );
        session.update_campaign_vote(&host, received_at);
        let released_at = received_at + wol_stage_ack_grace_ms(retry_delta);
        let result = session.campaign_result().unwrap();
        assert_eq!(
            result.progress(&[0, 1], released_at - 1),
            StageProgress::Waiting
        );
        assert_eq!(result.progress(&[0, 1], released_at), StageProgress::Commit);
    }

    #[test]
    fn branch_handoff_keeps_each_house_and_a_begin_at_the_guest_deadline() {
        let manifest = manifest();
        // Slot order deliberately differs from the room coordinator.
        let mut host = won_opening(&manifest);
        let mut guest = host.clone();
        assert!(
            host.plans()[0].carry.is_empty(),
            "retry restores entry state"
        );
        assert_eq!(host.plans()[1].stage, "Detour");
        assert_eq!(host.plans()[2].stage, "Finale");
        let winning = host.plans()[2].clone();
        let houses = serde_json::to_value(&winning.carry).unwrap();
        assert_eq!(houses["houses"][0]["credits"], 310);
        assert_eq!(houses["houses"][1]["credits"], 470);

        let batch = sent_batch();
        let choice = winning.choice;
        let (hosting, visiting) = (quorum(&[0, 1], 1, 1), quorum(&[0, 1], 0, 1));
        // One pass of either side, and what it has to say.
        let host_says = |host: &mut CampaignResult, now_ms| {
            host.update(&hosting, now_ms);
            let said = host.outgoing(&hosting, now_ms);
            said.map(|(recipients, signal)| {
                assert_eq!(recipients, [0]);
                host.confirm_send(&recipients, signal, 1, now_ms, batch);
                signal
            })
        };
        let guest_says = |guest: &mut CampaignResult, now_ms| {
            guest.update(&visiting, now_ms);
            let said = guest.outgoing(&visiting, now_ms);
            said.map(|(recipients, signal)| {
                assert_eq!(recipients, [1]);
                guest.confirm_send(&recipients, signal, 0, now_ms, batch);
                signal
            })
        };
        host.record_vote(1, choice);
        guest.record_vote(0, choice);
        let vote = guest_says(&mut guest, 0).unwrap();
        host.receive(&hosting, 0, vote, 0);
        assert_eq!(host_says(&mut host, 1), None, "it prepares the stage first");
        assert_eq!(host.plan_to_prepare(), Some(&winning));
        let room = room(&manifest, &winning.stage, winning.carry);
        let start = PreparedCampaignStart {
            authored: crate::sim::scenario_bootstrap::AuthoredCampaignStart::from_stage(
                manifest.stage("Finale").unwrap(),
                2,
                1,
                room.carry_over().clone(),
            )
            .unwrap(),
            primary_houses: vec!["Alpha".into(), "Bravo".into()],
            map_source: crate::map::source::LoadedMapSource::LegacyFallback {
                label: "FINAL.MAP".into(),
            },
            map_name: "FINAL.MAP".into(),
            map_effective_digest: "c".repeat(64),
            local_source: Some(1),
            game_speed: 3,
        };
        host.verify_start(room.clone(), start.clone(), 1, 10)
            .unwrap();
        let prepare = host_says(&mut host, 10).unwrap();
        guest.receive(&visiting, 1, prepare, 0);
        let mut wrong_room = serde_json::to_value(&room).unwrap();
        wrong_room["effective_map_digest"] = serde_json::json!("d".repeat(64));
        let wrong_room = serde_json::from_value(wrong_room).unwrap();
        assert!(
            guest
                .verify_start(wrong_room, start.clone(), 0, 11)
                .is_err()
        );
        guest.verify_start(room, start, 0, 11).unwrap();
        assert_eq!(host_says(&mut host, 11), None);
        let accepted = guest_says(&mut guest, 11).unwrap();
        host.receive(&hosting, 0, accepted, 0);
        let begin = host_says(&mut host, 12).unwrap();
        assert_eq!(begin, Signal::StageBegin(choice));
        host.update(&hosting, 12);
        assert!(
            !host.ready_to_commit(12),
            "begin must reach the guest before old transport retires"
        );
        let previous_deadline = guest.deadline_ms;
        let begin_received = previous_deadline - 1;
        guest.receive(&visiting, 1, begin, begin_received + HANDOFF_TIMEOUT_MS);
        let begun = guest_says(&mut guest, begin_received).unwrap();
        assert_eq!(begun, Signal::StageBegun(choice));
        assert_eq!(
            guest.progress(&[0, 1], previous_deadline + 1),
            StageProgress::Waiting,
            "a late Begin still leaves time to retry the receipt"
        );
        host.receive(&hosting, 0, begun, 0);
        host.update(&hosting, 13);
        assert_eq!(
            host.progress(&[0, 1], host.deadline_ms),
            StageProgress::Commit
        );
        guest.confirm_delivery(|delivered| delivered == batch);
        assert_eq!(
            guest.progress(&[0, 1], guest.deadline_ms),
            StageProgress::Commit
        );
    }

    const PLAYING: [usize; 3] = [0, 1, 2];
    const PASS_MS: u64 = 100;

    /// The games of three players at the vote. Player 0 is the host.
    struct Vote {
        manifest: CampaignManifest,
        room: CampaignRoom,
        results: Vec<CampaignResult>,
        /// A Begun of this game was received.
        begun: [bool; 3],
        /// How the vote ended in each game. A game that ended it has left
        /// the match.
        ended: [Option<StageProgress>; 3],
        /// What the relay said so far, and when: who is absent, and who once
        /// was.
        said: Vec<(u64, u32, u32)>,
        /// How much later each game takes it in.
        late_ms: [u64; 3],
        /// Nothing said to or by this player gets through.
        cut: [bool; 3],
        now_ms: u64,
    }

    impl Vote {
        fn new(online: bool) -> Self {
            let manifest = manifest();
            let room = room(&manifest, "Finale", StageCarryOver::default());
            let mut result = CampaignResult::capture(
                &manifest,
                &room,
                &Simulation::new(),
                HouseOutcomeKind::Defeat,
                0,
                &PLAYING,
            )
            .unwrap();
            result.online = online;
            Self {
                manifest,
                room,
                results: vec![result; 3],
                begun: [false; 3],
                ended: [None; 3],
                said: vec![(0, 0, 0)],
                late_ms: [0; 3],
                cut: [false; 3],
                now_ms: 0,
            }
        }

        fn quorum(&self, local: usize) -> CampaignQuorum {
            let known = |said: &&(u64, u32, u32)| said.0 + self.late_ms[local] <= self.now_ms;
            let (_, absent, lapsed) = self.said.iter().rfind(known).copied().unwrap_or_default();
            CampaignQuorum::new(&PLAYING, absent, lapsed, local, Some(0))
        }

        /// All of them vote to play the stage again.
        fn vote(&mut self, players: &[usize]) {
            for &player in players {
                self.results[player].record_vote(player, StageChoice::Retry);
            }
        }

        fn say(&mut self, from: usize, to: &[usize], signal: Signal) {
            for &to in to {
                if self.cut[from] || self.cut[to] || self.ended[to].is_some() {
                    continue;
                }
                let quorum = self.quorum(to);
                let answer_until_ms = self.now_ms + HANDOFF_TIMEOUT_MS;
                if self.results[to].receive(&quorum, from, signal, answer_until_ms) {
                    self.results[to].wol_ack_grace_until_ms = Some(self.now_ms + 1_000);
                }
                self.begun[from] |= matches!(signal, Signal::StageBegun(_));
            }
        }

        /// One pass of every game, as `match_runtime::stage_result` makes it.
        fn pass(&mut self) {
            self.now_ms += PASS_MS;
            for local in PLAYING {
                if self.ended[local].is_some() {
                    continue;
                }
                let quorum = self.quorum(local);
                let begun = self.begun[local];
                let result = &mut self.results[local];
                result.confirm_delivery(|_| begun);
                result.update(&quorum, self.now_ms);
                match result.progress(&PLAYING, self.now_ms) {
                    StageProgress::Waiting => {}
                    progress => {
                        let told = result.told_of_leaving(&quorum);
                        self.leave(local, progress);
                        if progress == StageProgress::Abort {
                            self.say(local, &told, Signal::StageAbort);
                        }
                        continue;
                    }
                }
                if result.plan_to_prepare().is_some() {
                    let start = campaign_fixture_start(&self.manifest, &self.room);
                    result
                        .verify_start(self.room.clone(), start, local, self.now_ms)
                        .unwrap();
                }
                if let Some((recipients, signal)) = result.outgoing(&quorum, self.now_ms) {
                    result.confirm_send(&recipients, signal, local, self.now_ms, sent_batch());
                    self.say(local, &recipients, signal);
                }
            }
        }

        fn run_for(&mut self, ms: u64) {
            for _ in 0..ms / PASS_MS {
                self.pass();
            }
        }

        fn relay_says(&mut self, change: impl Fn(u32, u32) -> (u32, u32)) {
            let &(_, absent, lapsed) = self.said.last().unwrap();
            let (absent, lapsed) = change(absent, lapsed);
            self.said.push((self.now_ms, absent, lapsed));
        }

        /// The relay names `player` silent long enough, or hears it again.
        fn lose(&mut self, player: usize) {
            self.relay_says(|absent, lapsed| (absent | 1 << player, lapsed | 1 << player));
        }

        fn hear(&mut self, player: usize) {
            self.relay_says(|absent, lapsed| (absent & !(1 << player), lapsed));
            self.cut[player] = false;
        }

        /// The game of `player` ends the vote and leaves the match.
        fn leave(&mut self, player: usize, progress: StageProgress) {
            self.ended[player] = Some(progress);
            self.relay_says(|absent, lapsed| (absent | 1 << player, lapsed));
        }

        fn others(player: usize) -> [usize; 2] {
            [[1, 2], [0, 2], [0, 1]][player]
        }

        /// They all go on, to the same stage.
        fn went_on(&self, players: &[usize]) -> bool {
            let next = self.results[players[0]].next;
            next.is_some()
                && players.iter().all(|&player| {
                    self.ended[player] == Some(StageProgress::Commit)
                        && self.results[player].next == next
                })
        }
    }

    #[test]
    fn everyone_who_is_there_is_waited_for_however_late_they_vote() {
        for online in [false, true] {
            for slow in PLAYING {
                let mut vote = Vote::new(online);
                vote.vote(&Vote::others(slow));
                vote.run_for(VOTE_TIMEOUT_MS - 5_000);
                assert_eq!(vote.ended, [None; 3], "player {slow} thinks");
                vote.vote(&[slow]);
                vote.run_for(5_000);
                assert!(vote.went_on(&PLAYING), "{:?}", vote.ended);
            }
        }
    }

    #[test]
    fn a_player_who_is_there_and_never_votes_still_ends_the_vote() {
        for online in [false, true] {
            let mut vote = Vote::new(online);
            vote.vote(&[0, 1]);
            vote.run_for(VOTE_TIMEOUT_MS - PASS_MS);
            assert_eq!(vote.ended, [None; 3]);
            vote.run_for(1_000);
            assert_eq!(vote.ended, [Some(StageProgress::Abort); 3]);
        }
    }

    /// Whoever drops out before the vote, the host too: the others go on
    /// once nobody waits for that player any longer. Back again when they
    /// have left for their room, the player follows them alone.
    #[test]
    fn the_vote_goes_on_without_a_missing_player_who_follows_when_back() {
        for missing in PLAYING {
            let mut vote = Vote::new(true);
            vote.cut[missing] = true;
            vote.vote(&Vote::others(missing));
            vote.run_for(30_000);
            assert_eq!(vote.ended, [None; 3], "player {missing} is waited for");
            vote.lose(missing);
            vote.run_for(5_000);
            assert!(vote.went_on(&Vote::others(missing)), "{:?}", vote.ended);
            assert_eq!(vote.ended[missing], None);
            vote.hear(missing);
            vote.vote(&[missing]);
            vote.run_for(1_000);
            assert!(vote.went_on(&PLAYING), "player {missing} is back");
        }
    }

    /// A player can drop out at any step of the handoff, the one who leads it
    /// too, and come back at any later one.
    #[test]
    fn a_player_lost_and_back_at_any_step_of_the_handoff_holds_nobody() {
        for missing in PLAYING {
            for lost_after in 0..20 {
                for back_after in (0..20).chain([100]) {
                    let mut vote = Vote::new(true);
                    vote.vote(&PLAYING);
                    vote.run_for(lost_after * PASS_MS);
                    vote.cut[missing] = true;
                    vote.run_for(30_000);
                    vote.lose(missing);
                    vote.run_for(back_after * PASS_MS);
                    vote.hear(missing);
                    vote.run_for(10_000);
                    assert!(
                        vote.went_on(&PLAYING),
                        "player {missing} lost after {lost_after} and back after {back_after}: \
                         {:?}",
                        vote.ended
                    );
                }
            }
        }
    }

    /// The games need not notice at the same moment that a player is gone or
    /// back, so for a while two of them can lead. They still go on together.
    #[test]
    fn games_that_notice_a_loss_or_a_return_at_different_times_go_on_together() {
        for late_ms in [[0, 800, 5_000], [5_000, 800, 0], [800, 5_000, 0]] {
            for missing in PLAYING {
                for lost_after in (0..20).step_by(3) {
                    for back_after in (0..70).step_by(6) {
                        let mut vote = Vote::new(true);
                        vote.late_ms = late_ms;
                        vote.vote(&PLAYING);
                        vote.run_for(lost_after * PASS_MS);
                        vote.cut[missing] = true;
                        vote.run_for(30_000);
                        vote.lose(missing);
                        vote.run_for(back_after * PASS_MS);
                        vote.hear(missing);
                        vote.run_for(20_000);
                        assert!(
                            vote.went_on(&PLAYING),
                            "player {missing} lost after {lost_after} and back after \
                             {back_after}, taken in {late_ms:?} ms later: {:?}",
                            vote.ended
                        );
                    }
                }
            }
        }
    }

    /// A short break needs no judgement by the relay: what was lost in it is
    /// said again.
    #[test]
    fn a_short_break_at_any_step_of_the_handoff_changes_nothing() {
        for missing in PLAYING {
            for lost_after in 0..20 {
                let mut vote = Vote::new(true);
                vote.vote(&PLAYING);
                vote.run_for(lost_after * PASS_MS);
                vote.cut[missing] = true;
                vote.run_for(12_000);
                vote.cut[missing] = false;
                vote.run_for(10_000);
                assert!(vote.went_on(&PLAYING), "player {missing} {lost_after}");
            }
        }
    }

    /// One who dropped out during the mission and is back, but not yet at
    /// its end, has the whole vote to catch up. After it the others go on.
    #[test]
    fn a_player_still_catching_up_does_not_end_the_vote_for_the_others() {
        for missing in PLAYING {
            let mut vote = Vote::new(true);
            vote.lose(missing);
            vote.hear(missing);
            vote.vote(&Vote::others(missing));
            vote.run_for(VOTE_TIMEOUT_MS - PASS_MS);
            assert_eq!(vote.ended, [None; 3]);
            vote.run_for(5_000);
            assert!(vote.went_on(&Vote::others(missing)), "{:?}", vote.ended);
        }
    }

    /// Leave at the vote ends the campaign for all, as before, whoever leads.
    #[test]
    fn a_player_who_leaves_the_vote_still_ends_it() {
        for leaver in PLAYING {
            let mut vote = Vote::new(true);
            vote.vote(&Vote::others(leaver));
            vote.run_for(2_000);
            let told = vote.results[leaver].told_of_leaving(&vote.quorum(leaver));
            vote.say(leaver, &told, Signal::StageAbort);
            vote.leave(leaver, StageProgress::Abort);
            vote.run_for(1_000);
            assert_eq!(vote.ended, [Some(StageProgress::Abort); 3], "{leaver}");
        }
    }
}
