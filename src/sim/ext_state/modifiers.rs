//! Modifiers (RFC 0001 section 6c, appendix 7.2 and 7.3): timed changes a
//! module puts on an object's modifiable property.
//!
//! [`ModifierStore`] is the one owner: it holds every modifier by handle,
//! expires them in the module phase, drops those of a removed object, and is
//! saved and hashed with the modules. Each object with modifiers carries
//! derived stats and counts by origin and group in [`ModifierTerms`] in
//! `Seldom`. The store rebuilds them on addition, removal, expiry and load.
//! Objects and properties without modifier terms keep their original stats.
//!
//! Wired properties and where they compose:
//! - `FirepowerMultiplier`: the Phobos `TechnoClass_FirepowerMultiplier`
//!   stage of FireAt's damage build (`0x006FE352`), which also feeds
//!   EstimateDamage and Phobos' bullet-init capture
//!   (`world_fire::firepower_stages`).
//! - `ArmorMultiplier`: the Phobos receive-damage armor divide
//!   (`TechnoClass_ReceiveDamage_ArmorMultiplier`, `0x00701966`), through
//!   `receiver_call::receiver_divisors` and EstimateDamage's divisors. As in
//!   Phobos it divides incoming damage; the warhead filters stay with Phobos'
//!   own effect types.
//! - `SpeedMultiplier`: the Phobos `FootClass_GetMovementSpeed_SpeedMultiplier`
//!   stage (`0x4DB218`) every mover's GetCurrentSpeed applies. Fly, Jumpjet
//!   and Rocket read their type speed instead (Fly `0x004CFE20`,
//!   `JumpjetSpeed=` linked at `0x0054AD30`, Rocket's type `Speed=`), where
//!   neither GetCurrentSpeed nor Phobos' stage reaches; VERA scales that
//!   type speed by the module modifiers alone ([`GameEntity::module_speed_factor`],
//!   base 1.0, truncated toward zero): Fly's paid speed each frame
//!   (`fly_process`), Jumpjet's speed cap and target speeds (`JumpjetSpeed=`,
//!   `jumpjet_flight`), Rocket's type speed. As on the ground the factor is
//!   the movement speed; Phobos' own speed effects keep not reaching them.
//!   Lead and range estimates that read Fly's speed (FireAt's lead, Hunter
//!   Seeker, aircraft release) keep the type speed.
//! - `ROFMultiplier`: the Phobos `TechnoClass_RearmDelay_ROF` factor
//!   (`0x006FD0B5`) GetROF multiplies `ROF=` by (`rof::RofQuery::ae_rof`).
//!   Phobos' `ROFMultiplier.ApplyOnCurrentTimer` is not applied: a modifier
//!   changes the next rearm, not a running one.
//! - `WeaponRangeMultiplier` and `WeaponRangeExtra` (leptons): Phobos'
//!   `WeaponTypeExt::GetRangeWithModifiers`
//!   (`attach_effect::range_with_attach_effects`), which every range reader
//!   asks: the multiplier after the effects' multipliers, the extra beside
//!   their summed extra range, then the floor at 0. The `-512` always-in-range
//!   sentinel is left alone.
//! - `CritMultiplier` and `CritExtraChance` (Phobos builds only, where crits
//!   exist): `WarheadTypeExt::GetCritChance`'s AttachEffect fold
//!   (`combat::crit`), the multiplier with the effects' multipliers and the
//!   extra chance beside theirs.
//! - `Unkillable` (Phobos builds only): the Phobos ReceiveDamage wrapper's
//!   Unkillable arm (`attach_effect::combat::apply_unkillable_clamp`).
//! - `Cloakable` and `ForceDecloak`: Phobos' `IsReadyToCloak_Wrapper` and
//!   `ShouldNotBeCloaked_Wrapper` terms (`world::techno_ai_cloak`). The base
//!   value is the Phobos effects' flag, so an `Override` of 0 does not take
//!   away the type's own `Cloakable=`.
//! - `DisableWeapons`: GetFireError answers Rearm at the Phobos hook
//!   `0x006FC0C5` (`combat::fire_error`). Phobos' own effect flag stays
//!   unwired there (its residual in `attach_effect::stats`), so it is not the
//!   base value; the open-topped transport check (`0x006FC5C7`) is not made.
//! - `ImmunityFlags` (preview): a mask, `Override` only, 0..=127. The most
//!   recent override replaces, bit by bit, the immunity each native gate
//!   computes (the type's flag, Ares' rank ability, an EMP type's
//!   `ImmuneToEMP=`); it can grant and take away. Without one every gate
//!   keeps its native answer ([`GameEntity::module_immune`]). Bits
//!   ([`Immunity`]) and their gates: 0 mind control (CanCapture's
//!   `ImmuneToPsionics=` gate, the Psychic Dominator's capture, Ares'
//!   permanent mind control and `Abductor.ChangeOwner`); 1 radiation
//!   (the receiver's Radiation gate, the radiation-field damage of foots and
//!   buildings); 2 poison and 3 psychic (the receiver's Poison and
//!   PsychicDamage gates); 4 chrono (`TemporalClass::CanWarpTarget` and the
//!   Chronosphere's `Warpable=` test); 5 EMP (Ares' EMP delivery); 6 berserk
//!   (the receiver's Psychedelic gate and GetFireError's gas test, both
//!   `ImmuneToPsionics=` natively and Ares' `ImmuneToBerserk=`). The read
//!   value starts from the type's flags ([`GameEntity::immunity_flags`]);
//!   `DamageIncoming` honours the mask where it pre-checks the gates.
//! - `ROTMultiplier` (preview): the body facing's rate (`+0x388`
//!   PrimaryFacing, the rate word `FacingClass::Set_ROT @ 0x004C9680`
//!   writes), by which Drive, Ship, Hover, Mech, Tunnel and Teleport turn
//!   and a turretless building aims. Event-driven, never read while turning:
//!   when a modifier on the property starts, is replaced, removed or
//!   expires, [`ModifierStore::refresh`] writes the native rate word scaled
//!   by the module factor (base 1.0, truncated toward zero, at least 1, at
//!   most `0x7FFF`; an instant rate, signed word <= 0, stays instant), and
//!   restores the exact native word when the last such modifier goes. The
//!   store keeps that native word while the property holds (`native_rots`,
//!   saved), and the engine's later type-rate writes on the body
//!   (conversion, a Carryall's drop) go through
//!   [`set_body_rot`], which updates it. A rate change during a
//!   turn is native `Set_ROT`: the turn keeps its start and its frame count,
//!   so it still ends when it would have, and the heading in between is
//!   resampled at the new rate (it jumps; a rate above the remaining arc
//!   shows the destination at once). Not reached: the turret
//!   (SecondaryFacing, whose rate `Facing_Update` rewrites from `ROT=` on
//!   each aim), Fly's turns (SecondaryFacing), Hover's steering facing,
//!   Jumpjet's flight facing and Walk's snapped body.
//! - `TintColor` (`0xRRGGBB`, `Override` only) and `TintIntensity`
//!   (`fixed`, `Add` only): the custom tint Phobos' `TechnoExt::
//!   UpdateTintValues` folds from shields and AttachEffects. The draw
//!   (`app::presentation::lighting::custom_tint`) ORs the colour's RGB565
//!   word into theirs and adds the intensity, the same for every viewer
//!   ([`GameEntity::module_tint`]). Nothing in the simulation reads it.
//!
//! Each stage starts from the Phobos AttachEffect product (1.0 without
//! Phobos), scales it by `1 + sum of additions` (an additive property:
//! adds the sum), multiplies in each module multiplier in handle order, as
//! Phobos multiplies in one more effect type's factor, and the most recent
//! override replaces the result. A module `Multiply` therefore lands
//! exactly where an equal Phobos effect does. The result is clamped to
//! `[0, 32768]` (armor: at least 2^-16, so the divide never reaches zero;
//! flags to `[0, 1]`), which only absurd module values reach. `Multiply`
//! operands are `fixed`; `Add` and `Override` operands are in the
//! property's own unit (`fixed`, leptons or a flag).
//!
//! Handles come from the module handle band
//! ([`super::MODULE_HANDLE_BIT`], `Simulation::allocate_module_handle`),
//! never from the objects' creation counter, so a modifier handle is a
//! kind-0 reference that never names an object and adding one renumbers
//! no object.
//!
//! Modifier events (appendix 4.3), bound to the target object:
//! `ModifierStart` after a modifier is added (`value` its property, `other`
//! its source), `ModifierStacks` when that addition raised the number of the
//! target's modifiers in the group (any origin; `value` the new number), and
//! `ModifierExpire` after expiry, `unmodify`, `RemoveModifiers` or a
//! same-group replacement. A removed object's modifiers go without events.
//!
//! House modifiers (RFC 0001 0.3.0): `BuildTimeMultiplier` is the one
//! house property; it takes a house reference and nothing else, every
//! other property an object. A house modifier's `target` is the house's
//! reference ([`super::house_ref`]), unique against every creation serial.
//! Its composed factor goes to the house's `HouseState` (the cache the
//! production owner reads, `module_build_time_factor`, Q16.16), and a change asks
//! the factory rate pass for that house again
//! (`refresh_module_house_rates`), as a power change does.
//! Its events are global, with the house in `house` and no subject.
//!
//! Residuals: `PowerOutage` takes no modifiers (it would have to compose
//! with the power owner's blackout timer, which several owners read);
//! `CritMultiplier`, `CritExtraChance` and `Unkillable` answer `Unsupported`
//! in a build without Phobos, whose owners are not compiled there.

