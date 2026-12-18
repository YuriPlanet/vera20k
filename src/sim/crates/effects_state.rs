//! State that `crates::effects` owns.

use crate::util::native_x87::NativeF64Bits;

/// The object's crate multipliers, `Techno+0x158` (armor) and `Techno+0x160`
/// (firepower). Under Ares, Ext+88/+80 retain permanent armor/firepower baselines
/// separately from derived Techno+158/+160. The constructor seeds both baselines
/// to 1.0; only the Armor and Firepower arms ([`apply_multiplier_crate`]) write
/// these permanent baselines. Each arm skips a baseline that is not exactly 1.0.
/// The attachment owner separately recomputes effective values, which live in
/// the object's Ares part. The receiver's damage build reads the effective
/// armor multiplier (`GameEntity::armor_multiplier`); `FireAt`'s damage build
/// folds in the firepower one (`GameEntity::firepower_multiplier`,
/// `0x006FE33D..0x006FE34D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrateMultipliers {
    #[serde(default = "one")]
    armor: NativeF64Bits,
    #[serde(default = "one")]
    firepower: NativeF64Bits,
    /// VERA's Upgrade Crate Limit (`GameOptions::upgrade_crate_limit`): how
    /// often the object took each upgrade crate, by [`UpgradeKind`]. Counted
    /// only while the option is on; gamemd's own arms read the multipliers.
    #[serde(default)]
    levels: [u16; STOCK_UPGRADE_KINDS],
    /// VERA's Extra Upgrade Crates (`GameOptions::extra_upgrade_crates`): how
    /// often the object took the Range, Rate of Fire, HP and Healing crates.
    #[serde(default)]
    extra_levels: [u16; UPGRADE_KINDS - STOCK_UPGRADE_KINDS],
}

impl Default for CrateMultipliers {
    /// The constructor's 1.0 seeds.
    fn default() -> Self {
        Self {
            armor: NativeF64Bits::ONE,
            firepower: NativeF64Bits::ONE,
            levels: [0; STOCK_UPGRADE_KINDS],
            extra_levels: [0; UPGRADE_KINDS - STOCK_UPGRADE_KINDS],
        }
    }
}

impl crate::util::sparse::SparseDefault for CrateMultipliers {
    fn sparse_default() -> &'static Self {
        const DEFAULT: CrateMultipliers = CrateMultipliers {
            armor: NativeF64Bits::ONE,
            firepower: NativeF64Bits::ONE,
            levels: [0; STOCK_UPGRADE_KINDS],
            extra_levels: [0; UPGRADE_KINDS - STOCK_UPGRADE_KINDS],
        };
        &DEFAULT
    }
}

impl CrateMultipliers {
    /// Ares' Armor2 crate (1005F870) and the HP crate write the armor
    /// multiplier (`Ext+0x88`).
    pub fn raise_armor(&mut self, armor: NativeF64Bits) {
        self.armor = armor;
    }

    /// Ares' Firepower2 crate (1005F970) writes the firepower multiplier.
    pub fn raise_firepower(&mut self, firepower: NativeF64Bits) {
        self.firepower = firepower;
    }

    /// `firepower`.
    pub fn firepower(&self) -> NativeF64Bits {
        self.firepower
    }

    /// `armor`.
    pub fn armor(&self) -> NativeF64Bits {
        self.armor
    }

    /// How many `kind` crates the object took under the Upgrade Crate Limit
    /// or Extra Upgrade Crates.
    pub fn level(&self, kind: UpgradeKind) -> u16 {
        let index = kind as usize;
        match index.checked_sub(STOCK_UPGRADE_KINDS) {
            None => self.levels[index],
            Some(extra) => self.extra_levels[extra],
        }
    }

