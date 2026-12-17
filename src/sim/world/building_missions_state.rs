//! State that `world::techno_ai::building_missions` owns.

use crate::sim::combat::WeaponSlot;

/// A building's delayed fire (`BuildingClass+0x704` mode, `+0x714`
/// countdown, `+0x708..+0x710` payload), armed by Mission_Attack and served by
/// ProcessDelayedFire (`0x004503F0`) when the countdown ends.
///
/// A shot captures no target: expiry reads the building's live
/// `attack_target`, with the weapon Mission_Attack saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingBuildingFire {
    /// Signed native timer value, clamped to zero by ProcessDelayedFire after
    /// its pre-decrement.
    remaining_ticks: i32,
    fire: DelayedFire,
}

impl PendingBuildingFire {
    /// A fire `remaining_ticks` frames from its end.
    pub const fn new(remaining_ticks: i32, fire: DelayedFire) -> Self {
        Self {
            remaining_ticks,
            fire,
        }
    }

    /// The countdown (`+0x714`).
    pub const fn remaining_ticks(self) -> i32 {
        self.remaining_ticks
    }

    /// What it fires (`+0x704` mode, `+0x708..+0x710` payload).
    pub const fn fire(self) -> DelayedFire {
        self.fire
    }
}

/// What a delayed fire does when its countdown ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DelayedFire {
    /// Mode 1: FireAt the live target with the saved weapon (`+0x708`).
    Weapon(WeaponSlot),
    /// Mode 2: a Prism support beam (`0x0044ABD0`) to the master's weapon-0
    /// FLH as it stood at recruitment (`+0x708..+0x710`, world leptons).
    SupportBeam {
        to: crate::sim::projectile::ProjectileCoord,
    },
}

impl std::hash::Hash for PendingBuildingFire {
    /// A weapon shot folds as the pre-support latch did (countdown, then the
    /// slot); a support beam folds a third tag and its point.
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.remaining_ticks.hash(state);
        match self.fire {
            DelayedFire::Weapon(slot) => slot.hash(state),
            DelayedFire::SupportBeam { to } => {
                2isize.hash(state);
                to.hash(state);
            }
        }
    }
}

/// The building's delayed-fire slot: `None` until Mission_Attack arms it
/// ([`Self::arm`]); ProcessDelayedFire counts it down and ends it
/// ([`Self::count_down`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct BuildingDelayedFire {
    pending: Option<PendingBuildingFire>,
}

impl BuildingDelayedFire {
    /// Ares' prism forwarding ends an armed fire.
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// An armed support beam fires `slot` instead.
    pub fn fire_weapon_instead(&mut self, slot: WeaponSlot) {
        if let Some(pending) = self.pending.as_mut() {
            pending.fire = DelayedFire::Weapon(slot);
        }
    }

    /// The armed fire.
    pub const fn pending(self) -> Option<PendingBuildingFire> {
        self.pending
    }

    /// The countdown (`+0x714`): zero while no fire is armed, the
    /// constructor's value and the one every end leaves.
    pub fn remaining_ticks(self) -> i32 {
        self.pending.map_or(0, |pending| pending.remaining_ticks)
    }

    /// Mission_Attack's arm: `fire` ends `delay` frames on.
    pub fn arm(&mut self, delay: i32, fire: DelayedFire) {
        self.pending = Some(PendingBuildingFire::new(delay, fire));
    }

    /// ProcessDelayedFire's countdown (`0x00450401..0x00450419`): an armed
    /// fire's `+0x714` drops by one, a signed pre-decrement. At zero or below
    /// it ends, clearing the mode (`0x00450452`, `0x004504D7`), and answers
    /// what it fires.
    pub fn count_down(&mut self) -> Option<DelayedFire> {
        let pending = self.pending.as_mut()?;
        pending.remaining_ticks = pending.remaining_ticks.wrapping_sub(1);
        if pending.remaining_ticks > 0 {
            return None;
        }
        self.pending.take().map(|pending| pending.fire)
    }

    /// Install a fixture's fire.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, pending: Option<PendingBuildingFire>) {
        self.pending = pending;
    }
}

/// `BuildingClass+0x664`, the supporters a Prism master has recruited for its
/// next shot. The constructor clears it (`0x0043B895`); Mission_Attack counts
/// each recruit (`0x0044B4D7`, [`Self::recruit`]); the shot's bonus
/// (`0x004504CD`), a support beam (`0x0044ACCA`) and Mission_Attack's
/// null-target and drop tails (`0x0044AF9F`, `0x0044B0ED`) reset it
/// ([`Self::reset`]). The laser's Prism arm reads it through the fire path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PrismSupport {
    count: i32,
}

impl PrismSupport {
    /// Ares' prism forwarding: a tower `count` links short of the longest
    /// chain.
    pub fn count_chain_links(&mut self, count: i32) {
        self.count = count;
    }

    /// The recruited supporters.
    pub const fn count(self) -> i32 {
        self.count
    }

    /// Mission_Attack's recruit (`0x0044B4D7`); a native dword, so it wraps.
    pub fn recruit(&mut self) {
        self.count = self.count.wrapping_add(1);
    }

    /// `+0x664 = 0`.
    pub fn reset(&mut self) {
        self.count = 0;
    }

    /// Install a fixture's count.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, count: i32) {
        self.count = count;
    }
}