use std::collections::BTreeMap;

use vera20k_wasm_ext_abi::triggers::{
    EVENT_MODIFIER_EXPIRE, EVENT_MODIFIER_STACKS, EVENT_MODIFIER_START,
};

use super::{ModuleEvent, ModuleSource};
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::{FrameEffects, Simulation};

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

    const fn abi(self) -> i64 {
        match self {
            Self::Add => 0,
            Self::Multiply => 1,
            Self::Override => 2,
        }
    }
}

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
pub(crate) enum Immunity {
    MindControl = 0,
    Radiation = 1,
    Poison = 2,
    Psychic = 3,
    Chrono = 4,
    Emp = 5,
    Berserk = 6,
}

/// The bits `ImmunityFlags` defines.
const IMMUNITY_MASK: i64 = 0x7F;

/// The bits a `TintColor` (`0xRRGGBB`) defines.
const COLOR_MASK: i64 = 0xFF_FFFF;

/// How a property's value reads and composes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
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

impl Stat {
    const COUNT: usize = 17;

    pub(super) fn from_property(name: &str) -> Option<Self> {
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

    pub(super) const fn property(self) -> &'static str {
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
    const fn wired(self) -> bool {
        true
    }

    const fn unit(self) -> Unit {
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
    fn scale(self) -> f64 {
        match self.unit() {
            Unit::Factor | Unit::Fixed => FIXED_ONE,
            Unit::Leptons | Unit::Flag | Unit::Mask | Unit::Color => 1.0,
        }
    }

    /// The clamp on the composed value.
    fn range(self) -> (f64, f64) {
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

    /// The Phobos AttachEffect value this stage starts from. Range and crit
    /// fold per weapon or warhead at their sites, so they start from the
    /// identity here.
    fn phobos(self, entity: &GameEntity) -> f64 {
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        match self {
            Self::Firepower => {
                entity.phobos_stat_multipliers().firepower * entity.kratos_ae_stats().firepower
            }
            Self::Armor => entity.phobos_armor_multiplier(),
            Self::Speed => entity.phobos_speed_multiplier(),
            Self::Rof => entity.phobos_rof_multiplier(),
            // Phobos has no turn-rate effect.
            Self::RangeMultiplier | Self::CritMultiplier | Self::Rot | Self::BuildTime => 1.0,
            Self::RangeExtra | Self::CritExtraChance | Self::DisableWeapons => 0.0,
            // Phobos' tints compose with the module tint where the draw
            // folds them (`lighting::custom_tint`), not here.
            Self::TintColor | Self::TintIntensity => 0.0,
            // Read through `GameEntity::immunity_flags`, which knows the type.
            Self::Immunity => 0.0,
            Self::Unkillable => flag(entity.phobos_unkillable()),
            Self::Cloakable => flag(entity.phobos_cloakable()),
            Self::ForceDecloak => flag(entity.phobos_force_decloak()),
        }
    }
}

/// `1.0` in a `fixed` value (raw `I16F16`).
const FIXED_ONE: f64 = 65536.0;

/// Most modifiers one module origin may hold at once (open question 13).
pub const MAX_MODIFIERS_PER_ORIGIN: usize = 4096;

/// One modifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Modifier {
    /// The modified object's creation serial, or a house's reference.
    pub target: u64,
    pub stat: Stat,
    pub op: ModifierOp,
    /// As supplied: raw `fixed` for the multipliers.
    pub value: i64,
    /// The frame whose module phase removes it; `None` for unlimited.
    pub expires: Option<u32>,
    /// Source object reference, or 0.
    pub source: i64,
    /// Exclusion group, 0 for none.
    pub group: i32,
    pub origin: ModuleSource,
}

/// Every modifier, by handle (insertion order: handles only grow).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ModifierStore {
    modifiers: BTreeMap<u64, Modifier>,
    /// The native body rate word of each object a `ROTMultiplier` modifier
    /// holds, by creation serial: what its body facing returns to when the
    /// last one goes (see the module documentation).
    #[serde(default)]
    native_rots: BTreeMap<u64, u16>,
}

/// `native`, a body rate word, scaled by a `ROTMultiplier` `factor`:
/// truncated toward zero into `1..=0x7FFF`; an instant word (signed <= 0)
/// and the factor 1.0 keep it bit for bit.
fn scaled_rate(native: u16, factor: f64) -> u16 {
    let signed = native as i16;
    if factor == 1.0 || signed <= 0 {
        return native;
    }
    ((f64::from(signed) * factor) as i32).clamp(1, i32::from(i16::MAX)) as u16
}

/// One stat's module terms, folded onto the Phobos value.
#[derive(Debug, Clone, PartialEq)]
struct Terms {
    /// The sum of additions, in the property's unit.
    added: f64,
    /// In handle order.
    multipliers: Vec<f64>,
    /// The most recent override.
    replace: Option<f64>,
}

impl Terms {
    const NONE: Self = Self {
        added: 0.0,
        multipliers: Vec::new(),
        replace: None,
    };

