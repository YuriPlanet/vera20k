//! The Gattling stage tables a TechnoType reads: `WeaponStages=`, `Stage%d=`,
//! `EliteStage%d=`, `RateUp=` and `RateDown=`.
//!
//! gamemd-derived: `TechnoTypeClass::ReadINI` `0x00714030..0x0071410F`. The
//! fields are one contiguous `int` block, `TechnoTypeClass+0xCD8..+0xD10`:
//! WeaponStages, Stage1..Stage6, EliteStage1..EliteStage6, RateUp, RateDown.
//! The constructor zeroes all of it (`0x00711490..0x0071149C`, the six-slot
//! loop `0x00711765..0x0071177F`). Every read passes the field's current value
//! as its default (`ReadInt @ 0x005276D0`).
//!
//! Read order: `IsGattling` (read beside the other TechnoType flags), then
//! WeaponStages, RateUp, RateDown, then, only when `IsGattling` and
//! `WeaponStages > 1` (`0x0071407E..0x00714099`), `Stage<i>` and
//! `EliteStage<i>` for `i = 1..=WeaponStages` (the continue test at
//! `0x0071410D` compares the index just read). The loop has no clamp: Stage7
//! lands on EliteStage1, EliteStage7 on RateUp and EliteStage8 on RateDown,
//! all inside this block, which this model keeps.
//!
//! RESIDUAL: a `Stage<i>`/`EliteStage<i>` whose slot lies past RateDown
//! (`EliteStage9` onward, `Stage15` onward) writes TechnoType fields this model
//! does not hold; those reads are dropped and the loop stops at 14. The
//! bodies' reads past the block (a cap or threshold at such an index, or a
//! negative WeaponStages) answer 0 here. Trigger: `WeaponStages=` above 8 or
//! below 0. Effect: different caps and thresholds from native's neighbouring
//! fields. Frequency: never on retail data (YTNK and YAGGUN author 3).
//!
//! The ordered Rules owner retains this block on the live TechnoType and
//! applies each admitted INI body with its current IsGattling flag. Skipped
//! stage keys are never replayed by a later layer; a smaller count preserves
//! earlier table writes. Destroying the Type reconstructs the zeroed block.

use crate::rules::ini_parser::IniSection;

/// `TechnoTypeClass+0xCD8`: WeaponStages.
const WEAPON_STAGES: usize = 0;
/// `TechnoTypeClass+0xCF0`, EliteStage0's slot: EliteStage`k` is `6 + k`.
const ELITE_BASE: usize = 6;
/// `TechnoTypeClass+0xD0C`: RateUp.
const RATE_UP: usize = 13;
/// `TechnoTypeClass+0xD10`: RateDown.
const RATE_DOWN: usize = 14;
const BLOCK_LEN: usize = 15;

/// `TechnoTypeClass+0xCD8..+0xD10`, as the reader writes it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct GattlingStages {
    block: [i32; BLOCK_LEN],
}

impl GattlingStages {
    /// The native read (see the module doc).
    pub fn apply_pass(&mut self, section: &IniSection, is_gattling: bool) {
        let block = &mut self.block;
        let mut read = |slot: usize, key: &str| {
            if let Some(cell) = block.get_mut(slot) {
                *cell = section.read_int(key, *cell);
            }
        };
        read(WEAPON_STAGES, "WeaponStages");
        read(RATE_UP, "RateUp");
        read(RATE_DOWN, "RateDown");
        let count = block[WEAPON_STAGES];
        if is_gattling && count > 1 {
            let last = count.min((BLOCK_LEN - 1) as i32);
            for index in 1..=last {
                let slot = index as usize;
                if let Some(cell) = block.get_mut(slot) {
                    *cell = section.read_int(&format!("Stage{index}"), *cell);
                }
                if let Some(cell) = block.get_mut(ELITE_BASE + slot) {
                    *cell = section.read_int(&format!("EliteStage{index}"), *cell);
                }
            }
        }
    }

    /// The block from its field values, for fixtures and native payloads.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_fields(
        weapon_stages: i32,
        stage: [i32; 6],
        elite_stage: [i32; 6],
        rate_up: i32,
        rate_down: i32,
    ) -> Self {
        let mut block = [0; BLOCK_LEN];
        block[WEAPON_STAGES] = weapon_stages;
        block[1..7].copy_from_slice(&stage);
        block[7..13].copy_from_slice(&elite_stage);
        block[RATE_UP] = rate_up;
        block[RATE_DOWN] = rate_down;
        Self { block }
    }

    /// `WeaponStages=` (`+0xCD8`).
    pub fn weapon_stages(&self) -> i32 {
        self.block[WEAPON_STAGES]
    }

    /// `RateUp=` (`+0xD0C`).
    pub fn rate_up(&self) -> i32 {
        self.block[RATE_UP]
    }

    /// `RateDown=` (`+0xD10`).
    pub fn rate_down(&self) -> i32 {
        self.block[RATE_DOWN]
    }

    /// Stage `k`'s threshold as the bodies index it: `Type+0xCD8 + 4k`, or
    /// `Type+0xCF0 + 4k` when elite. `k = WeaponStages` is the value cap.
    pub fn threshold(&self, k: i32, elite: bool) -> i32 {
        let base = if elite { ELITE_BASE as i64 } else { 0 };
        usize::try_from(base + i64::from(k))
            .ok()
            .and_then(|slot| self.block.get(slot))
            .copied()
            .unwrap_or(0)
    }
}
