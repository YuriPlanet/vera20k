//! State that `game_entity::simple_deploy` owns.

use crate::sim::anim_class::AnimId;

/// The deployment attachment: the deploy animation a Unit retains
/// (`TechnoClass+0x130`) and its Jumpjet landing request (`+0x134`). The
/// Techno constructor clears both, and both survive independently of the
/// Unit's deploy bytes (`+0x6E0..+0x6E2`). Only this module's operations
/// write it: the animation is retained (`0x00739BDC`, `0x00739DC0`), expired
/// (`0x00710443..0x0071044E`, `0x0070794C`) and taken for UnInit
/// (`0x006F467F`); the landing is requested (`0x00739B2C`) and cleared by
/// the Jumpjet (`0x0054CA75`, `0x0054B46D`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeployAttachment {
    deploy_anim: Option<AnimId>,
    landing_for_deploy: bool,
}

impl DeployAttachment {
    /// The deploy keeps its constructed animation (`0x00739BDC`, `0x00739DC0`).
    pub fn retain_anim(&mut self, anim: AnimId) {
        self.deploy_anim = Some(anim);
    }

    /// The retained animation leaves.
    pub fn take_anim(&mut self) -> Option<AnimId> {
        self.deploy_anim.take()
    }

    /// The deploy's landing request (`0x00739B2C`), or its clear.
    pub fn request_landing(&mut self, requested: bool) {
        self.landing_for_deploy = requested;
    }

    /// `landing_for_deploy`.
    pub fn landing_for_deploy(&self) -> bool {
        self.landing_for_deploy
    }

    /// `deploy_anim`.
    pub fn deploy_anim(&self) -> Option<AnimId> {
        self.deploy_anim
    }
}

impl crate::util::sparse::SparseDefault for DeployAttachment {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<DeployAttachment> =
            std::sync::LazyLock::new(<DeployAttachment>::default);
        &DEFAULT
    }
}