    fn is_none(&self) -> bool {
        *self == Self::NONE
    }

    fn apply(&self, stat: Stat, base: f64) -> f64 {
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
    fn stat(&self, stat: Stat) -> &Terms {
        &self.stats[stat as usize]
    }

    /// `stat`'s terms on `base`; `None` when no modifier touches it.
    fn applied(&self, stat: Stat, base: f64) -> Option<f64> {
        let terms = self.stat(stat);
        (!terms.is_none()).then(|| terms.apply(stat, base))
    }
}

impl GameEntity {
    fn module_terms(&self) -> Option<&ModifierTerms> {
        self.module_modifiers()
    }

    /// Active modifiers on this object from `origin` in `group`,
    /// including modifiers whose terms leave the stat unchanged.
    pub fn module_modifier_count(&self, origin: ModuleSource, group: i32) -> usize {
        self.module_terms()
            .and_then(|terms| terms.group_counts.get(&(origin, group)))
            .copied()
            .unwrap_or(0)
    }

    /// `stage` (the Phobos value for `stat`) with this object's module
    /// modifiers applied; `stage` itself when none touches `stat`.
    pub(crate) fn with_module_modifiers(&self, stat: Stat, stage: f64) -> f64 {
        self.module_terms()
            .and_then(|terms| terms.applied(stat, stage))
            .unwrap_or(stage)
    }

    /// A flag stage with this object's module modifiers applied.
    fn with_module_flag(&self, stat: Stat, phobos: bool) -> bool {
        match self.module_terms() {
            None => phobos,
            Some(terms) => terms
                .applied(stat, if phobos { 1.0 } else { 0.0 })
                .map_or(phobos, |value| value != 0.0),
        }
    }

    /// The firepower stage of FireAt's damage build: Phobos' AttachEffect
    /// product and the module modifiers.
    pub(crate) fn effect_firepower_multiplier(&self) -> f64 {
        self.with_module_modifiers(Stat::Firepower, Stat::Firepower.phobos(self))
    }

