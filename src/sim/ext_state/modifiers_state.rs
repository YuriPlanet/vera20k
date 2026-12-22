//! State that `ext_state::modifiers` owns.

use crate::sim::ext_state::ext_state_state::ModuleSource;
use crate::sim::game_entity_state::GameEntity;
use std::collections::BTreeMap;

/// The modifiable properties (appendix 7.2) wired into engine owners. New
/// variants go at the end: the discriminant is checksum data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Stat {
    Firepower,
    Armor,
    Speed,
    Rof,
    RangeMultiplier,
    RangeExtra,
    CritMultiplier,
    CritExtraChance,
    Unkillable,
    Cloakable,
    ForceDecloak,
    DisableWeapons,
    Immunity,
    Rot,
    TintColor,
    TintIntensity,
    /// A house's build times (0.3.0).
    BuildTime,
}

/// `ImmunityFlags` bits (appendix 7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Immunity {
    MindControl = 0,
    Radiation = 1,
    Poison = 2,
    Psychic = 3,
    Chrono = 4,
    Emp = 5,
    Berserk = 6,
}

impl Stat {
    pub const COUNT: usize = 17;

    pub fn from_property(name: &str) -> Option<Self> {
        Some(match name {
            "FirepowerMultiplier" => Self::Firepower,
            "ArmorMultiplier" => Self::Armor,
            "SpeedMultiplier" => Self::Speed,
            "ROFMultiplier" => Self::Rof,
            "WeaponRangeMultiplier" => Self::RangeMultiplier,
            "WeaponRangeExtra" => Self::RangeExtra,
            "CritMultiplier" => Self::CritMultiplier,
            "CritExtraChance" => Self::CritExtraChance,
            "Unkillable" => Self::Unkillable,
            "Cloakable" => Self::Cloakable,
            "ForceDecloak" => Self::ForceDecloak,
            "DisableWeapons" => Self::DisableWeapons,
            "ImmunityFlags" => Self::Immunity,
            "ROTMultiplier" => Self::Rot,
            "TintColor" => Self::TintColor,
            "TintIntensity" => Self::TintIntensity,
            "BuildTimeMultiplier" => Self::BuildTime,
            _ => return None,
        })
    }

    /// A property this build's owners read ([`Self::from_property`] filtered).
    pub fn wired_property(name: &str) -> Option<Self> {
        Self::from_property(name).filter(|stat| stat.wired())
    }

    pub const fn property(self) -> &'static str {
        match self {
            Self::Firepower => "FirepowerMultiplier",
            Self::Armor => "ArmorMultiplier",
            Self::Speed => "SpeedMultiplier",
            Self::Rof => "ROFMultiplier",
            Self::RangeMultiplier => "WeaponRangeMultiplier",
            Self::RangeExtra => "WeaponRangeExtra",
            Self::CritMultiplier => "CritMultiplier",
            Self::CritExtraChance => "CritExtraChance",
            Self::Unkillable => "Unkillable",
            Self::Cloakable => "Cloakable",
            Self::ForceDecloak => "ForceDecloak",
            Self::DisableWeapons => "DisableWeapons",
            Self::Immunity => "ImmunityFlags",
            Self::Rot => "ROTMultiplier",
            Self::TintColor => "TintColor",
            Self::TintIntensity => "TintIntensity",
            Self::BuildTime => "BuildTimeMultiplier",
        }
    }

    /// Whether the property belongs to a house, not an object.
    pub const fn on_house(self) -> bool {
        matches!(self, Self::BuildTime)
    }

    /// Whether an owner reads this property in this build: crits and
    /// Phobos' Unkillable arm run in every build and decide at run time
    /// (`RuleSet::phobos`), so every property has a reader.
    pub const fn wired(self) -> bool {
        true
    }

    pub const fn unit(self) -> Unit {
        match self {
            Self::Firepower
            | Self::Armor
            | Self::Speed
            | Self::Rof
            | Self::RangeMultiplier
            | Self::CritMultiplier
            | Self::Rot
            | Self::BuildTime => Unit::Factor,
            Self::CritExtraChance | Self::TintIntensity => Unit::Fixed,
            Self::RangeExtra => Unit::Leptons,
            Self::Unkillable | Self::Cloakable | Self::ForceDecloak | Self::DisableWeapons => {
                Unit::Flag
            }
            Self::Immunity => Unit::Mask,
            Self::TintColor => Unit::Color,
        }
    }

    /// Whether a module may put `op` with `value` on this property: a mask
    /// takes only an `Override` of its defined bits, a colour only an
    /// `Override` of `0xRRGGBB`, and `TintIntensity` only an `Add`
    /// (appendix 7.2).
    pub fn admits(self, op: ModifierOp, value: i64) -> bool {
        match (self, self.unit()) {
            (_, Unit::Mask) => op == ModifierOp::Override && value & !IMMUNITY_MASK == 0,
            (_, Unit::Color) => op == ModifierOp::Override && value & !COLOR_MASK == 0,
            (Self::TintIntensity, _) => op == ModifierOp::Add,
            _ => true,
        }
    }

    /// One unit of the property in its raw module value.
    pub fn scale(self) -> f64 {
        match self.unit() {
            Unit::Factor | Unit::Fixed => FIXED_ONE,
            Unit::Leptons | Unit::Flag | Unit::Mask | Unit::Color => 1.0,
        }
    }

    /// The clamp on the composed value.
    pub fn range(self) -> (f64, f64) {
        match (self, self.unit()) {
            (Self::Armor, _) => (1.0 / FIXED_ONE, 32768.0),
            (_, Unit::Factor) => (0.0, 32768.0),
            (_, Unit::Fixed) => (-32768.0, 32768.0),
            (_, Unit::Leptons) => (-16_777_216.0, 16_777_216.0),
            (_, Unit::Flag) => (0.0, 1.0),
            (_, Unit::Mask) => (0.0, IMMUNITY_MASK as f64),
            (_, Unit::Color) => (0.0, COLOR_MASK as f64),
        }
    }
}

