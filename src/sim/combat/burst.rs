//! Retained TechnoClass firing indices, independent of Target and its orders.

use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Techno+3B8: ctor6F2F01 initializes zero; FireAt6FF274 increments before
/// GetROF and6FF2C5 stores the signed remainder afterwards. Target assignment
/// to another non-null target does not reset it. Assign_Target6FCF5B clears
/// it on a changed assignment to null (the same-target early exit does not).
/// A spawn manager's missile launch whose GetWeapon(0) has `Burst > 1` sets
/// it to the slot's parity around its GetFLH and stores 0 after the child's
/// Unlimbo (`0x006B73F6`, `0x006B7585`).
/// Unit ReceiveGunner/RemoveGunner increment the receiving owner's index
/// before GetROF without applying a remainder (`0x00746493`, `0x0074656C`).
/// This owner replaces the old target-owned remaining-shot count. FLH and
/// the next GetROF branch both read this retained index.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub struct WeaponBurst {
    index: i32,
    /// Techno+43C: constructor6F3046 initializes zero. FireAt6FEADA reads
    /// this independent fan position, then6FEBC5..6FEBDC increments/wraps
    /// it. Assign_Target and the ordinary burst's remainder do not reset it.
    #[serde(default)]
    radial_index: i32,
}

impl Hash for WeaponBurst {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.index.hash(state);
        // Preserve established hashes when the additional retained state is
        // zero; no fan history then distinguishes this object.
        if self.radial_index != 0 {
            b"radial-fire-index".hash(state);
            self.radial_index.hash(state);
        }
    }
}

impl WeaponBurst {
    #[cfg(any(test, feature = "test-support"))]
    pub const fn from_raw_for_test(index: i32, radial_index: i32) -> Self {
        Self {
            index,
            radial_index,
        }
    }

    pub fn index(self) -> i32 {
        self.index
    }

    pub fn next_index(self) -> i32 {
        self.index.wrapping_add(1)
    }

    /// Store the signed INC before GetROF. Gunner handover keeps this value;
    /// a completed FireAt also applies its weapon's remainder below.
    pub fn advance(&mut self) -> i32 {
        self.index = self.next_index();
        self.index
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn radial_index(self) -> i32 {
        self.radial_index
    }

    /// Consume the positive RadialFireSegments fan at6FEAC5..6FEBE6. This
    /// occurs before pitch/launch can fail, independently of complete_shot.
    /// Preserve signed INC and CMP, including out-of-range loaded counters.
    pub fn take_radial_index(&mut self, segments: i32) -> i32 {
        let index = self.radial_index;
        if segments > 0 {
            let next = index.wrapping_add(1);
            self.radial_index = if next >= segments { 0 } else { next };
        }
        index
    }

    /// Store 0: Assign_Target's null arm (`0x006FCF5B`) and a missile launch
    /// that set the index to its slot's parity (`SpawnManagerClass::AI`,
    /// `0x006B7585`).
    pub fn reset(&mut self) {
        self.index = 0;
    }

    pub fn complete_shot(&mut self, burst: i32) {
        // Native faults on Burst=0. Aircraft never calls FireAt for that
        // value; the ordinary caller retains its existing max(1) policy.
        self.index = self.advance().wrapping_rem(burst);
    }
}

/// VERA (`[General] AlternateSingleBurstUnitSides=`, else Fix Original
/// Gameplay Bugs) and NPatch bug-fix item 43 (#2949): a Unit's `Burst=1`
/// direct shot consumes a two-slot parity, so the FLH lateral mirror
/// alternates launch sides. Native wrapped the single-slot burst to 0 and
/// fired from one side forever. Under NPatch every Unit `Burst=1` shot
/// alternates; under VERA's switch only shots with a non-zero lateral FLH
/// alternate (so single-barrel units like `MTNK` keep native `index == 0`).
/// Other classes keep the native remainder — the DESO and SHK are infantry —
/// and a multi-slot burst is unchanged.
pub fn burst_slots_for_shot(
    burst: i32,
    category: crate::map::entities::EntityCategory,
    npatch_fixes: bool,
    alternate_single_burst: bool,
) -> i32 {
    if (npatch_fixes || alternate_single_burst) && category.is_unit() && burst == 1 {
        2
    } else {
        burst.max(1)
    }
}

/// NPatch bug-fix item 43 (#2949) entry point retained for existing unit tests.
#[cfg(any(test, feature = "test-support"))]
pub fn npatch_burst_slots(
    burst: i32,
    category: crate::map::entities::EntityCategory,
    npatch_fixes: bool,
) -> i32 {
    burst_slots_for_shot(burst, category, npatch_fixes, false)
}

/// Phobos `TechnoExt::UpdateRecountBurst` (`Ext/Techno/Body.Update.cpp:544-566`),
/// called from `OnEarlyUpdate` (`:22`): with `RecountBurst` enabled, no
/// target, a retained burst index and the last weapon's
/// `LastFireBulletFrame + max(ROF, 30)` elapsed, the index resets and a
/// positive remaining ROF re-arms the shot. No RNG, attachment or detach is
/// involved.
pub fn update_phobos_recount_burst(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    frame: i32,
) {
    let Some(slot) = entities.slot_of(id) else {
        return;
    };
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if !obj
        .phobos_recount_burst
        .unwrap_or(rules.phobos_globals.recount_burst)
    {
        return;
    }
    let index = entity.seldom.weapon_burst.index();
    if index == 0 || entities.attack_target_at(slot).target().is_some() {
        return;
    }
    let Some(last_ref) = entity.seldom.phobos_last_weapon_type else {
        return;
    };
    let Some(weapon) = rules.weapon(interner.resolve(last_ref)) else {
        return;
    };
    if weapon.burst == 0 {
        return;
    }
    let threshold = weapon.rof.max(30);
    let last_fire = entities.last_fire_frame_at(slot).frame();
    if last_fire.wrapping_add(i64::from(threshold)) > i64::from(frame) {
        return;
    }
    let ratio = f64::from(index) / f64::from(weapon.burst);
    let rof = (ratio * f64::from(weapon.rof) * entity.phobos_rof_multiplier()) as i32;
    let rof = rof.wrapping_sub(threshold);
    if let Some((entity, rearm)) = entities.get_mut_with_rearm_timer(id) {
        if rof > 0 {
            entity.set_charge_turret_delay(rof);
            rearm.start(frame, rof);
        }
        entity.seldom.weapon_burst.reset();
    }
}