    /// The speed stage of GetCurrentSpeed: Phobos' AttachEffect product and
    /// the module modifiers.
    pub fn effect_speed_multiplier(&self) -> f64 {
        self.with_module_modifiers(Stat::Speed, self.phobos_speed_multiplier())
    }

    /// The module `SpeedMultiplier` alone, 1.0 without one: the factor Fly,
    /// Jumpjet and Rocket movement apply to their type speed, which no
    /// Phobos stage reaches (see the module documentation).
    pub(crate) fn module_speed_factor(&self) -> f64 {
        self.with_module_modifiers(Stat::Speed, 1.0)
    }

    /// A type speed in leptons per frame scaled by
    /// [`Self::module_speed_factor`], truncated toward zero: Fly's paid
    /// speed and Rocket's type speed. `speed` itself without a modifier.
    pub(crate) fn module_scaled_speed(&self, speed: i32) -> i32 {
        let factor = self.module_speed_factor();
        if factor == 1.0 {
            speed
        } else {
            (f64::from(speed) * factor) as i32
        }
    }

    /// GetROF's `ROF=` factor (`0x006FD0B5`): Phobos' AttachEffect product
    /// and the module modifiers.
    pub(crate) fn effect_rof_multiplier(&self) -> f64 {
        self.with_module_modifiers(Stat::Rof, self.phobos_rof_multiplier())
    }

    /// `Cloakable` from the active AttachEffects and the module modifiers.
    pub(crate) fn effect_cloakable(&self) -> bool {
        self.with_module_flag(Stat::Cloakable, self.phobos_cloakable())
    }

    /// `ForceDecloak` from the active AttachEffects and the module
    /// modifiers.
    pub(crate) fn effect_force_decloak(&self) -> bool {
        self.with_module_flag(Stat::ForceDecloak, self.phobos_force_decloak())
    }

    /// `Unkillable` from the active AttachEffects and the module modifiers.
    pub(crate) fn effect_unkillable(&self) -> bool {
        self.with_module_flag(Stat::Unkillable, self.phobos_unkillable())
    }

    /// A module `DisableWeapons` modifier holds.
    pub(crate) fn module_weapons_disabled(&self) -> bool {
        self.with_module_flag(Stat::DisableWeapons, false)
    }

    /// Whether this object is immune per `bit` of `ImmunityFlags`: `native`,
    /// the gate's own answer, unless a module override sets the mask.
    pub(crate) fn module_immune(&self, bit: Immunity, native: bool) -> bool {
        // Kratos `Immune` effects (ImmuneEffect.cpp / TechnoExt immunity hooks)
        // extend the object's own immunity with the folded flags.
        if let Some(immune) = self.kratos_ae_stats().immune.as_ref() {
            let kratos = match bit {
                Immunity::MindControl | Immunity::Berserk => immune.psionics,
                Immunity::Radiation => immune.radiation,
                Immunity::Poison => immune.poison,
                Immunity::Psychic => immune.psionic_weapons,
                Immunity::Chrono => immune.temporal,
                Immunity::Emp => immune.emp,
            };
            if kratos {
                return true;
            }
        }
        match self
            .module_terms()
            .and_then(|terms| terms.stat(Stat::Immunity).replace)
        {
            None => native,
            Some(mask) => ((mask as i64) >> (bit as u32)) & 1 != 0,
        }
    }

    /// The `ImmunityFlags` property: the type's immunities (`object`, this
    /// object's type), with Ares' rank abilities and EMP rules under Ares,
    /// or a module override.
    pub fn immunity_flags(
        &self,
        object: &crate::rules::object_type::ObjectType,
        rules: &RuleSet,
    ) -> i64 {
        let ares = rules.ares();
        let xp = self.veterancy.raw();
        let rank = object.promotion_abilities().filter(|_| ares);
        let mind_control = object.immune_to_psionics
            || rank.is_some_and(|abilities| abilities.psionics_immune(xp));
        let native = [
            (Immunity::MindControl, mind_control),
            (
                Immunity::Radiation,
                object.immune_to_radiation
                    || rank.is_some_and(|abilities| abilities.rad_immune(xp)),
            ),
            (
                Immunity::Poison,
                object.immune_to_poison
                    || rank.is_some_and(|abilities| abilities.poison_immune(xp)),
            ),
            (
                Immunity::Psychic,
                object.immune_to_psionic_weapons
                    || rank.is_some_and(|abilities| abilities.psionic_weapon_immune(xp)),
            ),
            (
                Immunity::Chrono,
                !object.warpable
                    || (rules.ares_form()
                        && object
                            .promotion_abilities()
                            .is_some_and(|abilities| abilities.unwarpable(xp))),
            ),
            (Immunity::Emp, ares && self.ares_emp_immune(object, rules)),
            (
                Immunity::Berserk,
                if ares {
                    object
                        .techno_combat()
                        .combat()
                        .immune_to_berserk(mind_control)
                } else {
                    mind_control
                },
            ),
        ];
        native
            .into_iter()
            .filter(|&(bit, immune)| self.module_immune(bit, immune))
            .fold(0, |mask, (bit, _)| mask | (1 << (bit as u32)))
    }

    /// The module range terms: the multiplier and the extra leptons, or
    /// `None` when no modifier touches either.
    pub(crate) fn module_range_terms(&self) -> Option<(f64, i32)> {
        let terms = self.module_terms()?;
        let multiplier = terms.applied(Stat::RangeMultiplier, 1.0);
        let extra = terms.applied(Stat::RangeExtra, 0.0);
        if multiplier.is_none() && extra.is_none() {
            return None;
        }
        Some((
            multiplier.unwrap_or(1.0),
            extra.map_or(0, |extra| extra as i32),
        ))
    }

