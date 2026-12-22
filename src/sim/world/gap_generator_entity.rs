//! The GameEntity methods of `world::gap_generator`.

use super::GameEntity;

impl GameEntity {
    /// The gap super-charge (`TechnoClass+0x268`), the flag GetSensorRange
    /// (`0x004566B0`) passes to [`ObjectType::building_sensor_range`].
    ///
    /// [`ObjectType::building_sensor_range`]: crate::rules::object_type::ObjectType::building_sensor_range
    pub fn gap_supercharged(&self) -> bool {
        self.building.gap_generator.supercharged()
    }
}
