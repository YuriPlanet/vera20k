//! The world's stored command representation. Native headers remain bytes;
//! semantic commands are retained only until their native producer is ported.

use crate::sim::command::{Command, CommandEnvelope, CommandRecord};
use crate::sim::command_queue::LocalCommandEvent;
use crate::sim::command_queue::{DoListEvent, SemanticEventHeader};
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::command_schedule::command_dispatch_mode;
use crate::sim::world::world_commands::decode_native_command_record;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum QueuedCommand {
    Native {
        record: CommandRecord,
        /// Original Rust issue ordinal for diagnostic views only. The native
        /// Event+3 frame, never this value, decides dispatch and retirement.
        diagnostic_issue_tick: u64,
        /// Process-local evidence only. Never part of EventClass or a save.
        #[serde(skip)]
        trace_ticket: u64,
    },
    Semantic {
        envelope: CommandEnvelope,
        processed: bool,
    },
    /// Offline spatial command only. The expected product is gameplay
    /// admission metadata, not the diagnostic Deploy ticket. Keep it in
    /// the queued entry until the actual native receiver.
    GuardedPlace {
        record: CommandRecord,
        diagnostic_issue_tick: u64,
        expected_product: u64,
    },
}

// A diagnostic ticket must not change queue equality, replay or save state.
impl PartialEq for QueuedCommand {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Native { record: a, diagnostic_issue_tick: at, .. },
             Self::Native { record: b, diagnostic_issue_tick: bt, .. }) => a == b && at == bt,
            (Self::Semantic { envelope: a, processed: ap },
             Self::Semantic { envelope: b, processed: bp }) => a == b && ap == bp,
            (Self::GuardedPlace { record: a, diagnostic_issue_tick: at, expected_product: ap },
             Self::GuardedPlace { record: b, diagnostic_issue_tick: bt, expected_product: bp }) =>
                a == b && at == bt && ap == bp,
            _ => false,
        }
    }
}
impl Eq for QueuedCommand {}

impl QueuedCommand {
    pub(super) fn trace_ticket(&self) -> u64 {
        match self {
            Self::Native { trace_ticket, .. } => *trace_ticket,
            _ => 0,
        }
    }

    pub(super) fn guarded_place_product(&self) -> Option<u64> {
        match self {
            Self::GuardedPlace { expected_product, .. } => Some(*expected_product),
            _ => None,
        }
    }

    /// Unwrap the compatibility carrier before inspecting its outer owner or
    /// tick. They must never replace any part of the native EventClass header.
    pub(super) fn from_envelope(envelope: CommandEnvelope) -> Self {
        match envelope {
            CommandEnvelope {
                execute_tick,
                payload: Command::SynchronizedRecord { record },
                ..
            } => Self::Native {
                record,
                diagnostic_issue_tick: execute_tick,
                trace_ticket: 0,
            },
            envelope => Self::Semantic {
                envelope,
                processed: false,
            },
        }
    }

    pub(super) fn semantic(&self) -> Option<&CommandEnvelope> {
        match self {
            Self::Semantic { envelope, .. } => Some(envelope),
            Self::Native { .. } | Self::GuardedPlace { .. } => None,
        }
    }

    pub(super) fn record(&self) -> Option<&CommandRecord> {
        match self {
            Self::Native { record, .. } | Self::GuardedPlace { record, .. } => Some(record),
            Self::Semantic { .. } => None,
        }
    }

    pub(super) fn record_mut(&mut self) -> Option<&mut CommandRecord> {
        match self {
            Self::Native { record, .. } | Self::GuardedPlace { record, .. } => Some(record),
            Self::Semantic { .. } => None,
        }
    }