    /// The module crit terms: the chance multiplier and the extra chance,
    /// or `None` when no modifier touches either.
    pub(crate) fn module_crit_terms(&self) -> Option<(f64, f64)> {
        let terms = self.module_terms()?;
        let multiplier = terms.applied(Stat::CritMultiplier, 1.0);
        let extra = terms.applied(Stat::CritExtraChance, 0.0);
        if multiplier.is_none() && extra.is_none() {
            return None;
        }
        Some((multiplier.unwrap_or(1.0), extra.unwrap_or(0.0)))
    }

    /// The module tint (appendix 7.2 `TintColor`, `TintIntensity`): the
    /// most recent colour override as `[R, G, B]` (black without one) and
    /// the summed intensity, 1.0 = full. `None` when no modifier touches
    /// either. The same for every viewer: the draw folds it into the custom
    /// tint beside Phobos' shields and AttachEffects.
    pub fn module_tint(&self) -> Option<([u8; 3], f64)> {
        let terms = self.module_terms()?;
        let color = terms.applied(Stat::TintColor, 0.0);
        let intensity = terms.applied(Stat::TintIntensity, 0.0);
        if color.is_none() && intensity.is_none() {
            return None;
        }
        let rgb = color.map_or(0, |color| color as u32);
        Some((
            [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8],
            intensity.unwrap_or(0.0),
        ))
    }

    /// A wired property's effective value, raw: `fixed` for factors and
    /// amounts, leptons, or 0/1 for a flag.
    pub fn effective_stat(&self, stat: Stat) -> i64 {
        let value = self.with_module_modifiers(stat, stat.phobos(self));
        (value * stat.scale()).round() as i64
    }
}

/// Modifiers a store operation took away, with their handles.
pub(super) type Removed = Vec<(u64, Modifier)>;

impl ModifierStore {
    pub fn is_empty(&self) -> bool {
        self.modifiers.is_empty()
    }

    pub fn get(&self, handle: u64) -> Option<&Modifier> {
        self.modifiers.get(&handle)
    }

    /// Handles from `after` on, in insertion order.
    pub fn handles_from(&self, after: u64) -> impl Iterator<Item = u64> + '_ {
        self.modifiers.range(after..).map(|(handle, _)| *handle)
    }

    /// The highest live handle in `range`.
    pub(super) fn last_handle_in(&self, range: std::ops::RangeInclusive<u64>) -> Option<u64> {
        self.modifiers
            .range(range)
            .next_back()
            .map(|(handle, _)| *handle)
    }

    /// Every modifier with its handle, in insertion order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (u64, &Modifier)> + '_ {
        self.modifiers.iter().map(|(handle, m)| (*handle, m))
    }

    /// How many modifiers `target` holds in `group`, of any origin.
    pub(super) fn group_count(&self, target: u64, group: i32) -> usize {
        self.modifiers
            .values()
            .filter(|m| m.target == target && m.group == group)
            .count()
    }

