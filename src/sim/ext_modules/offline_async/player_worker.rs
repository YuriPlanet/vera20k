//! Owner-side player Worker (offline and explicit certified LAN experiment). Reuses the detached Bot Wasm host, not
//! its bot claims, slot, saved state or native module-order receiver.
use super::*;
use crate::sim::command::{Command, CommandRecord};
use crate::sim::ext_modules::player_proxy::{Admission, Copilot, ForceScope, Grant, Permissions, PlayerAuthority, Policy, ObservationFailure};
use std::collections::BTreeSet;
use crate::sim::ext_modules::bridge_policy::BridgeProfile;
use vera20k_net::net::live_commands::{LiveCommandSession, automation::{AuthorityLease,Ticket,Execution}};
use crate::sim::ext_modules::player_proxy::{Refusal,Beacon,BeaconView};

struct PendingNative {
    ticket: MailTicket,
    frame: u32,
    record: CommandRecord,
    /// The same order as the native queue shows it.
    command: Command,
    matches: u32,
    applied: bool,
    network_ticket: Option<Ticket>,
}

/// A stopped, possibly non-returning guest cannot be replaced indefinitely.
/// Keep this token until it has actually exited; no blocking join.
pub struct Retiring(Arc<Shared>);
impl Retiring {
    pub fn finished(&self) -> bool {
        self.0.phase.load(Ordering::Acquire) >= FAULTED
    }
}

#[derive(Clone, Debug)]
pub struct PlayerDiagnostics {
    pub phase: WorkerPhase,
    pub published: u64,
    pub submitted: u64,
    pub acknowledged: u64,
    pub admitted: u64,
    pub applied: u64,
    pub refused: u64,
    pub indeterminate: u64,
    pub manual_barriers: u64,
    pub callbacks: u64,
    pub controller_generation:u64,
    pub grant_generation:u64,
    pub stale_grant_refused:u64,
}

pub struct PlayerWorker {
    worker: Controller,
    pilot: Copilot,
    selected: BTreeSet<u64>,
    observation_floor: u32,
    pending: Option<PendingNative>,
    applied: u64,
    refused: u64,
    indeterminate: u64,
    manual_barriers: u64,
    lease: Option<AuthorityLease>,
    network_stopping: bool,
    allowed_ceiling:Permissions,
    stale_grant_refused:u64,
    ui_beacon:Option<(u64,Beacon)>,
    last_beacon_views:Vec<BeaconView>,
    external_profile:Option<BridgeProfile>,
}

impl PlayerWorker {
    pub fn start(sim: &Simulation, bytes: &[u8], allowed: Permissions, config: Config) -> Result<Self, String> {
        if !session_allowed(sim.session()) || sim.replay_presentation_enabled() || sim.session().outcome_request().is_some() {
            return Err("Copilot requires a live offline skirmish".into());
        }
        Self::start_bound(sim,bytes,allowed,config,Policy::OfflineOnly,None)
    }

    /// Headless/explicit room-owner experiment. The production lobby has
    /// not been connected. Claim from the exact certified live session,
    /// never accept a caller-manufactured policy bool or raw source.
    pub fn start_network(sim:&Simulation,live:&mut LiveCommandSession,bytes:&[u8],config:Config)->Result<Self,String> {
        if sim.session().game_mode()!=ScenarioGameMode::Lan || sim.replay_presentation_enabled()
            || sim.session().outcome_request().is_some() {
            return Err("Network Copilot requires live LAN".into());
        }
        let authority=PlayerAuthority::bind(sim,Policy::RoomApprovedPlayer).map_err(|e|format!("LAN authority: {e:?}"))?;
        let lease=live.claim_automation_authority(bytes).map_err(|e|format!("LAN lease: {e:?}"))?;
        if lease.sender()!=authority.source() { return Err("LAN lease does not match local player".into()); }
        Self::start_bound(sim,bytes,Permissions::FORCES,config,Policy::RoomApprovedPlayer,Some(lease))
    }

