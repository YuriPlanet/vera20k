//! The GameEntity methods of `game_entity::foot_air`.

use super::GameEntity;
use crate::sim::game_entity::foot_air_state::FootAirState;
use crate::sim::game_entity::foot_air_state::NATIVE_NULL_CELL;

impl GameEntity {
    pub fn foot_air_mut(&mut self) -> &mut FootAirState {
        let stable_id = self.stable_id;
        self.attachments_mut()
            .foot_air
            .get_or_insert_with(|| Box::new(FootAirState::new(stable_id)))
    }

    /// Native Foot+560, written by the tracker callback41C160.
    pub fn air_tracker_cell(&self) -> (i16, i16) {
        self.attachments
            .as_ref()
            .and_then(|a| a.foot_air.as_deref())
            .map_or(NATIVE_NULL_CELL, |air| air.air_tracker_cell())
    }

    /// Native Foot+564, retained by the concrete Cell-slot notification4E00B0.
    pub fn air_slot_cell(&self) -> (i16, i16) {
        self.attachments
            .as_ref()
            .and_then(|a| a.foot_air.as_deref())
            .map_or(NATIVE_NULL_CELL, |air| air.air_slot_cell())
    }

    pub fn air_spatial_bucket(&self) -> Option<u16> {
        self.attachments
            .as_ref()
            .and_then(|a| a.foot_air.as_deref())
            .and_then(|air| air.air_spatial_bucket())
    }

    pub fn air_spatial_enter_order(&self) -> u64 {
        self.attachments
            .as_ref()
            .and_then(|a| a.foot_air.as_deref())
            .map_or(self.stable_id, |air| air.air_spatial_enter_order())
    }

    /// The bucket and enter order write, made only by
    /// [`EntityStore::set_air_membership`](crate::sim::entity_store::EntityStore::set_air_membership).
    pub fn set_air_membership_from_store(
        &mut self,
        bucket: Option<u16>,
        enter_order: u64,
        _: crate::sim::entity_store::AirMembershipAuthority,
    ) {
        if self
            .attachments
            .as_ref()
            .is_none_or(|a| a.foot_air.is_none())
            && bucket.is_none()
            && enter_order == self.stable_id
        {
            return;
        }
        self.foot_air_mut().track_airborne(bucket, enter_order);
    }

    /// Owner virtual+2F8 receiver41C160. Add, Remove and Update share this
    /// one retained+560 write; slot notification4E00B0 owns a different Cell.
    pub fn retain_air_tracker_cell(&mut self, cell: (i16, i16)) {
        if self
            .attachments
            .as_ref()
            .is_none_or(|a| a.foot_air.is_none())
            && cell == NATIVE_NULL_CELL
        {
            return;
        }
        self.foot_air_mut().retain_tracker_cell(cell);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_air_spatial_membership_for_test(
        mut self,
        bucket: Option<u16>,
        enter_order: u64,
    ) -> Self {
        self.foot_air_mut().track_airborne(bucket, enter_order);
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_air_tracker_cell_for_test(mut self, cell: (i16, i16)) -> Self {
        self.foot_air_mut().retain_tracker_cell(cell);
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_air_slot_cell_for_test(mut self, cell: (i16, i16)) -> Self {
        self.foot_air_mut().occupy_air_slot(cell);
        self
    }
}