    /// Takes the modifiers `keep` refuses out of the store, in handle order.
    fn take(&mut self, keep: impl Fn(&Modifier) -> bool) -> Removed {
        let handles: Vec<u64> = self
            .modifiers
            .iter()
            .filter(|&(_, m)| !keep(m))
            .map(|(handle, _)| *handle)
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| self.modifiers.remove(&handle).map(|m| (handle, m)))
            .collect()
    }

    /// `RemoveModifiers` (appendix 5.3): drops the modifiers `origin` put on
    /// `target` in `group`, only those of `stat` when given.
    pub(super) fn remove_group(
        &mut self,
        entities: &mut EntityStore,
        houses: &mut Houses,
        target: u64,
        origin: ModuleSource,
        group: i32,
        stat: Option<Stat>,
    ) -> Removed {
        let removed = self.take(|m| {
            !(m.target == target
                && m.origin == origin
                && m.group == group
                && stat.is_none_or(|stat| m.stat == stat))
        });
        if !removed.is_empty() {
            self.refresh(entities, houses, target);
        }
        removed
    }

    /// Adds `modifier` as `handle`, replacing the member of its group that
    /// the same origin put on the same object. `None`, and nothing changed,
    /// when the origin holds its quota; else the replaced modifiers.
    pub(super) fn insert(
        &mut self,
        entities: &mut EntityStore,
        houses: &mut Houses,
        handle: u64,
        modifier: Modifier,
    ) -> Option<Removed> {
        let (origin, target, group) = (modifier.origin, modifier.target, modifier.group);
        let replaces = move |m: &Modifier| {
            group != 0 && m.origin == origin && m.target == target && m.group == group
        };
        let held = self
            .modifiers
            .values()
            .filter(|&m| m.origin == origin && !replaces(m))
            .count();
        if held >= MAX_MODIFIERS_PER_ORIGIN {
            return None;
        }
        let replaced = self.take(|m| !replaces(m));
        self.modifiers.insert(handle, modifier);
        self.refresh(entities, houses, target);
        Some(replaced)
    }

    /// Removes one modifier; `None` when none has that handle.
    pub(super) fn remove(
        &mut self,
        entities: &mut EntityStore,
        houses: &mut Houses,
        handle: u64,
    ) -> Option<Modifier> {
        let removed = self.modifiers.remove(&handle)?;
        self.refresh(entities, houses, removed.target);
        Some(removed)
    }

    /// Removes the modifiers whose time is up at `frame`, in handle order.
    pub(super) fn expire(
        &mut self,
        entities: &mut EntityStore,
        houses: &mut Houses,
        frame: u32,
    ) -> Removed {
        let removed = self.take(|m| m.expires.is_none_or(|at| at > frame));
        let mut touched: Vec<u64> = removed.iter().map(|(_, m)| m.target).collect();
        touched.sort_unstable();
        touched.dedup();
        for target in touched {
            self.refresh(entities, houses, target);
        }
        removed
    }

    /// Drops a removed object's modifiers.
    pub(super) fn forget_object(&mut self, target: u64) {
        self.modifiers.retain(|_, m| m.target != target);
        self.native_rots.remove(&target);
    }

    /// Rebuilds every object's cache, after a load. The body rates it
    /// writes are the saved ones: the saved native word scaled again.
    pub(crate) fn refresh_all(&mut self, entities: &mut EntityStore, houses: &mut Houses) {
        let mut targets: Vec<u64> = self.modifiers.values().map(|m| m.target).collect();
        targets.sort_unstable();
        targets.dedup();
        for target in targets {
            self.refresh(entities, houses, target);
        }
    }

    /// Recomputes `target`'s cache from its modifiers, then its body rate
    /// ([`Self::apply_rot`]).
    fn refresh(&mut self, entities: &mut EntityStore, houses: &mut Houses, target: u64) {
        if let Some(house) = house_target(target) {
            self.refresh_house(houses, house, target);
            return;
        }
        let Some((entity, body_facing)) = entities.get_mut_with_body_facing(target) else {
            return;
        };
        let mut stats: [Terms; Stat::COUNT] = std::array::from_fn(|_| Terms::NONE);
        let mut added = [0i64; Stat::COUNT];
        let mut group_counts = BTreeMap::new();
        for modifier in self.modifiers.values().filter(|m| m.target == target) {
            *group_counts
                .entry((modifier.origin, modifier.group))
                .or_default() += 1;
            let slot = modifier.stat as usize;
            let own = modifier.value as f64 / modifier.stat.scale();
            match modifier.op {
                ModifierOp::Add => added[slot] = added[slot].saturating_add(modifier.value),
                ModifierOp::Multiply => stats[slot]
                    .multipliers
                    .push(modifier.value as f64 / FIXED_ONE),
                ModifierOp::Override => stats[slot].replace = Some(own),
            }
        }
        for ((terms, added), scale) in stats.iter_mut().zip(added).zip(ALL_STATS.map(Stat::scale)) {
            terms.added = added as f64 / scale;
        }
        let rot_held = !stats[Stat::Rot as usize].is_none();
        entity.set_module_modifiers((!group_counts.is_empty()).then(|| {
            Box::new(ModifierTerms {
                stats,
                group_counts,
            })
        }));
        self.apply_rot(entity, body_facing, target, rot_held);
    }

    /// Recomposes house `index`'s `BuildTimeMultiplier` (target `target`)
    /// into its `HouseState`, in Q16.16 integers as the composition rule
    /// reads (RFC 6c): 1 + the additions, times each multiplier in handle
    /// order (truncated), or the latest override; clamped to 0..32768.
    /// `None` once no modifier touches it.
    fn refresh_house(&mut self, houses: &mut Houses, index: usize, target: u64) {
        const ONE: i64 = 1 << 16;
        let mut touched = false;
        let mut added = 0i64;
        let mut multipliers = Vec::new();
        let mut replace = None;
        for modifier in self.modifiers.values().filter(|m| m.target == target) {
            touched = true;
            match modifier.op {
                ModifierOp::Add => added = added.saturating_add(modifier.value),
                ModifierOp::Multiply => multipliers.push(modifier.value),
                ModifierOp::Override => replace = Some(modifier.value),
            }
        }
        let factor = touched.then(|| {
            replace
                .unwrap_or_else(|| {
                    multipliers
                        .iter()
                        .fold(ONE.saturating_add(added), |value, m| {
                            (i128::from(value) * i128::from(*m) >> 16)
                                .clamp(0, i128::from(32768 * ONE))
                                as i64
                        })
                })
                .clamp(0, 32768 * ONE)
        });
        let Some(owner) = houses.order().get(index).copied() else {
            return;
        };
        if let Some(house) = houses.get_mut(&owner) {
            house.set_module_build_time(factor);
        }
    }

    /// The composed module `BuildTimeMultiplier` of house `index`, raw
    /// `fixed`: 1.0 without a modifier.
    pub fn house_build_time(houses: &Houses, index: usize) -> i64 {
        houses
            .order()
            .get(index)
            .and_then(|owner| houses.get(owner))
            .map_or(1 << 16, |house| house.module_build_time_factor())
    }

    /// The `ROTMultiplier` write after `target`'s terms changed: while the
    /// property holds, the native word (taken from the body the first time)
    /// scaled; when it stops, the native word back.
    fn apply_rot(
        &mut self,
        entity: &GameEntity,
        body_facing: &mut crate::sim::movement::FacingClass,
        target: u64,
        rot_held: bool,
    ) {
        if !rot_held {
            if let Some(native) = self.native_rots.remove(&target) {
                body_facing.set_rate_word(native);
            }
            return;
        }
        let native = *self
            .native_rots
            .entry(target)
            .or_insert_with(|| body_facing.rot_per_frame());
        let factor = entity.with_module_modifiers(Stat::Rot, 1.0);
        body_facing.set_rate_word(scaled_rate(native, factor));
    }

    /// `Set_ROT` from a type `ROT=` on `id`'s body facing, through the
    /// module `ROTMultiplier`: the native word without one.
    fn set_body_rot(&mut self, entities: &mut EntityStore, id: u64, rot: i32) {
        let Some((entity, body_facing)) = entities.get_mut_with_body_facing(id) else {
            return;
        };
        body_facing.set_rot(rot);
        if let Some(native) = self.native_rots.get_mut(&id) {
            *native = body_facing.rot_per_frame();
            let factor = entity.with_module_modifiers(Stat::Rot, 1.0);
            body_facing.set_rate_word(scaled_rate(*native, factor));
        }
    }
}