    /// Every kind taken at least once, with its count.
    pub fn upgrades(&self) -> impl Iterator<Item = (UpgradeKind, u16)> + '_ {
        UpgradeKind::ALL
            .into_iter()
            .map(|kind| (kind, self.level(kind)))
            .filter(|(_, level)| *level > 0)
    }

    /// Whether a stock Armor or Firepower crate was taken without an Upgrade
    /// Crate Limit, which counts nothing: the multiplier away from 1 (factoring
    /// out any `UpgradeKind::Hp` contribution to `armor`).
    pub fn stock_taken(&self, kind: UpgradeKind) -> bool {
        match kind {
            UpgradeKind::Armor => {
                let mut expected = 1.0_f64;
                let step = |n: u16| 1.0 + HP_STEP * f64::from(n);
                for n in 0..self.level(UpgradeKind::Hp) {
                    expected = (expected * (step(n.saturating_add(1)) / step(n))).min(f64::MAX);
                }
                self.armor != NativeF64Bits::from_bits(expected.to_bits())
            }
            UpgradeKind::Firepower => self.firepower != NativeF64Bits::ONE,
            _ => false,
        }
    }

    /// Whether the object took any counted upgrade crate.
    pub fn has_levels(&self) -> bool {
        self.levels != [0; STOCK_UPGRADE_KINDS]
            || self.extra_levels != [0; UPGRADE_KINDS - STOCK_UPGRADE_KINDS]
    }

    /// The stock kinds' counts, for the state hash.
    pub const fn levels(&self) -> [u16; STOCK_UPGRADE_KINDS] {
        self.levels
    }

    /// The extra kinds' counts, for the state hash.
    pub const fn extra_levels(&self) -> [u16; UPGRADE_KINDS - STOCK_UPGRADE_KINDS] {
        self.extra_levels
    }

    /// One more `kind` crate taken.
    pub fn bump(&mut self, kind: UpgradeKind) {
        let index = kind as usize;
        let level = match index.checked_sub(STOCK_UPGRADE_KINDS) {
            None => &mut self.levels[index],
            Some(extra) => &mut self.extra_levels[extra],
        };
        *level = level.saturating_add(1);
    }

    /// Test seam: `kind` at `level` crates, the factors it scales with it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_level_for_test(&mut self, kind: UpgradeKind, level: u16) {
        let index = kind as usize;
        match index.checked_sub(STOCK_UPGRADE_KINDS) {
            None => self.levels[index] = level,
            Some(extra) => self.extra_levels[extra] = level,
        }
    }

    /// Whether the object took any Range crate.
    pub fn has_range(&self) -> bool {
        self.level(UpgradeKind::Range) > 0
    }

    /// The weapon range factor of the Range crates taken.
    pub fn range_factor(&self) -> f64 {
        1.0 + RANGE_STEP * f64::from(self.level(UpgradeKind::Range))
    }

    /// The rearm delay factor of the Rate of Fire crates taken: exactly 1.0
    /// without one.
    pub fn rof_factor(&self) -> f64 {
        1.0 / (1.0 + ROF_STEP * f64::from(self.level(UpgradeKind::RateOfFire)))
    }

    /// The hit points the Healing crates taken heal every [`HEAL_PERIOD`]
    /// frames out of `strength`; 0 without one.
    pub fn heal_amount(&self, strength: i32) -> i32 {
        let level = i32::from(self.level(UpgradeKind::Healing));
        if level == 0 {
            return 0;
        }
        (strength.saturating_mul(HEAL_PERCENT).saturating_mul(level) / 100).max(1)
    }

    /// Permanent armor crate baseline (Ares Ext+88), never an AE product:
    /// `Techno+0x158` itself in a game Ares doesn't play in.
    pub const fn crate_armor(self) -> NativeF64Bits {
        self.armor
    }

    /// Permanent firepower crate baseline (Ares Ext+80), never an AE product:
    /// `Techno+0x160` itself in a game Ares doesn't play in.
    pub const fn crate_firepower(self) -> NativeF64Bits {
        self.firepower
    }

    /// Install a fixture's armor multiplier.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_armor_multiplier_for_test(&mut self, value: NativeF64Bits) {
        self.armor = value;
    }

    /// Install a fixture's firepower multiplier.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_firepower_multiplier_for_test(&mut self, value: NativeF64Bits) {
        self.firepower = value;
    }
}

/// The upgrade crates an object keeps a count of: gamemd's Armor, Firepower
/// and Speed under VERA's Upgrade Crate Limit, and VERA's Extra Upgrade
/// Crates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeKind {
    Armor = 0,
    Firepower = 1,
    Speed = 2,
    /// +25% weapon range a crate.
    Range = 3,
    /// +25% rate of fire a crate.
    RateOfFire = 4,
    /// +50% hit points a crate: the damage taken is divided through the
    /// Armor crate's multiplier.
    Hp = 5,
    /// 2% of Strength healed every [`HEAL_PERIOD`] frames a crate.
    Healing = 6,
}

pub const UPGRADE_KINDS: usize = 7;

/// gamemd's three, which [`CrateMultipliers::levels`] counts.
pub const STOCK_UPGRADE_KINDS: usize = 3;

impl UpgradeKind {
    pub const ALL: [Self; UPGRADE_KINDS] = [
        Self::Armor,
        Self::Firepower,
        Self::Speed,
        Self::Range,
        Self::RateOfFire,
        Self::Hp,
        Self::Healing,
    ];
}

/// The extra kinds' steps a crate: +25% range, +25% rate of fire, +50% hit
/// points, and 2% of Strength healed every [`HEAL_PERIOD`] frames.
pub const RANGE_STEP: f64 = 0.25;

pub const ROF_STEP: f64 = 0.25;

pub const HP_STEP: f64 = 0.5;

pub const HEAL_PERIOD: u32 = 45;

pub const HEAL_PERCENT: i32 = 2;

pub fn one() -> NativeF64Bits {
    NativeF64Bits::ONE
}