    /// Lossless replay transport, including unknown opcodes, future frames,
    /// invalid actors and opaque flags. GuardedPlace's raw envelope is for
    /// diagnostics only: the admission owner excludes it from legacy replay
    /// recording, whose format cannot carry the guard.
    pub(super) fn replay_envelope(&self) -> CommandEnvelope {
        match self {
            Self::Native {
                record,
                diagnostic_issue_tick,
                ..
            } | Self::GuardedPlace { record, diagnostic_issue_tick, .. } => CommandEnvelope::synchronized(record.clone(), *diagnostic_issue_tick),
            Self::Semantic { envelope, .. } => envelope.clone(),
        }
    }

    pub(super) fn diagnostic_envelope(
        &self,
        entities: &EntityStore,
        session: &ScenarioSession,
        houses: &Houses,
    ) -> CommandEnvelope {
        match self {
            Self::Native {
                record,
                diagnostic_issue_tick,
                ..
            } | Self::GuardedPlace { record, diagnostic_issue_tick, .. } => decode_native_command_record(
                entities,
                session,
                houses,
                record,
                *diagnostic_issue_tick,
            )
            .unwrap_or_else(|| self.replay_envelope()),
            Self::Semantic { envelope, .. } => envelope.clone(),
        }
    }

    /// Project a due gameplay command without replacing its saved metadata.
    /// Execute_DoList64C563/64C579 reads the signed native frame before the
    /// network late-event gate; the carrier's diagnostic ordinal is unrelated.
    pub(super) fn projected_envelope(
        &self,
        entities: &EntityStore,
        session: &ScenarioSession,
        houses: &Houses,
    ) -> Option<CommandEnvelope> {
        if self.is_processed() {
            return None;
        }
        let execute_tick = session.tick().saturating_add(1);
        match self {
            Self::Native { record, .. } | Self::GuardedPlace { record, .. } => {
                let native_frame = session.binary_frame() as i32;
                if record.frame_stamp() > native_frame
                    || (record.frame_stamp() < native_frame
                        && command_dispatch_mode(session).skips_late(Some(record.opcode())))
                {
                    return None;
                }
                decode_native_command_record(entities, session, houses, record, execute_tick)
            }
            Self::Semantic { envelope, .. } => {
                (envelope.execute_tick <= execute_tick).then(|| envelope.clone())
            }
        }
    }
}

impl LocalCommandEvent for QueuedCommand {
    fn consumes_native_outlist_slot(&self) -> bool {
        match self {
            Self::Native { .. } | Self::GuardedPlace { .. } => true,
            Self::Semantic { envelope, .. } => envelope.consumes_native_outlist_slot(),
        }
    }
}

impl DoListEvent for QueuedCommand {
    fn native_record(&self) -> Option<&CommandRecord> {
        self.record()
    }

    fn native_record_mut(&mut self) -> Option<&mut CommandRecord> {
        self.record_mut()
    }

    fn semantic_header(&self) -> Option<SemanticEventHeader> {
        let envelope = self.semantic()?;
        let opcode = match &envelope.payload {
            Command::PlanningRecord { record } => Some(record.opcode()),
            Command::OpenOptions => Some(crate::sim::command::OPTIONS_OPCODE),
            command if command.megamission_actor().is_some() => {
                Some(crate::sim::command::MEGAMISSION_OPCODE)
            }
            _ => None,
        };
        Some(SemanticEventHeader {
            owner: envelope.owner,
            execute_tick: envelope.execute_tick,
            opcode,
        })
    }

    fn consumes_native_dolist_slot(&self) -> bool {
        self.consumes_native_outlist_slot()
    }

    fn is_processed(&self) -> bool {
        match self {
            Self::Native { record, .. } | Self::GuardedPlace { record, .. } => record.is_processed(),
            Self::Semantic { processed, .. } => *processed,
        }
    }

    fn mark_processed(&mut self) {
        match self {
            Self::Native { record, .. } | Self::GuardedPlace { record, .. } => record.mark_processed(),
            Self::Semantic { processed, .. } => *processed = true,
        }
    }

    fn clear_processed(&mut self) {
        match self {
            Self::Native { record, .. } | Self::GuardedPlace { record, .. } => record.clear_processed(),
            Self::Semantic { processed, .. } => *processed = false,
        }
    }
}