/// The house array index a modifier target names, `None` for an object.
fn house_target(target: u64) -> Option<usize> {
    let reference = i64::try_from(target).ok()?;
    (reference & super::HOUSE_REF_BIT != 0).then(|| (reference & !super::HOUSE_REF_BIT) as usize)
}

/// Every [`Stat`], in discriminant order.
const ALL_STATS: [Stat; Stat::COUNT] = [
    Stat::Firepower,
    Stat::Armor,
    Stat::Speed,
    Stat::Rof,
    Stat::RangeMultiplier,
    Stat::RangeExtra,
    Stat::CritMultiplier,
    Stat::CritExtraChance,
    Stat::Unkillable,
    Stat::Cloakable,
    Stat::ForceDecloak,
    Stat::DisableWeapons,
    Stat::Immunity,
    Stat::Rot,
    Stat::TintColor,
    Stat::TintIntensity,
    Stat::BuildTime,
];

impl Modifier {
    /// A modifier's property (appendix 7.3), at `frame`.
    pub fn property(&self, name: &str, frame: u32) -> Option<i64> {
        Some(match name {
            "Target" => self.target as i64,
            "Property" => i64::from(vera20k_wasm_ext_abi::property_id(self.stat.property())?),
            "Op" => self.op.abi(),
            "Value" => self.value,
            "Remaining" => self
                .expires
                .map_or(-1, |at| i64::from(at.saturating_sub(frame))),
            "Source" => self.source,
            "Group" => i64::from(self.group),
            "Origin" => self.origin.tag() as i64,
            _ => return None,
        })
    }

    /// Its event record on the target object: `modifier` the handle,
    /// `value` the property, `other` the source.
    /// A house modifier's record is global, with the house in `house`.
    fn event(&self, kind: i32, handle: u64) -> ModuleEvent {
        let house = house_target(self.target);
        ModuleEvent {
            modifier: handle,
            other: u64::try_from(self.source).unwrap_or(0),
            value: vera20k_wasm_ext_abi::property_id(self.stat.property()).map_or(-1, i64::from),
            house: house.and_then(|index| u32::try_from(index).ok()),
            ..ModuleEvent::new(kind, if house.is_some() { 0 } else { self.target })
        }
    }
}

/// The engine's type-rate write on an object's body facing after
/// construction (`Set_ROT @ 0x004C9680` with a type's `ROT=`): Ares'
/// type conversion and a Carryall's drop. A module `ROTMultiplier` on
/// the object scales the new native rate; without one this is
/// `set_rot` itself. The class constructor's write
/// ([`GameEntity::set_body_facing_rot`]) needs no module: a new object
/// holds no modifier.
pub(crate) fn set_body_rot(
    entities: &mut EntityStore,
    ext_modules: &mut ExtModules,
    id: u64,
    rot: i32,
) {
    ext_modules.modifiers.set_body_rot(&mut *entities, id, rot);
}

/// `HouseClass::RecalcFactoryRates @ 0x004CA6E0` for house `index`
/// after its module `BuildTimeMultiplier` changed, as the power pass
/// calls it after a power change: every build of the house takes its
/// new rate at once, the running step keeps its armed timer.
pub(super) fn refresh_module_house_rates(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    houses: &Houses,
    power_states: &PowerStates,
    rules: &RuleSet,
    index: usize,
) {
    let Some(owner) = houses.order().get(index).copied() else {
        return;
    };
    crate::sim::production::refresh_factory_rates_for_house(
        entities,
        interner,
        &mut *production,
        houses,
        power_states,
        rules,
        owner,
    );
}

/// [`refresh_module_house_rates`] for each house a removed
/// modifier in `removed` was on.
pub(super) fn refresh_rates_after_removal(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    houses_owner: &Houses,
    power_states: &PowerStates,
    rules: &RuleSet,
    removed: &[(u64, Modifier)],
) {
    let mut houses: Vec<usize> = removed
        .iter()
        .filter_map(|(_, m)| house_target(m.target))
        .collect();
    houses.sort_unstable();
    houses.dedup();
    for house in houses {
        refresh_module_house_rates(
            entities,
            interner,
            production,
            houses_owner,
            power_states,
            rules,
            house,
        );
    }
}

