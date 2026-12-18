//! Drive and ship admission to the shared track cursor.

pub use vera20k_sim_tracks::sim::progress::TrackProgress;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackFamily {
    Drive,
    Ship,
}

impl TrackFamily {
    pub fn from_kind(kind: crate::rules::locomotor_type::LocomotorKind) -> Option<Self> {
        match kind {
            crate::rules::locomotor_type::LocomotorKind::Drive => Some(Self::Drive),
            crate::rules::locomotor_type::LocomotorKind::Ship => Some(Self::Ship),
            _ => None,
        }
    }
}

/// Owned admission handoff to track processing.
#[derive(Debug, Clone, Copy)]
pub struct TrackInvocation {
    pub entity_id: u64,
    pub family: TrackFamily,
    pub active_gate: bool,
    pub retry: bool,
}

pub fn invocation_budget(current_speed: i32, residual: i32, retry: bool) -> i32 {
    residual.wrapping_add(if retry { 0 } else { current_speed })
}

impl TrackInvocation {
    pub fn after_process_movement(entity_id: u64, family: TrackFamily) -> Self {
        Self {
            entity_id,
            family,
            active_gate: false,
            retry: false,
        }
    }
}
