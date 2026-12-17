//! State that `debug_event_log` owns.

use std::collections::VecDeque;
use std::fmt;

#[derive(Clone, Debug, Default)]
pub struct DebugEventLog {
    events: VecDeque<DebugEvent>,
}

#[derive(Clone, Debug)]
pub struct DebugEvent {
    pub tick: u32,
    pub kind: DebugEventKind,
}

/// Events report observed transitions, not guessed pathfinding causes.
#[derive(Clone, Debug)]
pub enum DebugEventKind {
    MissionChange {
        from: i32,
        to: i32,
    },
    MovementChange {
        moving: bool,
        blocked: bool,
    },
    DestinationChange {
        destination: Option<crate::sim::components::NavTargetRef>,
    },
    MinerStateChange {
        from: u32,
        to: u32,
    },
    LocomotorChange {
        from: Option<crate::rules::locomotor_type::LocomotorKind>,
        to: Option<crate::rules::locomotor_type::LocomotorKind>,
    },
    TeleportPhase {
        phase: Option<crate::sim::movement::TeleportPhase>,
    },
    SpecialMovementStart {
        kind: &'static str,
    },
    SpecialMovementEnd {
        kind: &'static str,
    },
}

impl fmt::Display for DebugEventKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissionChange { from, to } => write!(f, "Mission {from} → {to}"),
            Self::MovementChange { moving, blocked } => {
                write!(f, "Moving: {moving}; path blocked: {blocked}")
            }
            Self::DestinationChange { destination } => write!(f, "Destination: {destination:?}"),
            Self::MinerStateChange { from, to } => write!(f, "Harvester state {from} → {to}"),
            Self::LocomotorChange { from, to } => write!(f, "Locomotor {from:?} → {to:?}"),
            Self::TeleportPhase { phase } => write!(f, "Teleport phase: {phase:?}"),
            Self::SpecialMovementStart { kind } => write!(f, "{kind} started"),
            Self::SpecialMovementEnd { kind } => write!(f, "{kind} finished"),
        }
    }
}

impl DebugEventLog {
    pub fn events(&self) -> &VecDeque<DebugEvent> {
        &self.events
    }

    pub fn push(&mut self, tick: u32, kind: DebugEventKind) {
        if self.events.len() == DEBUG_EVENT_LOG_CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back(DebugEvent { tick, kind });
    }
}

pub const DEBUG_EVENT_LOG_CAPACITY: usize = 64;