    fn start_bound(sim:&Simulation,bytes:&[u8],allowed:Permissions,config:Config,
        policy:Policy,lease:Option<AuthorityLease>)->Result<Self,String> {
        if allowed == Permissions::NONE { return Err("Copilot needs explicit delegation".into()); }
        validate_config(config)?;
        if bytes.is_empty() || bytes == ASYNC_SLOT_MARKER || bytes.len() > crate::map::ext_module_pack::MAX_MODULE_BYTES {
            return Err("invalid Copilot guest size or reserved marker".into());
        }
        let authority = PlayerAuthority::bind(sim, policy).map_err(|e| format!("Copilot authority: {e:?}"))?;
        let seat = u8::try_from(authority.source()).map_err(|_| "invalid local source")?;
        let mut pilot = Copilot::new(sim, policy).map_err(|e| format!("Copilot: {e:?}"))?;
        pilot.configure(Grant { allowed, forces: ForceScope::AllOwned, exclude_selected: true })
            .map_err(|e| format!("Copilot grant: {e:?}"))?;
        pilot.autoplay(true).map_err(|e| format!("Copilot enable: {e:?}"))?;
        let worker = spawn_controller(sim.session(), seat, usize::from(seat), config, Arc::from(bytes), 1, 0, None, 0)?;
        Ok(Self::with_controller(sim,worker,pilot,allowed,lease))
    }

    /// Explicit trusted native launch. Same player policy, snapshot, ingress,
    /// delegation and actual receiver as the Wasm player controller.
    pub fn start_external(sim:&Simulation,program:std::process::Command,config:Config,idle:Duration)
        ->Result<Self,String> {
        Self::start_external_profile(sim,program,config,idle,BridgeProfile::default())
    }

    pub fn start_external_profile(sim:&Simulation,program:std::process::Command,config:Config,idle:Duration,
        profile:BridgeProfile)->Result<Self,String> {
        profile.check(sim)?;
        if !session_allowed(sim.session()) || sim.replay_presentation_enabled() || sim.session().outcome_request().is_some() {
            return Err("External Bridge requires live offline skirmish".into());
        }
        let authority=PlayerAuthority::bind(sim,Policy::OfflineOnly).map_err(|e|format!("Bridge authority: {e:?}"))?;
        let house=usize::try_from(authority.source()).map_err(|_|"invalid local source")?;
        let allowed=Permissions::FORCES;
        let mut pilot=Copilot::new(sim,Policy::OfflineOnly).map_err(|e|format!("Bridge authority: {e:?}"))?;
        pilot.configure(Grant{allowed,forces:ForceScope::AllOwned,exclude_selected:true})
            .map_err(|e|format!("Bridge grant: {e:?}"))?;
        pilot.autoplay(true).map_err(|e|format!("Bridge grant: {e:?}"))?;
        let worker=super::external_bridge::spawn(sim.session(),house,config,program,idle,profile)?;
        let mut result=Self::with_controller(sim,worker,pilot,allowed,None);
        result.external_profile=Some(profile);
        log::warn!(target:"copilot","R26 host-approved Bridge profile: {}",profile.description());
        Ok(result)
    }

    fn with_controller(sim:&Simulation,worker:Controller,pilot:Copilot,allowed:Permissions,
        lease:Option<AuthorityLease>)->Self {
        Self { worker, pilot, selected: BTreeSet::new(), observation_floor: sim.session().binary_frame(),
            pending: None, applied: 0, refused: 0, indeterminate: 0, manual_barriers: 0, lease, network_stopping:false, allowed_ceiling:allowed, stale_grant_refused:0, ui_beacon:None, last_beacon_views:Vec::new(), external_profile:None }
    }

    pub fn stop(self) -> Retiring {
        let token = Retiring(Arc::clone(&self.worker.shared));
        drop(self); // Controller revokes its transport and unparks; no join.
        token
    }

    pub fn diagnostics(&self) -> PlayerDiagnostics {
        let c = &self.worker;
        PlayerDiagnostics {
            phase: match c.shared.phase.load(Ordering::Acquire) {
                STARTING => WorkerPhase::Starting, IDLE => WorkerPhase::Idle,
                THINKING => WorkerPhase::Thinking, CHECKPOINTED => WorkerPhase::Checkpointed,
                STOPPED => WorkerPhase::Stopped, _ => WorkerPhase::Faulted,
            },
            published: c.published, submitted: c.shared.submitted.load(Ordering::Relaxed),
            acknowledged: c.shared.acknowledged.load(Ordering::Relaxed), admitted: c.native_queued,
            applied: self.applied, refused: self.refused, indeterminate: self.indeterminate,
            manual_barriers: self.manual_barriers, callbacks: c.shared.callbacks.load(Ordering::Relaxed),
            controller_generation:c.generation,grant_generation:self.pilot.generation(),stale_grant_refused:self.stale_grant_refused,
        }
    }

