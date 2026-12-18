//! The GameEntity methods of `tesla_charging`.

use super::GameEntity;

impl GameEntity {
    /// Whether this object is charging a coil ([`TeslaCharger::is_active`]).
    pub fn tesla_charger_active(&self) -> bool {
        self.seldom.tesla_charger.is_active()
    }
}
