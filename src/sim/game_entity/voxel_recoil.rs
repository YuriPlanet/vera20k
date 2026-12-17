//! One owner for Techno's turret/barrel recoil (+3D8/+3F8), copied from type
//! controls by InitManagers6F4277..6F42E3, armed after successful FireAt6FF0B7,
//! and advanced before ChargeTurret by Techno AI6FA4D1..6FA4FB.
//!
//! Recoil changes drawing only: no RNG, clock timer, detach, targeting or shot
//! coordinate consumer. It is saved for visual continuity and excluded from
//! simulation hashes, as is the neighboring turret animation frame. Use f32
//! presentation arithmetic; stock 8/3 travel differs from native x87 chop by
//! at most 0.00002 model units in the pinned histories (recoil.json). State and
//! countdown transitions match exactly. No gameplay math reads these values.
use super::GameEntity;
use crate::rules::recoil::RecoilConfig;

use vera20k_sim_world::sim::game_entity::voxel_recoil_state::Recoil;
pub(super) use vera20k_sim_world::sim::game_entity::voxel_recoil_state::VoxelRecoil;

impl GameEntity {
    pub(crate) fn initialize_voxel_recoil(&mut self, config: RecoilConfig) {
        if !config.enabled() && self.attachments.is_none() {
            return;
        }
        self.attachments_mut().voxel_recoil = config
            .enabled()
            .then(|| Box::new(VoxelRecoil::new(config.controls().map(Recoil::new))));
    }

    pub(crate) fn fire_voxel_recoil(&mut self, has_turret: bool) {
        if has_turret
            && let Some(recoil) = self
                .attachments
                .as_mut()
                .and_then(|a| a.voxel_recoil.as_mut())
        {
            recoil.fire();
        }
    }

    /// Phobos `UnitExt::RecordRecoilData` (`Ext/Unit/Body.cpp:423-460`):
    /// a Unit's shot zeroes both parts' travel before arming them. The
    /// native arm preserves displacement; this helper is the Phobos arm.
    pub(crate) fn record_phobos_voxel_recoil(&mut self, has_turret: bool) {
        if has_turret
            && let Some(recoil) = self
                .attachments
                .as_mut()
                .and_then(|a| a.voxel_recoil.as_mut())
        {
            recoil.record_phobos();
        }
    }

    /// Whether [`Self::update_voxel_recoil`] moves a part: one is recoiling.
    /// A part at rest (state 0) keeps its values.
    pub(crate) fn voxel_recoil_moves(&self) -> bool {
        self.attachments
            .as_ref()
            .and_then(|a| a.voxel_recoil.as_ref())
            .is_some_and(|recoil| recoil.parts().iter().any(Recoil::is_moving))
    }

    pub(crate) fn update_voxel_recoil(&mut self) {
        if let Some(recoil) = self
            .attachments
            .as_mut()
            .and_then(|a| a.voxel_recoil.as_mut())
        {
            recoil.update();
        }
    }

    /// Immutable drawing inputs: turret/barrel displacement and cache bypass.
    pub fn voxel_recoil(&self) -> ([f32; 2], bool) {
        self.attachments
            .as_ref()
            .and_then(|a| a.voxel_recoil.as_ref())
            .map_or(([0.0; 2], false), |recoil| {
                (
                    recoil.parts().each_ref().map(Recoil::travel),
                    recoil.parts().iter().any(Recoil::is_moving),
                )
            })
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "voxel_recoil_tests.rs"]
mod tests;