    fn editable(&self,sim:&Simulation)->Result<(),String> {
        if self.network_stopping || self.worker.shared.phase.load(Ordering::Acquire)>=FAULTED
            || self.lease.as_ref().is_some_and(|lease|!lease.valid())
            || sim.replay_presentation_enabled() || sim.session().outcome_request().is_some() {
            return Err("Copilot no longer accepts player edits".into());
        }
        self.pilot.check_local(sim).map_err(|e|format!("Copilot authority: {e:?}"))
    }
    fn changed(&mut self) {
        // A fresh image can be published at the next owner safe point even
        // if the last image was captured in this binary frame. Its grant
        // generation, not the mutable current value, travels with proposals.
        self.worker.last_capture_attempt=None;
    }
    pub fn create_beacon(&mut self,sim:&Simulation,rules:&RuleSet,beacon:Beacon)->Result<u64,String> {
        self.editable(sim)?;
        let id=self.pilot.create_beacon(sim,rules,beacon).map_err(|e|format!("Beacon: {e:?}"))?;
        self.changed(); Ok(id)
    }
    pub fn update_beacon(&mut self,sim:&Simulation,rules:&RuleSet,id:u64,beacon:Beacon)->Result<(),String> {
        self.editable(sim)?;
        self.pilot.update_beacon(sim,rules,id,beacon).map_err(|e|format!("Beacon: {e:?}"))?;
        self.changed(); Ok(())
    }
    pub fn cancel_beacon(&mut self,sim:&Simulation,id:u64)->Result<(),String> {
        self.editable(sim)?;
        if !self.pilot.cancel_beacon(id) {return Err("Beacon unavailable".into());}
        self.changed(); Ok(())
    }
    pub fn beacon_views(&self,sim:&Simulation,rules:&RuleSet)->Result<Vec<BeaconView>,String> {
        self.editable(sim)?;
        self.pilot.beacon_views(sim,rules).map_err(|e|format!("Beacon: {e:?}"))
    }
    /// Explicit player action. Scope can only narrow the original ceiling.
    /// LAN still filters every native proposal to Move; no local mutation
    /// of the synchronized transport epoch, ticket or accepted native queue.
    pub fn delegate(&mut self,sim:&Simulation,scope:ForceScope,allowed:Permissions)->Result<(),String> {
        self.editable(sim)?;
        if !self.allowed_ceiling.contains(allowed) {
            return Err("Delegation exceeds the initial approved permissions".into());
        }
        if let ForceScope::Only(ids)=&scope {
            let authority=PlayerAuthority::bind(sim,if self.lease.is_some(){Policy::RoomApprovedPlayer}else{Policy::OfflineOnly})
                .map_err(|e|format!("Delegation: {e:?}"))?;
            if ids.is_empty() || ids.iter().any(|id|!authority.owns_actor(sim,*id)) {
                return Err("Delegate only currently owned units".into());
            }
            if !Permissions::FORCES.contains(allowed) {return Err("Unit scope delegates forces only".into());}
        }
        self.pilot.configure(Grant{allowed,forces:scope.clone(),exclude_selected:true}).map_err(|e|format!("Grant: {e:?}"))?;
        self.pilot.enable(allowed).map_err(|e|format!("Grant: {e:?}"))?;
        if allowed!=Permissions::NONE {self.pilot.regrant_manual(&scope);}
        self.changed();
        Ok(())
    }
    pub fn pause_delegation(&mut self,sim:&Simulation)->Result<(),String> {
        self.editable(sim)?;
        self.pilot.enable(Permissions::NONE).map_err(|e|format!("Grant: {e:?}"))?;
        self.changed(); Ok(())
    }
    pub fn delegate_all(&mut self,sim:&Simulation)->Result<(),String> {
        self.delegate(sim,ForceScope::AllOwned,self.allowed_ceiling)
    }

