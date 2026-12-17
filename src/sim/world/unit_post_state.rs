//! The Unit facing slot's component state: the `+0x6AF` turret rotation
//! latch and the facing write `world::unit_post` computes for it.

use crate::sim::movement::FacingClass;

/// Computed facing delta for a pure Unit post-movement turn, applied in one
/// direct-slot write without repeating facing math.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PureFacingWrite {
    hull: FacingClass,
    barrel: Option<FacingClass>,
    facing_changed: bool,
    latch: bool,
    latch_changed: bool,
}

impl PureFacingWrite {
    /// The write `world::unit_post::compute_pure_unit_facing` answers.
    pub const fn new(
        hull: FacingClass,
        barrel: Option<FacingClass>,
        facing_changed: bool,
        latch: bool,
        latch_changed: bool,
    ) -> Self {
        Self {
            hull,
            barrel,
            facing_changed,
            latch,
            latch_changed,
        }
    }

    pub const fn hull(self) -> FacingClass {
        self.hull
    }

    pub const fn barrel(self) -> Option<FacingClass> {
        self.barrel
    }

    pub const fn facing_changed(self) -> bool {
        self.facing_changed
    }

    pub const fn latch(self) -> bool {
        self.latch
    }

    pub const fn latch_changed(self) -> bool {
        self.latch_changed
    }
}

/// The turret rotation latch, `UnitClass+0x6AF`, written only by
/// `UnitClass::Facing_Update @ 0x00736990` (cleared at `0x00736AD5`, re-set
/// from `FacingClass::Is_Rotating` at `0x00736B16`): the Facing slot's store
/// in `world::unit_post`. Its readers include the transport unload (`0x0073D892`), the radio
/// receivers and Scatter's coordinate arm (`0x00743CFD`), besides
/// `UnitClass::GetFireError @ 0x00741233`. While set, the aim block is
/// skipped so the turret finishes the arc it started instead of
/// re-snapshotting every frame, and — unless the projectile homes — the fire
/// gate answers FIRE_ROTATING(4) at `0x00741250`, refusing the shot until the
/// arc completes.
///
/// Not folded into `world_hash`: it is last tick's `barrel_facing`
/// `Is_Rotating`, which the hash already folds, so a divergence surfaces one
/// tick later through the interpolator itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TurretRotationLatch {
    rotating: bool,
}

impl TurretRotationLatch {
    /// Set: the turret is finishing the arc it started.
    pub const fn is_set(self) -> bool {
        self.rotating
    }

    /// Record the post-aim `+0x6AF` arc latch (`0x00736B16`).
    pub fn record_arc_latch(&mut self, rotating: bool) {
        self.rotating = rotating;
    }

    /// Install a fixture's latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, rotating: bool) {
        self.rotating = rotating;
    }
}
