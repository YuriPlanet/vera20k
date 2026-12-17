//! State that `capture_manager` owns.

use crate::sim::anim_class::AnimId;
use crate::sim::intern::InternedId;
use serde::{Deserialize, Serialize};

/// The victim side: `TechnoClass+0x2C0` MindControlledBy, `+0x2C4` the
/// Psychic Dominator's permanent control and `+0x2C8` the ring anim.
/// Written only by this module.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MindControlLink {
    controller: Option<u64>,
    ring_anim: Option<AnimId>,
    /// `+0x2C4`: set by `PsyDom::MindControlArea` (`0x0053B2A2`); nothing
    /// clears it.
    permanent: bool,
    /// Techno+2CC: the House controlling a trigger-transferred building.
    /// Constructor6F2E5D=null; House50D290 writes it after ChangeOwner.
    /// Independent of both the unit controller and the Dominator bit.
    #[serde(default)]
    house_controller: Option<InternedId>,
    /// Techno+2E0: its pre-transfer House. ChangeOwner7017A0 clears only
    /// this pointer, so a later ordinary capture can leave +2CC nonnull
    /// while GetOriginalOwner70F820 returns NULL. Do not merge the pair.
    #[serde(default)]
    house_original_owner: Option<InternedId>,
    /// Phobos `TechnoExt::BeControlledThreatFrame`: absolute frame until which
    /// the original owner's side ignores this victim's automatic targeting and
    /// retaliation; 0 when no delay is pending.
    #[serde(default)]
    controlled_threat_frame: i32,
}

/// The world hash folds the controller and ring as it always has, and the
/// permanent byte only when it is set.
impl std::hash::Hash for MindControlLink {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.controller.hash(hasher);
        self.ring_anim.hash(hasher);
        if self.permanent {
            0x2c4_u32.hash(hasher);
        }
        if self.house_controller.is_some() || self.house_original_owner.is_some() {
            b"trigger-house-control-v1".hash(hasher);
            self.house_controller.hash(hasher);
            self.house_original_owner.hash(hasher);
        }
        if self.controlled_threat_frame != 0 {
            b"phobos-mind-control-threat-delay-v1".hash(hasher);
            self.controlled_threat_frame.hash(hasher);
        }
    }
}

impl MindControlLink {
    /// The controller takes the object over (`+0x2E8`) and stamps the threat
    /// frame its capture reads.
    pub fn capture(&mut self, controller: u64, threat_frame: i32) {
        self.controller = Some(controller);
        self.controlled_threat_frame = threat_frame;
    }

    /// The controller lets go.
    pub fn release(&mut self) {
        self.controller = None;
        self.controlled_threat_frame = 0;
    }

    /// A house control walk records the original owner and the controlling
    /// house (both `None` on a restore).
    pub fn record_house_control(
        &mut self,
        original: Option<InternedId>,
        controller: Option<InternedId>,
    ) {
        self.house_original_owner = original;
        self.house_controller = controller;
    }

    /// The control becomes permanent (Psychic Dominator, a mastermind's
    /// overload), or stops being so.
    pub fn make_permanent(&mut self, permanent: bool) {
        self.permanent = permanent;
    }

    /// The ring animation leaves the object.
    pub fn take_ring_anim(&mut self) -> Option<AnimId> {
        self.ring_anim.take()
    }

    /// Retail gamemd.exe TechnoClass::Detach710435..71043D clears only the
    /// matching ring; the controller and permanent-control flag survive.
    pub fn anim_pointer_expired(&mut self, animation: AnimId) {
        if self.ring_anim == Some(animation) {
            self.ring_anim = None;
        }
    }

    /// `TechnoClass::IsMindControlled @ 0x007105E0`: a controller (`+0x2C0`)
    /// or the Dominator's permanent control (`+0x2C4`).
    pub fn is_mind_controlled(&self) -> bool {
        self.controller.is_some() || self.permanent
    }

    /// Whether a ring anim (`+0x2C8`) is attached, whose visibility the
    /// disguise update sets ([`update_disguise_ring_visibility`]).
    pub fn has_ring_anim(&self) -> bool {
        self.ring_anim.is_some()
    }

    /// The ring animation (`+0x2C8`) that follows a deploy or repack.
    pub fn ring_anim(&self) -> Option<AnimId> {
        self.ring_anim
    }

    /// Drops the ring animation when it cannot follow its victim.
    pub fn clear_ring_anim(&mut self) {
        self.ring_anim = None;
    }

    /// Attaches a preserved mind-control ring animation to a replacement object
    /// during Phobos deploy or repack control transfer.
    pub fn attach_ring_anim(&mut self, anim: AnimId) {
        self.ring_anim = Some(anim);
    }

    /// Tests: hold `anim` as the ring anim (`+0x2C8`) without spawning it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ring_anim_for_test(&mut self, anim: Option<AnimId>) {
        self.ring_anim = anim;
    }

    /// `+0x2C0` MindControlledBy alone, which the deploy and repack tests
    /// read (`0x00700ED0`, `0x00449C15`, `0x0044F614`, `0x00449D50`).
    pub fn controller(&self) -> Option<u64> {
        self.controller
    }

    /// `+0x2C4` alone, which All_To_Hunt's Dominator arm reads (`0x0050144B`).
    pub fn permanent(&self) -> bool {
        self.permanent
    }

    /// Phobos `TechnoExt::BeControlledThreatFrame`: the frame through which
    /// the victim's original side ignores it as an automatic target.
    pub fn controlled_threat_frame(&self) -> i32 {
        self.controlled_threat_frame
    }

    pub fn house_controller(&self) -> Option<InternedId> {
        self.house_controller
    }

    /// Installed Ares KillDriver10045892 clears Techno+2CC explicitly;
    /// ordinary ChangeOwner deliberately preserves this separate controller.
    pub fn clear_house_controller(&mut self) {
        self.house_controller = None;
    }

    pub fn house_original_owner(&self) -> Option<InternedId> {
        self.house_original_owner
    }

    /// The shared ChangeOwner7017A0 write, after Added_To_Game and before
    /// the mission tail. +2CC is deliberately preserved.
    pub fn clear_house_original_owner_on_owner_change(&mut self) {
        self.house_original_owner = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn controlled_by_for_test(controller: u64) -> Self {
        Self {
            controller: Some(controller),
            ..Self::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn controlled_by_house_for_test(controller: InternedId, original: InternedId) -> Self {
        Self {
            house_controller: Some(controller),
            house_original_owner: Some(original),
            ..Self::default()
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl MindControlLink {
    pub fn set_controller_for_test(&mut self, controller: Option<u64>) {
        self.controller = controller;
    }
}

impl crate::util::sparse::SparseDefault for MindControlLink {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<MindControlLink> =
            std::sync::LazyLock::new(<MindControlLink>::default);
        &DEFAULT
    }
}
