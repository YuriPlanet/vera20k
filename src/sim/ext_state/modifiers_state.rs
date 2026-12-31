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
    /// The weapon in slot 0 (0.6.14), a weapon's rules index.
    PrimaryWeapon,
    /// The weapon in slot 1.
    SecondaryWeapon,
    DisableTargeting,
    Selectable,
    IgnoreOrders,
    Targetable,
    /// The turret's rest direction, in `Facing` units from the hull's.
    TurretIdleFacing,
    /// How far the turret turns to either side of the hull.
    TurretTurnLimit,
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
    pub const COUNT: usize = 25;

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
            "PrimaryWeapon" => Self::PrimaryWeapon,
            "SecondaryWeapon" => Self::SecondaryWeapon,
            "DisableTargeting" => Self::DisableTargeting,
            "Selectable" => Self::Selectable,
            "IgnoreOrders" => Self::IgnoreOrders,
            "Targetable" => Self::Targetable,
            "TurretIdleFacing" => Self::TurretIdleFacing,
            "TurretTurnLimit" => Self::TurretTurnLimit,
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
            Self::PrimaryWeapon => "PrimaryWeapon",
            Self::SecondaryWeapon => "SecondaryWeapon",
            Self::DisableTargeting => "DisableTargeting",
            Self::Selectable => "Selectable",
            Self::IgnoreOrders => "IgnoreOrders",
            Self::Targetable => "Targetable",
            Self::TurretIdleFacing => "TurretIdleFacing",
            Self::TurretTurnLimit => "TurretTurnLimit",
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
            Self::Unkillable
            | Self::Cloakable
            | Self::ForceDecloak
            | Self::DisableWeapons
            | Self::DisableTargeting
            | Self::Selectable
            | Self::IgnoreOrders
            | Self::Targetable => Unit::Flag,
            Self::Immunity => Unit::Mask,
            Self::TintColor => Unit::Color,
            Self::PrimaryWeapon | Self::SecondaryWeapon => Unit::Weapon,
            Self::TurretIdleFacing | Self::TurretTurnLimit => Unit::Angle,
        }
    }

    /// Whether a module may put `op` with `value` on this property: a mask
    /// takes only an `Override` of its defined bits, a colour only an
    /// `Override` of `0xRRGGBB`, `TintIntensity` only an `Add`, and the
    /// 0.6.14 properties only an `Override` of a value they define
    /// (appendix 7.2). Whether the rules hold the weapon is the host's check.
    pub fn admits(self, op: ModifierOp, value: i64) -> bool {
        match (self, self.unit()) {
            (_, Unit::Mask) => op == ModifierOp::Override && value & !IMMUNITY_MASK == 0,
            (_, Unit::Color) => op == ModifierOp::Override && value & !COLOR_MASK == 0,
            (Self::TintIntensity, _) => op == ModifierOp::Add,
            (_, Unit::Weapon) => op == ModifierOp::Override && u32::try_from(value).is_ok(),
            (Self::TurretTurnLimit, _) => {
                op == ModifierOp::Override && (0..=TURRET_FREE).contains(&value)
            }
            (_, Unit::Angle) => op == ModifierOp::Override && (0..=0xFF).contains(&value),
            (
                Self::DisableTargeting | Self::Selectable | Self::IgnoreOrders | Self::Targetable,
                _,
            ) => op == ModifierOp::Override && matches!(value, 0 | 1),
            _ => true,
        }
    }

    /// One unit of the property in its raw module value.
    pub fn scale(self) -> f64 {
        match self.unit() {
            Unit::Factor | Unit::Fixed => FIXED_ONE,
            Unit::Leptons | Unit::Flag | Unit::Mask | Unit::Color | Unit::Weapon | Unit::Angle => {
                1.0
            }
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
            (_, Unit::Weapon) => (0.0, u32::MAX as f64),
            // -1: no rest direction.
            (_, Unit::Angle) => (-1.0, 255.0),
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
                    Unit::Fixed
                    | Unit::Leptons
                    | Unit::Flag
                    | Unit::Mask
                    | Unit::Color
                    | Unit::Weapon
                    | Unit::Angle => base + self.added,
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

/// The `TurretTurnLimit` that limits nothing: half a circle to either side.
pub const TURRET_FREE: i64 = 128;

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
    /// A weapon's rules index, written only with `Override`.
    Weapon,
    /// A `Facing` angle, 256 to the circle, written only with `Override`.
    Angle,
}

/// `1.0` in a `fixed` value (raw `I16F16`).
pub const FIXED_ONE: f64 = 65536.0;

/// The Phobos AttachEffect value this stage starts from. Range and crit
/// fold per weapon or warhead at their sites, so they start from the
/// identity here.
pub fn stat_phobos(stat: Stat, entity: &GameEntity) -> f64 {
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    match stat {
        Stat::Firepower => {
            entity.phobos_stat_multipliers().firepower * entity.kratos_ae_stats().firepower
        }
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
        Stat::DisableTargeting | Stat::IgnoreOrders => 0.0,
        Stat::Selectable | Stat::Targetable => 1.0,
        // The type's weapon is read through `combat_weapon::own_weapon`.
        Stat::PrimaryWeapon | Stat::SecondaryWeapon => -1.0,
        // No rest direction of its own: the turret goes back to the hull's
        // heading or looks at the move destination.
        Stat::TurretIdleFacing => -1.0,
        Stat::TurretTurnLimit => TURRET_FREE as f64,
    }
}

/// How module modifiers hold a unit's turret
/// ([`GameEntity::module_turret`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModuleTurret {
    pub rest: Option<u16>,
    pub limit: Option<u16>,
}

impl ModuleTurret {
    /// `facing`, or the limit's edge nearer to it when it lies outside.
    pub fn within(self, hull: u16, facing: u16) -> u16 {
        let Some(limit) = self.limit else {
            return facing;
        };
        let off = i32::from(facing.wrapping_sub(hull) as i16);
        let limit = i32::from(limit);
        hull.wrapping_add(off.clamp(-limit, limit) as u16)
    }

    /// Where a turret at `current` turns next for `desired`: the direction
    /// [`Self::within`] the limit, by way of the hull's heading when the
    /// short way round would leave the limit.
    pub fn aim(self, hull: u16, current: u16, desired: u16) -> u16 {
        let to = self.within(hull, desired);
        if self.limit.is_none() {
            return to;
        }
        let off = |facing: u16| i32::from(facing.wrapping_sub(hull) as i16);
        if (off(to) - off(current)).abs() > i32::from(i16::MAX) {
            hull
        } else {
            to
        }
    }
}
