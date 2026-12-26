//! Owner-side offline player Worker. Reuses the detached Bot Wasm host, not
//! its bot claims, slot, saved state or native module-order receiver.
use super::*;
use crate::sim::command::CommandRecord;
use crate::sim::ext_modules::player_proxy::{Admission, Copilot, ForceScope, Grant, Permissions, PlayerAuthority, Policy, ObservationFailure};
use std::collections::BTreeSet;

struct PendingNative {
    ticket: MailTicket,
    frame: u32,
    record: CommandRecord,
    matches: u32,
    applied: bool,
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
}

impl PlayerWorker {
    pub fn start(sim: &Simulation, bytes: &[u8], allowed: Permissions, config: Config) -> Result<Self, String> {
        if !session_allowed(sim.session()) || sim.replay_presentation_enabled() || sim.session().outcome_request().is_some() {
            return Err("Copilot requires a live offline skirmish".into());
        }
        if allowed == Permissions::NONE { return Err("Copilot needs explicit delegation".into()); }
        validate_config(config)?;
        if bytes.is_empty() || bytes == ASYNC_SLOT_MARKER || bytes.len() > crate::map::ext_module_pack::MAX_MODULE_BYTES {
            return Err("invalid Copilot guest size or reserved marker".into());
        }
        let authority = PlayerAuthority::bind(sim, Policy::OfflineOnly).map_err(|e| format!("Copilot authority: {e:?}"))?;
        let seat = u8::try_from(authority.source()).map_err(|_| "invalid local source")?;
        let mut pilot = Copilot::new(sim, Policy::OfflineOnly).map_err(|e| format!("Copilot: {e:?}"))?;
        pilot.configure(Grant { allowed, forces: ForceScope::AllOwned, exclude_selected: true })
            .map_err(|e| format!("Copilot grant: {e:?}"))?;
        pilot.autoplay(true).map_err(|e| format!("Copilot enable: {e:?}"))?;
        let worker = spawn_controller(sim.session(), seat, usize::from(seat), config, Arc::from(bytes), 1, 0, None, 0)?;
        Ok(Self { worker, pilot, selected: BTreeSet::new(), observation_floor: sim.session().binary_frame(),
            pending: None, applied: 0, refused: 0, indeterminate: 0, manual_barriers: 0 })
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
        }
    }

    /// Call after all ordinary local input, before taking due commands. Only
    /// one native event per frame, and only when the pre-existing queue is
    /// empty. This makes the offline receiver correlation unambiguous in the
    /// supported boundary; it is NOT an execution receipt protocol for LAN.
    pub fn before_frame(&mut self, sim: &mut Simulation, rules: &RuleSet,
        selected: BTreeSet<u64>, manual_busy: bool) -> Result<(), String> {
        if !session_allowed(sim.session()) || sim.replay_presentation_enabled() || sim.session().outcome_request().is_some() {
            return Err("Copilot session revoked".into());
        }
        self.pilot.check_local(sim).map_err(|e| format!("Copilot authority: {e:?}"))?;
        if self.worker.shared.phase.load(Ordering::Acquire) >= FAULTED {
            let reason = self.worker.shared.failure.try_lock().ok().and_then(|r| r.clone());
            return Err(format!("Copilot worker stopped: {reason:?}"));
        }
        let frame = sim.session().binary_frame();
        let pending = sim.pending_command_snapshot();
        let blocked = manual_busy || sim.session().input_locked() || selected != self.selected
            || sim.pending_local_command_count() != 0 || !pending.is_empty();
        if self.pending.is_none() {
            for entry in &pending {
                self.pilot.hold_manual_order(entry).map_err(|e| format!("Copilot manual hold: {e:?}"))?;
            }
        }
        if blocked {
            self.observation_floor = frame.saturating_add(1);
            self.manual_barriers += 1;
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
                let command = if blocked || proposal.observed_frame < self.observation_floor {
                    None
                } else {
                    // The checked table is shared with native module orders.
                    // Do not filter a foreign actor into a successful partial
                    // proposal. This first slice accepts exactly one command.
                    super::super::orders::check_order(sim.session(), rules, &proposal.order).ok()
                        .and_then(Result::ok).and_then(|checked| checked.commands(sim, rules))
                        .filter(|commands| commands.len() == 1).and_then(|mut commands| commands.pop())
                };
                let admission = match command {
                    Some(command) => match self.pilot.stage(self.pilot.generation(), proposal.observed_frame, command) {
                        Ok(_) => self.pilot.flush(sim, rules).pop().map(|result| result.admission),
                        Err(reason) => Some(Admission::Refused(reason)),
                    },
                    None => None,
                };
                match admission {
                    Some(Admission::Queued(record)) => {
                        c.native_queued += 1;
                        self.pending = Some(PendingNative { ticket, frame, record, matches: 0, applied: false });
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
        let image = match self.pilot.observe(sim, rules) {
            Ok(image) => image,
            Err(ObservationFailure::Status(Status::Refused)) => { c.snapshot_refused += 1; return Ok(()); }
            Err(e) => return Err(format!("Copilot observation: {e:?}")),
        };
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
            if pending.frame == sim.session().binary_frame() && record.house_id() == pending.record.house_id()
                && record.opcode() == pending.record.opcode() && record.payload() == pending.record.payload() {
                pending.matches = pending.matches.saturating_add(1);
                pending.applied = applied;
            }
        }
    }

    pub fn finish_frame(&mut self, committed: bool) {
        if !committed { return; }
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