    pub fn edit_intent(&mut self,sim:&Simulation,rules:&RuleSet,edit:crate::sim::ext_modules::player_proxy::PlayerEdit)->Result<String,String> {
        use crate::sim::ext_modules::player_proxy::{PlayerEdit,BeaconKind,BeaconTarget};
        self.editable(sim)?;
        match edit {
            PlayerEdit::SetCell(x,y)=>{
                let beacon=Beacon{kind:BeaconKind::AssistProtect,target:BeaconTarget::Cell(x,y),
                    priority:self.ui_beacon.map_or(50,|(_,b)|b.priority)};
                let id=if let Some((id,_))=self.ui_beacon { self.update_beacon(sim,rules,id,beacon)?;id }
                    else { self.create_beacon(sim,rules,beacon)? };
                self.ui_beacon=Some((id,beacon)); Ok(format!("Beacon {id}: ({x},{y}), priority {}",beacon.priority))
            }
            PlayerEdit::CyclePriority=>{
                let (id,mut beacon)=self.ui_beacon.ok_or("No local beacon")?;
                beacon.priority=if beacon.priority>=100 {25}else{beacon.priority+25};
                self.update_beacon(sim,rules,id,beacon)?;
                self.ui_beacon=Some((id,beacon));Ok(format!("Beacon {id}: priority {}",beacon.priority))
            }
            PlayerEdit::Clear=>{
                let (id,_)=self.ui_beacon.ok_or("No local beacon")?;
                self.cancel_beacon(sim,id)?;
                self.ui_beacon=None;Ok("Beacon cleared".into())
            }
            PlayerEdit::Pause=>{self.pause_delegation(sim)?;Ok("Copilot delegation paused; manual control".into())}
            PlayerEdit::All=>{self.delegate_all(sim)?;Ok("Copilot: approved domains regranted; selected units still manual".into())}
            PlayerEdit::Only(ids)=>{self.delegate(sim,ForceScope::Only(ids),Permissions::FORCES)?;
                Ok("Copilot: selected owned units delegated; deselect to hand over".into())}
        }
    }

    /// Call after all ordinary local input, before taking due commands. Only
    /// one native event per frame, and only when the pre-existing queue is
    /// empty. This makes the offline receiver correlation unambiguous in the
    /// supported boundary; it is NOT an execution receipt protocol for LAN.
    pub fn before_frame(&mut self, sim: &mut Simulation, rules: &RuleSet,
        selected: BTreeSet<u64>, manual_busy: bool) -> Result<(), String> {
        if self.lease.is_some() || !session_allowed(sim.session()) || sim.replay_presentation_enabled() || sim.session().outcome_request().is_some() {
            return Err("Copilot session revoked".into());
        }
        self.before_inner(sim,rules,selected,manual_busy,None)
    }

    /// Only at a fresh owner frame, not while retained in a network wait.
    /// The native transport owns final frame stamps and receiver evidence.
    pub fn before_network_frame(&mut self,sim:&mut Simulation,rules:&RuleSet,
        selected:BTreeSet<u64>,manual_busy:bool,live:&mut LiveCommandSession)->Result<(),String> {
        if self.network_stopping { return Err("LAN Copilot retiring".into()); }
        let lease=self.lease.as_ref().ok_or("no LAN lease")?;
        if sim.session().game_mode()!=ScenarioGameMode::Lan || sim.replay_presentation_enabled()
            || sim.session().outcome_request().is_some() || !live.owns_automation_authority(lease) {
            return Err("LAN Copilot authority revoked".into());
        }
        if let Some(receipt)=live.take_automation_receipt() {
            let pending=self.pending.take().ok_or("unexpected LAN receipt")?;
            if pending.network_ticket!=Some(receipt.ticket) { return Err("LAN receipt ticket mismatch".into()); }
            let outcome=match receipt.result {
                Execution::Applied=>{ self.applied+=1; MailOutcome::Applied },
                Execution::Refused=>{ self.refused+=1; MailOutcome::Refused },
                Execution::Indeterminate=>{ self.indeterminate+=1; MailOutcome::Indeterminate },
            };
            log::info!(target:"copilot","LAN guest receipt {:?} guest_ticket={}",receipt,pending.ticket.sequence());
            self.worker.completions.push_back((pending.ticket,outcome));
        }
        self.before_inner(sim,rules,selected,manual_busy,Some(live))
    }

    /// Request irreversible retirement through the same reliable source
    /// stream. If the FIFO is full, stop proposing and retry this method.
    /// Caller must continue polling an already armed native event or abort.
    pub fn revoke_network(&mut self,live:&mut LiveCommandSession)->Result<bool,String> {
        self.network_stopping=true;
        let lease=self.lease.as_ref().ok_or("no LAN lease")?;
        match live.send_automation_revoke(lease) {
            Ok(done)=>Ok(done),
            Err(vera20k_net::net::live_commands::automation::AutomationError::Capacity)=>Ok(false),
            Err(e)=>Err(format!("LAN revoke: {e:?}")),
        }
    }

