//! Modifiers (RFC 0001 section 6c, appendix 7.2 and 7.3): timed changes a
//! module puts on an object's modifiable property.
//!
//! [`ModifierStore`] is the one owner: it holds every modifier by handle,
//! expires them in the module phase, drops those of a removed object, and is
//! saved and hashed with the modules. Each object with modifiers carries
//! derived stats and counts by origin and group in [`ModifierTerms`]. The
//! store rebuilds them on addition, removal, expiry and load.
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
//!   the movement speed. With Phobos on, its own speed effects reach Fly's paid
//!   speed (`fly_process::paid_fly_speed`, `0x4CDA78`) and `JumpjetSpeed=`
//!   (`0x54D138`) too, through `foot_speed::phobos_speed_factor`, which leaves
//!   the module modifiers out. The speed of a bomb released in level flight
//!   (`0x415F5C`) gets the Phobos effects but no module modifier. Hunter
//!   Seeker's range estimate keeps the type speed.
//!   FireAt's lead asks the target's GetCurrentSpeed.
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
//!   (conversion, a Carryall's drop, Phobos' Magnetron lift and its end) go
//!   through [`set_body_rot`], which updates it. A rate change during a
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
//! - `PrimaryWeapon` and `SecondaryWeapon` (0.6.14): the weapon GetWeapon
//!   answers for the object's own slot 0 or 1 at every rank
//!   (`combat_weapon::own_weapon`), so SelectWeapon, range, targeting,
//!   GetFireError and FireAt read one weapon. The slot keeps its FLH. A
//!   building upgrade's or occupant's weapon still comes first; a gattling
//!   or gunner type's slots past 1 keep theirs. The managers a type gets at
//!   construction (capture, temporal, parasite, spawn, airstrike) stay the
//!   type's: a weapon that needs one the object lacks does nothing with it.
//! - `DisableTargeting` (0.6.14): Greatest_Threat
//!   (`combat::greatest_threat`) answers no target and ShouldRetaliate no.
//!   Orders, scripts and modules still assign targets, and a target held
//!   already stays.
//! - `Targetable` (0.6.14): 0 makes GetFireError against the object answer
//!   ILLEGAL (`combat::fire_error`), so scans skip it, nothing fires at it
//!   and holders drop it within 16 frames. The attack cursor needs it too.
//! - `Selectable` (0.6.14): 0 refuses CanBeSelected
//!   (`world_commands::selection`) and takes the object out of the selection
//!   when it starts.
//! - `IgnoreOrders` (0.6.14): IsControllable answers no to the player's
//!   input, and the command receiver refuses every order that names the
//!   object as its actor (`Simulation::apply_command`), a module's too, with
//!   `RefuseReason.IgnoresOrders`. Trigger actions, scripts and module
//!   actions still move it.
//! - `TurretIdleFacing` and `TurretTurnLimit` (0.6.14): Facing_Update of a
//!   unit with a turret (`movement::turret`). The first is where an idle
//!   turret rests, from the hull's heading, instead of the hull's heading or
//!   the move destination. The second keeps the turret within that angle of
//!   the hull: aims are cut to it, a turning hull carries the turret along,
//!   and a standing unit whose target lies outside turns its hull.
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
//!
//! Round31 contract note (no semantic change to existing modifier props):
//! the properties with real Host modifier terms are the wired ones listed
//! above; those stages are the module/Phobos composition only, not the full
//! native effective multiplier (the Round31 StandardPlayer `Effective*`
//! properties compose additionally with crate levels, Ares/Phobos attached
//! stages and other native owners as documented at their handlers). The seven
//! appendix 7.2 properties `TargetPriorityMultiplier`, `DamageReceivedExtra`,
//! `ReflectDamagePercent`, `RevengeWeapon`, `PenetratesForceShield`,
//! `LaserTrailType` and `PowerOutage` have no Host modifier handler: they are
//! not in READABLE, `has_kind(TABLE_PROPERTY)` is false for them, and both
//! `get` and `modify` answer `Unsupported` (never fabricated state).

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

