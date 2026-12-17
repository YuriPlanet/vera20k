//! Bounded selected-object history, adapted from @1372704087's PR #2083.
//! Only selected objects (at most32) are enrolled. No clocks are read and no
//! event is constructed while logging is off. This is not gameplay state.

use std::collections::VecDeque;
use std::fmt;

pub use vera20k_sim_world::sim::debug_event_log_state::DEBUG_EVENT_LOG_CAPACITY;
pub use vera20k_sim_world::sim::debug_event_log_state::{
    DebugEvent, DebugEventKind, DebugEventLog,
};

pub const DEBUG_EVENT_TEXT_BYTES: usize = 512;
pub const DEBUG_EVENT_ENTITY_LIMIT: usize = 32;

impl crate::sim::game_entity::GameEntity {
    pub fn debug_log(&self) -> Option<&DebugEventLog> {
        self.seldom.debug_log.as_ref()
    }

    pub(crate) fn set_debug_logging(&mut self, enabled: bool) {
        if enabled {
            self.seldom
                .debug_log
                .get_or_insert_with(DebugEventLog::default);
        } else {
            self.seldom.debug_log = None;
        }
    }

    pub(crate) fn push_debug_event(&mut self, tick: u32, event: impl FnOnce() -> DebugEventKind) {
        if let Some(log) = self.seldom.debug_log.as_mut() {
            log.push(tick, event());
        }
    }
}

/// Cheap value-only observation around the production object turn. It is
/// created only for an enrolled object and owns no names, paths, or clocks.
#[derive(Clone, Copy)]
pub(crate) struct DebugObservation {
    mission: i32,
    handler: u32,
    miner: bool,
    moving: bool,
    blocked: bool,
    destination: Option<crate::sim::components::NavTargetRef>,
    locomotor: Option<crate::rules::locomotor_type::LocomotorKind>,
    falling: bool,
    teleport: Option<crate::sim::movement::teleport_movement::TeleportPhase>,
}

impl DebugObservation {
    pub(crate) fn capture(
        entity: &crate::sim::game_entity::GameEntity,
        mission: crate::sim::mission::MissionCom,
        has_miner: bool,
    ) -> Option<Self> {
        entity.seldom.debug_log.as_ref()?;
        Some(Self {
            mission: mission.effective().raw(),
            handler: mission.handler_state(),
            miner: has_miner,
            moving: crate::sim::movement::motion_query::is_moving(entity) == Some(true),
            blocked: entity.navigation.path_runtime().path_blocked(),
            destination: entity.navigation.nav_com(),
            locomotor: entity.locomotor.as_ref().map(|l| l.active_kind()),
            falling: entity.is_falling_down(),
            teleport: entity
                .locomotor
                .as_ref()
                .and_then(|l| l.teleport_runtime())
                .and_then(|t| t.warp())
                .map(|t| t.phase()),
        })
    }

    pub(crate) fn record(
        self,
        entity: &mut crate::sim::game_entity::GameEntity,
        mission: crate::sim::mission::MissionCom,
        tick: u32,
        has_miner: bool,
    ) {
        let Some(after) = Self::capture(entity, mission, has_miner) else {
            return;
        };
        if self.mission != after.mission {
            entity.push_debug_event(tick, || DebugEventKind::MissionChange {
                from: self.mission,
                to: after.mission,
            });
        }
        if self.miner && after.miner && self.handler != after.handler {
            entity.push_debug_event(tick, || DebugEventKind::MinerStateChange {
                from: self.handler,
                to: after.handler,
            });
        }
        if self.moving != after.moving || self.blocked != after.blocked {
            entity.push_debug_event(tick, || DebugEventKind::MovementChange {
                moving: after.moving,
                blocked: after.blocked,
            });
        }
        if self.destination != after.destination {
            entity.push_debug_event(tick, || DebugEventKind::DestinationChange {
                destination: after.destination,
            });
        }
        if self.locomotor != after.locomotor {
            entity.push_debug_event(tick, || DebugEventKind::LocomotorChange {
                from: self.locomotor,
                to: after.locomotor,
            });
        }
        if self.teleport != after.teleport {
            entity.push_debug_event(tick, || DebugEventKind::TeleportPhase {
                phase: after.teleport,
            });
        }
        if self.falling != after.falling {
            entity.push_debug_event(tick, || {
                if after.falling {
                    DebugEventKind::SpecialMovementStart { kind: "Fall" }
                } else {
                    DebugEventKind::SpecialMovementEnd { kind: "Fall" }
                }
            });
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    #[test]
    fn ring_evicts_oldest_and_disabled_hook_does_not_build_event() {
        let mut entity = crate::sim::game_entity::GameEntity::test_default(1, "E1", "Allies", 2, 2);
        entity.push_debug_event(0, || panic!("disabled hook constructed an event"));
        entity.set_debug_logging(true);
        for tick in 0..100 {
            entity.push_debug_event(tick, || DebugEventKind::MissionChange { from: 0, to: 1 });
        }
        let log = entity.debug_log().unwrap();
        assert_eq!(log.events().len(), DEBUG_EVENT_LOG_CAPACITY);
        assert_eq!(log.events().front().unwrap().tick, 36);
        assert!(
            log.events()
                .iter()
                .all(|event| event.kind.to_string().len() <= DEBUG_EVENT_TEXT_BYTES)
        );
        entity.set_debug_logging(false);
        assert!(entity.debug_log().is_none());
    }
}