    fn before_inner(&mut self,sim:&mut Simulation,rules:&RuleSet,selected:BTreeSet<u64>,
        manual_busy:bool,mut live:Option<&mut LiveCommandSession>)->Result<(),String> {
        self.pilot.check_local(sim).map_err(|e| format!("Copilot authority: {e:?}"))?;
        if self.worker.shared.phase.load(Ordering::Acquire) >= FAULTED {
            let reason = self.worker.shared.failure.try_lock().ok().and_then(|r| r.clone());
            return Err(format!("Copilot worker stopped: {reason:?}"));
        }
        let frame = sim.session().binary_frame();
        // Entity intent may become hidden or gone without a UI edit.
        // Invalidate older callback observations before native admission.
        let current_views=self.pilot.beacon_views(sim,rules).map_err(|e|format!("Beacon: {e:?}"))?;
        if current_views!=self.last_beacon_views {
            self.pilot.advance_generation().map_err(|e|format!("Grant: {e:?}"))?;
            self.last_beacon_views=current_views;
            self.changed();
        }
        // What the player has queued: neither another house's orders nor the
        // Copilot's own one, which waits out the network delay in this queue.
        let mut pending = sim.pending_command_snapshot();
        pending.retain(|entry| self.pilot.own_order(entry));
        if let Some(own) = &self.pending
            && let Some(index) = pending.iter().position(|entry| own.command == entry.payload) {
            pending.remove(index);
        }
        let blocked = manual_busy || sim.session().input_locked() || selected != self.selected
            || !pending.is_empty();
        for entry in &pending {
            self.pilot.hold_manual_order(sim, entry).map_err(|e| format!("Copilot manual hold: {e:?}"))?;
        }
        if blocked {
            self.observation_floor = frame.saturating_add(1);
            self.manual_barriers += 1;
        }
        if manual_busy || selected != self.selected {
            self.pilot.advance_generation().map_err(|e|format!("Grant: {e:?}"))?;
        }
        self.pilot.selected(selected.clone()).map_err(|e| format!("Copilot selection: {e:?}"))?;
        self.selected = selected;
        let c = &mut self.worker;
        match c.inbox.try_advance_window(frame.saturating_sub(c.config.max_observation_lag).max(c.start_frame), frame) {
            Ok(()) => {}, Err(MailError::Busy) => return Ok(()), Err(e) => return Err(mail_fault(e)),
        }
        if !c.flush_completions()? { return Ok(()); }
        match c.inbox.try_seal() {
            Ok(batch) => c.sealed.extend(batch), Err(MailError::Busy) => return Ok(()), Err(e) => return Err(mail_fault(e)),
        }
        // Uncommitted/suspended frames are completed through finish_frame;
        // never admit a second event while correlation is outstanding.
        if self.pending.is_none() {
            while let Some((ticket, proposal)) = c.sealed.front().cloned() {
                match c.inbox.try_admit_sealed(ticket) {
                    Ok(()) => {}, Err(MailError::Busy) => break,
                    Err(MailError::StaleFrame) => {
                        c.sealed.pop_front(); c.completions.push_back((ticket, MailOutcome::Refused));
                        self.refused += 1; continue;
                    }
                    Err(e) => return Err(mail_fault(e)),
                }
                c.sealed.pop_front();
                let stale_grant=proposal.grant_generation!=self.pilot.generation();
                if stale_grant {
                    self.stale_grant_refused+=1;
                    log::debug!(target:"copilot","I6 stale grant observed={} current={} ticket={}",proposal.grant_generation,self.pilot.generation(),ticket.sequence());
                }
                let command = if stale_grant || blocked || proposal.observed_frame < self.observation_floor {
                    None
                } else {
                    // The checked table is shared with native module orders.
                    // Do not filter a foreign actor into a successful partial
                    // proposal. This first slice accepts exactly one command.
                    super::super::orders::check_order(sim.session(), rules, &proposal.order).ok()
                        .and_then(Result::ok).and_then(|checked| checked.commands(sim, rules))
                        .filter(|commands| commands.len() == 1).and_then(|mut commands| commands.pop())
                };
                let command=command.filter(|command| live.is_none() || matches!(command,crate::sim::command::Command::Move { .. }));
                let command=command.filter(|command|self.external_profile.is_none_or(|profile|
                    matches!(command,crate::sim::command::Command::Move { .. })
                    || (profile.stop() && matches!(command,crate::sim::command::Command::Stop { .. }))));
                let mut network_ticket=None;
                let issued = command.clone();
                let admission = match command {
                    Some(command) => match self.pilot.stage(proposal.grant_generation, proposal.observed_frame, command) {
                        Ok(_) => {
                            if let Some(live)=live.as_deref_mut() {
                                let lease=self.lease.as_ref().expect("network mode checked");
                                self.pilot.flush_with(sim,rules,|sim,record| {
                                    let ticket=live.arm_automation_move(lease,&sim.network_command_queues(),record)
                                        .map_err(|_|Refusal::Authority)?;
                                    let tick=sim.session().tick();
                                    if !sim.issue_local_command(crate::sim::command::CommandEnvelope::synchronized(record.clone(),tick)) {
                                        live.cancel_unqueued_automation(lease,&sim.network_command_queues(),ticket)
                                            .map_err(|_|Refusal::Authority)?;
                                        return Err(Refusal::Capacity);
                                    }
                                    network_ticket=Some(ticket);
                                    Ok(())
                                }).pop().map(|result|result.admission)
                            } else { self.pilot.flush(sim, rules).pop().map(|result| result.admission) }
                        },
                        Err(reason) => Some(Admission::Refused(reason)),
                    },
                    None => None,
                };
                match admission {
                    Some(Admission::Queued(record)) => {
                        c.native_queued += 1;
                        self.pending = Some(PendingNative { ticket, frame, record,
                            command: issued.expect("an admitted order"), matches: 0, applied: false, network_ticket });
                        break;
                    }
                    Some(Admission::Refused(reason)) => log::debug!(target: "copilot", "refused ticket={} frame={frame} reason={reason:?}", ticket.sequence()),
                    None => log::debug!(target: "copilot", "refused ticket={} frame={frame} stale/manual/unsupported", ticket.sequence()),
                }
                self.refused += 1;
                c.completions.push_back((ticket, MailOutcome::Refused));
            }
        }
        let _ = c.flush_completions()?;
        if blocked || frame < self.observation_floor { return Ok(()); }
        if c.last_capture_attempt.is_some_and(|prev| frame.saturating_sub(prev) < c.config.snapshot_interval) { return Ok(()); }
        c.last_capture_attempt = Some(frame);
        let mut image = match self.pilot.observe_with_intents(sim, rules) {
            Ok(image) => image,
            Err(ObservationFailure::Status(Status::Refused)) => { c.snapshot_refused += 1; return Ok(()); }
            Err(e) => return Err(format!("Copilot observation: {e:?}")),
        };
        if self.external_profile.is_some_and(|profile|profile.hidden_positions()) {
            SeatSnapshot::attach_bridge_extra(&mut image,sim).map_err(|e|format!("Bridge extra: {e:?}"))?;
        }
        match c.shared.latest.try_lock() {
            Ok(mut slot) => { if slot.replace(image).is_some() { c.replaced += 1; } c.published += 1; }
            Err(TryLockError::WouldBlock) => { c.publication_busy += 1; return Ok(()); }
            Err(TryLockError::Poisoned(_)) => return Err("Copilot snapshot mailbox poisoned".into()),
        }
        c.thread.unpark();
        Ok(())
    }

