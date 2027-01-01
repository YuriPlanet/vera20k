// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! What the network transport (`vera20k-net`) asks of the world's command
//! queues while it exchanges a frame: the frame's values, the pass it ends
//! with, its fatal interruptions and queue errors, and the queues themselves
//! as [`NetworkQueues`]. Kept in `vera20k-sim-command` so the transport does
//! not depend on the simulation world or runtime, whose `NetworkCommandQueues`
//! implements the trait.

use crate::sim::command::CommandRecord;
use crate::sim::command_queue::NetworkCommandTiming;

/// The immutable post-Logic values of the frame being exchanged. A resumed
/// wait uses these same values without another Logic or checksum pass.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct NetworkQueueContext {
    pub frame: u32,
    pub checksum: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkQueuePass {
    Dispatch,
    /// Protocol2 off-cadence, and frame zero after its initial send: MainTick
    /// commits but neither ExecuteDoList nor its retirement runs.
    SkipDispatch,
    /// Keep this post-Logic frame suspended while transport/UI service runs.
    Waiting,
}

/// Fatal Wait_For_Players return paths handled by its caller before MainTick
/// resumes the same frame tail (6480A7..648209). These are distinct from a
/// checksum mismatch during the later ExecuteDoList call.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, thiserror::Error,
)]
pub enum NetworkInterruption {
    #[error("network scenario initialization differs")]
    ScenariosDiffer,
    #[error("synchronized network event queue is full")]
    QueueFull,
    #[error("network connection stopped responding")]
    ConnectionFailed,
    /// VERA relay adaptation: the relay sent a record this build cannot read.
    #[error("this online match needs a newer VERA20k")]
    NewerClientRequired,
    /// VERA relay adaptation: the relay refused this game's start because it
    /// differs from the start another player's game already offered.
    #[error("this game's match start differs from another player's")]
    StartMismatch,
    /// VERA relay adaptation: the relay closed the match before it started,
    /// which a player leaving does.
    #[error("another player left before the match started")]
    StartCancelled,
    #[error("the game servers lost contact with each other")]
    FederationLost,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NetworkQueueError {
    #[error("local event {index} has no native record")]
    UnencodedLocalEvent { index: usize },
    #[error(
        "packet consumed {count} local events, beyond the admitted mirror allowance {allowance}"
    )]
    MirrorCapacity { count: usize, allowance: usize },
    #[error("packet mirror {index} does not preserve its local event payload")]
    ChangedLocalEvent { index: usize },
}

/// One temporary borrow of the world's authoritative command queues, as the
/// network transport sees it: it inspects a prefix and commits its encoder's
/// result, but cannot keep or replace either queue. The simulation runtime's
/// `NetworkCommandQueues` is the one implementation; its inherent methods
/// document each step against the native transport.
pub trait NetworkQueues {
    /// Local events waiting in OutList.
    fn local_len(&self) -> usize;
    /// The timing record's MaxAhead, once timing is installed.
    fn max_ahead_frames(&self) -> Option<i32>;
    /// The installed network timing, if any.
    fn timing(&self) -> Option<&NetworkCommandTiming>;
    /// The canonical publisher of EVENT_TIMING.
    fn timing_host_house(&self) -> Option<i8>;
    /// The scenario's game speed.
    fn game_speed(&self) -> i32;
    /// Whether the scenario plays with fog of war.
    fn fog_of_war(&self) -> bool;
    /// Append a timing record to OutList; false when it is full.
    fn issue_timing_record(&mut self, record: CommandRecord) -> bool;
    /// Synchronized events waiting in DoList.
    fn synchronized_len(&self) -> usize;
    /// How many local events one packet may mirror.
    fn mirror_allowance(&self) -> usize;
    /// The prefix of OutList the native encoder may attempt.
    fn local_records(&self) -> Result<Vec<&CommandRecord>, NetworkQueueError>;
    /// The unreserved suffix of OutList after an in-flight prefix.
    fn local_records_after<'r>(
        &self,
        reserved: impl IntoIterator<Item = &'r CommandRecord>,
    ) -> Result<Vec<&CommandRecord>, NetworkQueueError>;
    /// Retire the records a packet serialized, mirroring them locally.
    fn commit_local_mirrors(&mut self, mirrors: &[CommandRecord]) -> Result<(), NetworkQueueError>;
    /// Retire an acknowledged sequenced submission from OutList.
    fn commit_local_submission(
        &mut self,
        records: &[CommandRecord],
    ) -> Result<(), NetworkQueueError>;
    /// Admit one received event to DoList; false when it is full.
    fn admit_received(&mut self, record: CommandRecord) -> bool;
}