/// One stat's module terms, folded onto the Phobos value.
#[derive(Debug, Clone, PartialEq)]
pub struct Terms {
    /// The sum of additions, in the property's unit.
    added: f64,
    /// In handle order.
    multipliers: Vec<f64>,
    /// The most recent override.
    replace: Option<f64>,
}

impl Terms {
    /// A Multiply modifier's factor, in handle order.
    pub fn multiply(&mut self, factor: f64) {
        self.multipliers.push(factor);
    }

    /// An Override modifier: the most recent one wins.
    pub fn override_with(&mut self, value: f64) {
        self.replace = Some(value);
    }

    /// The sum of the Add modifiers, in the property's unit.
    pub fn total_added(&mut self, added: f64) {
        self.added = added;
    }

    /// `replace`.
    pub fn replace(&self) -> Option<f64> {
        self.replace
    }

    pub const NONE: Self = Self {
        added: 0.0,
        multipliers: Vec::new(),
        replace: None,
    };

    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }

    pub fn apply(&self, stat: Stat, base: f64) -> f64 {
        let value = match self.replace {
            Some(value) => value,
            None => {
                let start = match stat.unit() {
                    Unit::Factor => base * (1.0 + self.added),
                    Unit::Fixed | Unit::Leptons | Unit::Flag | Unit::Mask | Unit::Color => {
                        base + self.added
                    }
                };
                self.multipliers
                    .iter()
                    .fold(start, |value, factor| value * factor)
            }
        };
        let (floor, ceiling) = stat.range();
        value.clamp(floor, ceiling)
    }
}

/// The derived per-object cache the engine owners read (see the module
/// documentation). Never saved: [`ModifierStore::refresh`] rebuilds it.
#[derive(Debug, Clone, PartialEq)]
pub struct ModifierTerms {
    stats: [Terms; Stat::COUNT],
    group_counts: BTreeMap<(ModuleSource, i32), usize>,
}

impl ModifierTerms {
    /// The terms composed from an object's modifiers.
    pub fn new(
        stats: [Terms; Stat::COUNT],
        group_counts: BTreeMap<(ModuleSource, i32), usize>,
    ) -> Self {
        Self {
            stats,
            group_counts,
        }
    }

    /// `group_counts`.
    pub fn group_counts(&self) -> &BTreeMap<(ModuleSource, i32), usize> {
        &self.group_counts
    }

    pub fn stat(&self, stat: Stat) -> &Terms {
        &self.stats[stat as usize]
    }

    /// `stat`'s terms on `base`; `None` when no modifier touches it.
    pub fn applied(&self, stat: Stat, base: f64) -> Option<f64> {
        let terms = self.stat(stat);
        (!terms.is_none()).then(|| terms.apply(stat, base))
    }
}

/// `ModifierOp` (appendix 8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ModifierOp {
    Add,
    Multiply,
    Override,
}

impl ModifierOp {
    /// From the ABI value, which the sandbox checked to be 0..=2.
    pub const fn from_abi(op: i32) -> Self {
        match op {
            0 => Self::Add,
            1 => Self::Multiply,
            _ => Self::Override,
        }
    }

    pub const fn abi(self) -> i64 {
        match self {
            Self::Add => 0,
            Self::Multiply => 1,
            Self::Override => 2,
        }
    }
}

/// The bits `ImmunityFlags` defines.
pub const IMMUNITY_MASK: i64 = 0x7F;

/// The bits a `TintColor` (`0xRRGGBB`) defines.
pub const COLOR_MASK: i64 = 0xFF_FFFF;

/// How a property's value reads and composes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// A `fixed` factor, base 1.0: additions scale it.
    Factor,
    /// A `fixed` amount, base 0: additions add.
    Fixed,
    /// Leptons, base 0.
    Leptons,
    /// A flag, 0 or 1.
    Flag,
    /// A bit mask, written only with `Override`.
    Mask,
    /// A `0xRRGGBB` colour, written only with `Override`.
    Color,
}

/// `1.0` in a `fixed` value (raw `I16F16`).
pub const FIXED_ONE: f64 = 65536.0;

/// The Phobos AttachEffect value this stage starts from. Range and crit
/// fold per weapon or warhead at their sites, so they start from the
/// identity here.
pub fn stat_phobos(stat: Stat, entity: &GameEntity) -> f64 {
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    match stat {
        Stat::Firepower => entity.phobos_stat_multipliers().firepower,
        Stat::Armor => entity.phobos_armor_multiplier(),
        Stat::Speed => entity.phobos_speed_multiplier(),
        Stat::Rof => entity.phobos_rof_multiplier(),
        // Phobos has no turn-rate effect.
        Stat::RangeMultiplier | Stat::CritMultiplier | Stat::Rot | Stat::BuildTime => 1.0,
        Stat::RangeExtra | Stat::CritExtraChance | Stat::DisableWeapons => 0.0,
        // Phobos' tints compose with the module tint where the draw
        // folds them (`lighting::custom_tint`), not here.
        Stat::TintColor | Stat::TintIntensity => 0.0,
        // Read through `GameEntity::immunity_flags`, which knows the type.
        Stat::Immunity => 0.0,
        Stat::Unkillable => flag(entity.phobos_unkillable()),
        Stat::Cloakable => flag(entity.phobos_cloakable()),
        Stat::ForceDecloak => flag(entity.phobos_force_decloak()),
    }
}
