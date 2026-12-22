//! State that `mission::mega_mission` owns.

use crate::sim::combat::TargetKind;

/// `FootClass +0x5C4` MegaMission, `+0x5C8` MegaDestination, `+0x5CC`
/// MegaTarget and `+0x5D1` HaveAttackMoveTarget.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct MegaMission {
    /// MegaMission is 29, attack move. `Assign_Target_Command` stores no
    /// other mission and `Clear_All_TarCom` (`0x004DF1A0`) stores NONE, so
    /// HaveMegaMission (vt+0x4AC, `0x004DF1C0`) and MegaMissionIsAttackMove
    /// (vt+0x4C4, `0x004DF310`) answer alike.
    attack_move: bool,
    /// MegaDestination: the ordered Cell or object, or the Cell a MegaTarget
    /// expired on.
    destination: Option<TargetKind>,
    /// MegaTarget: the ordered target.
    target: Option<TargetKind>,
    /// HaveAttackMoveTarget: Arrival_Target_Handler's scan found the target
    /// the object is now attacking.
    have_attack_move_target: bool,
}

impl MegaMission {
    /// `Assign_Mega_Mission` arms an attack-move and clears the latch of a
    /// target the attack-move acquired.
    pub fn arm_attack_move(&mut self) {
        self.have_attack_move_target = false;
        self.attack_move = true;
    }

    /// MegaDestination.
    pub fn head_for(&mut self, destination: Option<TargetKind>) {
        self.destination = destination;
    }

    /// MegaTarget.
    pub fn aim_at(&mut self, target: Option<TargetKind>) {
        self.target = target;
    }

    /// Whether the attack-move has acquired a target of its own.
    pub fn acquire_attack_move_target(&mut self, acquired: bool) {
        self.have_attack_move_target = acquired;
    }

    /// `target`.
    pub fn target(&self) -> Option<TargetKind> {
        self.target
    }

    /// `have_attack_move_target`.
    pub fn have_attack_move_target(&self) -> bool {
        self.have_attack_move_target
    }

    /// An attack-move that has found nothing yet, with this MegaDestination
    /// and no MegaTarget.
    #[cfg(any(test, feature = "test-support"))]
    pub fn attack_move(destination: Option<TargetKind>) -> Self {
        Self::for_test(true, destination, None, false)
    }

    /// Any field values, as a native state supplies them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        attack_move: bool,
        destination: Option<TargetKind>,
        target: Option<TargetKind>,
        have_attack_move_target: bool,
    ) -> Self {
        crate::sim::authority_tokens::NameNote::fixture();
        Self {
            attack_move,
            destination,
            target,
            have_attack_move_target,
        }
    }

    /// HaveMegaMission (vt+0x4AC) and MegaMissionIsAttackMove (vt+0x4C4).
    pub fn is_attack_move(&self) -> bool {
        self.attack_move
    }

    /// Planning renderer's Foot getters (vt+0x4B0/0x4B8,
    /// 4DF1D0/4DF1F0): preserve the acquired-target latch and prefer the
    /// MegaDestination token, then MegaTarget. Coordinate resolution stays
    /// with the shared TargetClass coordinate owner.
    pub fn planning_draw_target(&self) -> (bool, Option<TargetKind>) {
        (
            self.have_attack_move_target,
            self.destination.or(self.target),
        )
    }

    /// MegaDestination.
    pub fn destination(&self) -> Option<TargetKind> {
        self.destination
    }

    /// The MegaDestination while this is an attack-move mission.
    pub fn attack_move_destination(&self) -> Option<TargetKind> {
        self.attack_move.then_some(self.destination).flatten()
    }

    /// HaveAttackMoveTarget = 0, as Phobos `0x418CD1` writes after resuming
    /// the attack-move destination.
    pub fn clear_attack_move_target(&mut self) {
        self.have_attack_move_target = false;
    }

    /// Whether the MegaTarget is this object.
    pub fn targets(&self, id: u64) -> bool {
        self.target == Some(TargetKind::Entity(id))
    }

    /// Whether the MegaTarget or the MegaDestination is this object, which
    /// [`Self::pointer_expired`] then changes.
    pub fn references(&self, id: u64) -> bool {
        self.referenced_ids().any(|referenced| referenced == id)
    }

    /// The objects the MegaTarget and the MegaDestination name.
    pub fn referenced_ids(&self) -> impl Iterator<Item = u64> {
        [self.target, self.destination]
            .into_iter()
            .filter_map(|target| match target {
                Some(TargetKind::Entity(id)) => Some(id),
                _ => None,
            })
    }

    /// `FootClass::PointerExpired @ 0x004D9AC9..0x004D9B43`: an expiring
    /// MegaTarget becomes a MegaDestination at the cell of its coordinate
    /// (vt+0x48) and is dropped; then an expiring MegaDestination is dropped
    /// (`0x004D9B35..0x004D9B3D`).
    pub fn pointer_expired(&mut self, expired: u64, expired_cell: Option<(u16, u16)>) {
        if self.targets(expired) {
            self.destination = expired_cell.map(|(rx, ry)| TargetKind::Cell(rx, ry));
            self.target = None;
        }
        if self.destination == Some(TargetKind::Entity(expired)) {
            self.destination = None;
        }
    }
}

impl crate::util::sparse::SparseDefault for MegaMission {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<MegaMission> =
            std::sync::LazyLock::new(<MegaMission>::default);
        &DEFAULT
    }
}
