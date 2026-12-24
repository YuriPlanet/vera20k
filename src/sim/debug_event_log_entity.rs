//! The GameEntity methods of `debug_event_log`.

use super::GameEntity;
use crate::sim::debug_event_log_state::DebugEventKind;
use crate::sim::debug_event_log_state::DebugEventLog;

impl GameEntity {
    pub fn debug_log(&self) -> Option<&DebugEventLog> {
        self.seldom.debug_log.as_ref()
    }

    pub fn set_debug_logging(&mut self, enabled: bool) {
        if enabled {
            self.seldom
                .debug_log
                .get_or_insert_with(DebugEventLog::default);
        } else {
            self.seldom.debug_log = None;
        }
    }

    pub fn push_debug_event(&mut self, tick: u32, event: impl FnOnce() -> DebugEventKind) {
        if let Some(log) = self.seldom.debug_log.as_mut() {
            log.push(tick, event());
        }
    }
}
