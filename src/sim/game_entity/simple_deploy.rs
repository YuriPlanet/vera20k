//! Techno deployment attachment and Unit state access. Native identities and
//! executable controls: tools/spatial_oracle/unit_simple_deploy.{py,json,md}.

use super::GameEntity;
use crate::sim::anim_class::AnimId;
use std::hash::{Hash, Hasher};

pub(crate) use vera20k_sim_world::sim::game_entity::simple_deploy_state::DeployAttachment;

impl GameEntity {
    /// Unit746DB0: either transition byte, independent of deployed6E0.
    pub fn unit_deploying(&self) -> bool {
        self.mission_leaf.as_unit().is_some_and(|leaf| {
            leaf.deploy_begin_active() != 0 || leaf.deploy_reverse_active() != 0
        })
    }

    pub fn deploy_anim(&self) -> Option<AnimId> {
        self.seldom.deploy_attachment.deploy_anim()
    }

    ///739BDC/739DC0 retain the constructed Anim until pointer expiry.
    pub(crate) fn retain_deploy_anim(&mut self, anim: AnimId) {
        self.seldom.deploy_attachment.retain_anim(anim);
    }

    /// App-side presentation tests cannot reach the core-private retention
    /// writer; this keeps the same single owner without widening production
    /// visibility.
    #[cfg(any(test, feature = "test-support"))]
    pub fn retain_deploy_anim_for_test(&mut self, anim: AnimId) {
        self.retain_deploy_anim(anim);
    }

    /// Techno710410 (710443..71044E) /70794C clear only the matching pointer.
    pub(crate) fn expire_deploy_anim(&mut self, anim: AnimId) {
        if self.seldom.deploy_attachment.deploy_anim() == Some(anim) {
            self.seldom.deploy_attachment.take_anim();
        }
    }

    /// Techno destructor6F467F takes the retained animation for UnInit.
    pub(crate) fn take_deploy_anim(&mut self) -> Option<AnimId> {
        // Without an animation the sparse slot stays empty.
        self.deploy_anim()?;
        self.seldom.deploy_attachment.take_anim()
    }

    pub fn landing_for_deploy(&self) -> bool {
        self.seldom.deploy_attachment.landing_for_deploy()
    }

    /// The deploy's landing request (`0x00739B2C`).
    pub(crate) fn request_landing_for_deploy(&mut self) {
        self.seldom.deploy_attachment.request_landing(true);
    }

    /// The Jumpjet's clear of the landing request: its touchdown
    /// (`0x0054CA75`) and `Move_To`'s lift (`0x0054B46D`).
    pub(crate) fn clear_landing_for_deploy(&mut self) {
        self.seldom.deploy_attachment.request_landing(false);
    }

    /// A fixture's landing request.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_landing_for_deploy(&mut self, landing: bool) {
        self.seldom.deploy_attachment.request_landing(landing);
    }

    pub(crate) fn hash_deploy_attachment(&self, hasher: &mut impl Hasher) {
        self.seldom.deploy_attachment.deploy_anim().hash(hasher);
        self.seldom
            .deploy_attachment
            .landing_for_deploy()
            .hash(hasher);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_unit_simple_deploy_for_test(&mut self, deployed: bool, begin: bool, reverse: bool) {
        self.mission_leaf.set_unit_deployed(u8::from(deployed));
        self.mission_leaf
            .set_unit_deploy_begin_active(u8::from(begin));
        self.mission_leaf
            .set_unit_deploy_reverse_active(u8::from(reverse));
    }
}