    /// Existing native Execute_DoList observer. Only an exact payload and
    /// sender at the admitted offline frame can count; changed destinations,
    /// absent callbacks or duplicate matches are explicitly indeterminate.
    pub fn observe_native(&mut self, sim: &Simulation, record: &CommandRecord, applied: bool) {
        if let Some(pending) = self.pending.as_mut() {
            if pending.network_ticket.is_none() && pending.frame == sim.session().binary_frame() && record.house_id() == pending.record.house_id()
                && record.opcode() == pending.record.opcode() && record.payload() == pending.record.payload() {
                pending.matches = pending.matches.saturating_add(1);
                pending.applied = applied;
            }
        }
    }

    pub fn finish_frame(&mut self, committed: bool) {
        if !committed || self.lease.is_some() { return; }
        if let Some(pending) = self.pending.take() {
            let outcome = match (pending.matches, pending.applied) {
                (1, true) => { self.applied += 1; MailOutcome::Applied }
                (1, false) => { self.refused += 1; MailOutcome::Refused }
                _ => { self.indeterminate += 1; MailOutcome::Indeterminate }
            };
            log::info!(target: "copilot", "native result frame={} ticket={} matches={} outcome={outcome:?}",
                pending.frame, pending.ticket.sequence(), pending.matches);
            self.worker.completions.push_back((pending.ticket, outcome));
        }
    }

    #[cfg(all(test, tests_sim_ext))]
    pub fn pause_for_test(&self, pause: bool) {
        self.worker.shared.pause.store(pause, Ordering::Release);
        self.worker.thread.unpark();
    }
}