impl Simulation {
    /// `modify` (RFC 0001 6c): adds `modifier` under a new handle and
    /// refreshes the rates it and the modifiers of its group it replaced
    /// touch. Then `ModifierExpired` for those, `ModifierStart`, and
    /// `ModifierStacks` from the group as the start's triggers left it.
    /// `None` when the store refuses it (its origin holds too many; the
    /// handle is drawn either way) or the frame has no handle left
    /// ([`Simulation::allocate_module_handle`]).
    pub fn add_module_modifier(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        modifier: Modifier,
    ) -> Option<u64> {
        let (target, group) = (modifier.target, modifier.group);
        let before = self.ext_modules.modifiers().group_count(target, group);
        let handle = self.allocate_module_handle()?;
        let replaced = self.ext_modules.modifiers_mut().insert(
            &mut self.substrate.entities,
            &mut self.houses,
            handle,
            modifier,
        )?;
        if let Some(house) = house_target(target) {
            refresh_module_house_rates(
                &self.substrate.entities,
                &self.interner,
                &mut self.production,
                &self.houses,
                &self.power_states,
                rules,
                house,
            );
        }
        self.end_module_modifiers(rules, frame_effects, &replaced);
        if let Some((modifier, start)) =
            ModuleEvent::modifier_started(self.ext_modules.modifiers(), handle)
        {
            self.raise_module_event(rules, frame_effects, start);
            if let Some(stacks) = ModuleEvent::modifier_stacks(
                &self.trigger_runtime,
                self.ext_modules.modifiers(),
                &modifier,
                handle,
                before,
            ) {
                self.raise_module_event(rules, frame_effects, stacks);
            }
        }
        Some(handle)
    }

    /// `unmodify`: removes modifier `handle` as if it expired. `false` when
    /// there is none.
    pub fn remove_module_modifier(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
    ) -> bool {
        let Some(removed) = self.ext_modules.modifiers_mut().remove(
            &mut self.substrate.entities,
            &mut self.houses,
            handle,
        ) else {
            return false;
        };
        self.end_module_modifiers(rules, frame_effects, &[(handle, removed)]);
        true
    }

    /// The RemoveModifiers action: `origin`'s modifiers in `group` on
    /// `target` (an object's creation serial or a house's reference), of
    /// `stat` alone when given, end as if they expired.
    pub fn remove_module_modifier_group(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        target: u64,
        origin: ModuleSource,
        group: i32,
        stat: Option<Stat>,
    ) {
        let removed = self.ext_modules.modifiers_mut().remove_group(
            &mut self.substrate.entities,
            &mut self.houses,
            target,
            origin,
            group,
            stat,
        );
        self.end_module_modifiers(rules, frame_effects, &removed);
    }

    /// The module phase's start: the modifiers due this frame expire.
    pub fn expire_module_modifiers(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if self.ext_modules.modifiers().is_empty() {
            return;
        }
        let frame = self.session.binary_frame();
        let expired = self.ext_modules.modifiers_mut().expire(
            &mut self.substrate.entities,
            &mut self.houses,
            frame,
        );
        self.end_module_modifiers(rules, frame_effects, &expired);
    }

    /// Every house's builds take the rates the live production rules and the
    /// module modifiers now give, once after the phase's live rule writes.
    pub(super) fn refresh_house_build_rates(&mut self, rules: &RuleSet) {
        for index in 0..self.houses.order().len() {
            refresh_module_house_rates(
                &self.substrate.entities,
                &self.interner,
                &mut self.production,
                &self.houses,
                &self.power_states,
                rules,
                index,
            );
        }
    }

    /// After modifiers leave the store: the house rates they set are
    /// refreshed and each raises `ModifierExpired`.
    fn end_module_modifiers(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        removed: &[(u64, Modifier)],
    ) {
        refresh_rates_after_removal(
            &self.substrate.entities,
            &self.interner,
            &mut self.production,
            &self.houses,
            &self.power_states,
            rules,
            removed,
        );
        for event in ModuleEvent::modifiers_expired(removed) {
            self.raise_module_event(rules, frame_effects, event);
        }
    }
}

impl ModuleEvent {
    /// `ModifierExpire` for each modifier in `removed`, in handle order.
    /// Whoever took them out of the store raises each
    /// (`Simulation::raise_module_event`): the module phase's expiry,
    /// `modify`'s same-group replacement, `unmodify` and `RemoveModifiers`.
    #[must_use = "raise each (Simulation::raise_module_event)"]
    pub(super) fn modifiers_expired<'a>(
        removed: &'a [(u64, Modifier)],
    ) -> impl Iterator<Item = Self> + use<'a> {
        removed
            .iter()
            .map(|(handle, modifier)| modifier.event(EVENT_MODIFIER_EXPIRE, *handle))
    }

    /// `ModifierStart` for the modifier just added as `handle`, with that
    /// modifier as the store holds it then; `None` once it is gone.
    /// `modify` raises it after the `ModifierExpire` of the modifiers it
    /// replaced (`Simulation::raise_module_event`), then
    /// [`Self::modifier_stacks`] for the same modifier.
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(super) fn modifier_started(
        modifiers: &ModifierStore,
        handle: u64,
    ) -> Option<(Modifier, Self)> {
        let modifier = modifiers.get(handle).cloned()?;
        let event = modifier.event(EVENT_MODIFIER_START, handle);
        Some((modifier, event))
    }

    /// `ModifierStacks` for `modifier`, added as `handle`, when its group on
    /// the target grew from `before`, counted after its `ModifierStart`
    /// raise (whose triggers may change the group); `None` without a
    /// listener. `modify` raises it (`Simulation::raise_module_event`).
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(super) fn modifier_stacks(
        trigger_runtime: &TriggerRuntime,
        modifiers: &ModifierStore,
        modifier: &Modifier,
        handle: u64,
        before: usize,
    ) -> Option<Self> {
        if modifier.group == 0 || !trigger_runtime.module_listens(EVENT_MODIFIER_STACKS) {
            return None;
        }
        let count = modifiers.group_count(modifier.target, modifier.group);
        (count > before).then(|| Self {
            value: count as i64,
            ..modifier.event(EVENT_MODIFIER_STACKS, handle)
        })
    }
}