use vera20k_sim_world::sim::ext_state::modifiers_state::FIXED_ONE;
pub use vera20k_sim_world::sim::ext_state::modifiers_state::Immunity;
pub use vera20k_sim_world::sim::ext_state::modifiers_state::ModifierOp;
use vera20k_sim_world::sim::ext_state::modifiers_state::Terms;
pub use vera20k_sim_world::sim::ext_state::modifiers_state::{ModifierTerms, ModuleTurret, Stat};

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

    /// Whether any object holds a modifier on `stat`.
    pub fn holds(&self, stat: Stat) -> bool {
        self.modifiers
            .values()
            .any(|modifier| modifier.stat == stat)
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
        let terms = self.terms_for(target);
        let rot_held = terms
            .as_ref()
            .is_some_and(|terms| !terms.stat(Stat::Rot).is_none());
        entity.install_module_terms(terms);
        self.apply_rot(entity, body_facing, target, rot_held);
    }

    /// Compose the derived terms from the store's handle order.
    fn terms_for(&self, target: u64) -> Option<Box<ModifierTerms>> {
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
                ModifierOp::Multiply => stats[slot].multiply(modifier.value as f64 / FIXED_ONE),
                ModifierOp::Override => stats[slot].override_with(own),
            }
        }
        for ((terms, added), scale) in stats.iter_mut().zip(added).zip(ALL_STATS.map(Stat::scale)) {
            terms.total_added(added as f64 / scale);
        }
        (!group_counts.is_empty()).then(|| Box::new(ModifierTerms::new(stats, group_counts)))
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
    Stat::PrimaryWeapon,
    Stat::SecondaryWeapon,
    Stat::DisableTargeting,
    Stat::Selectable,
    Stat::IgnoreOrders,
    Stat::Targetable,
    Stat::TurretIdleFacing,
    Stat::TurretTurnLimit,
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
/// type conversion, a Carryall's drop, and with Phobos a Magnetron lift
/// (the Jumpjet's `JumpjetTurnRate=`) and its end. A module `ROTMultiplier`
/// on the object scales the new native rate; without one this is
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
    /// A module's `TurretFacing` write (appendix 7.1) on an object that has a
    /// turret: starts the turn at the turret's own rate.
    pub fn turn_module_turret(&mut self, id: u64, facing: u8, frame: u32) {
        let Some((entity, body)) = self.substrate.entities.get_mut_with_body_facing(id) else {
            return;
        };
        let desired = u16::from(facing) << 8;
        if entity.category().is_structure() {
            body.set(desired, frame);
            return;
        }
        let held = entity.module_turret().unwrap_or_default();
        let hull = body.current(frame);
        if let Some(turret) = entity.barrel_facing.as_mut() {
            turret.set(held.aim(hull, turret.current(frame), desired), frame);
        }
    }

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
        let (target, group, stat) = (modifier.target, modifier.group, modifier.stat);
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
        if stat == Stat::Selectable {
            deselect_unselectable(
                &mut self.substrate.entities,
                &mut self.lifecycle_outputs,
                target,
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
        // An older modifier may apply again.
        for (_, modifier) in removed {
            if modifier.stat == Stat::Selectable {
                deselect_unselectable(
                    &mut self.substrate.entities,
                    &mut self.lifecycle_outputs,
                    modifier.target,
                );
            }
        }
        for event in ModuleEvent::modifiers_expired(removed) {
            self.raise_module_event(rules, frame_effects, event);
        }
    }
}

fn deselect_unselectable(
    entities: &mut EntityStore,
    outputs: &mut crate::sim::world::FrameChannel<crate::sim::world::LifecycleOutput>,
    target: u64,
) {
    if entities
        .get(target)
        .is_some_and(|entity| !entity.module_selectable())
    {
        crate::sim::world::object_deselect(entities, outputs, target);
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
