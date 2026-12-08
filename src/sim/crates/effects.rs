//! The crate effect arms of `CellClass::PickupCrate @ 0x00481A00` other than
//! Speed ([`super::speed`]): the radius multipliers (Armor `0x00482D56`,
//! Firepower `0x00483125`), Veteran `0x00482972`, HealBase `0x00482B8F`,
//! Money `0x00482463`, Reveal `0x00481F9D`, Darkness `0x00481F6D` and the
//! free Unit `0x00482041`. [`super::pickup`] selects the arm and plays the
//! arm's sound; each arm here reproduces the gameplay writes.
//!
//! The radius arms walk the Ground display layer (`0x008A0394`, the vector
//! the Speed arm's native comparison supplied), measure `Sqrt_Approx` of the
//! squared lepton deltas against `[CrateRules] CrateRadius=` with a strict
//! `<` (`ftol` then `CMP ... JGE`), and skip an object whose multiplier is
//! not exactly 1.0, so no object stacks the same bonus twice.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn::spawn_named_anim;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::veterancy;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_grid;
use crate::sim::world::display_layers::DisplayLayer;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::publish_tiberium_cells;
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits, distance_3d_leptons};

/// Which `Techno` double a multiplier crate raises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Multiplier {
    /// `Techno+0x158`, the Armor arm `0x00482E53..0x00482E79`.
    Armor,
    /// `Techno+0x160`, the Firepower arm `0x00483222..0x00483248`.
    Firepower,
}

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
pub(crate) struct CrateMultipliers {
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
    /// VERA's Promotion Upgrades (`GameOptions::promotion_upgrades`): kill
    /// points earned while elite toward the next promotion.
    #[serde(default)]
    promotion_points: i64,
    /// The promotions past elite earned so far; each takes the option's
    /// factor times the points of the one before
    /// ([`CrateMultipliers::add_promotion_points`]).
    #[serde(default)]
    promotions: u16,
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
const STOCK_UPGRADE_KINDS: usize = 3;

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
const RANGE_STEP: f64 = 0.25;
const ROF_STEP: f64 = 0.25;
const HP_STEP: f64 = 0.5;
pub(crate) const HEAL_PERIOD: u32 = 45;
const HEAL_PERCENT: i32 = 2;

/// A stack of Speed crates ends at three times the speed.
const SPEED_STACK_CAP: f64 = 3.0;

/// The multiplier of `level` upgrade crates of `magnitude`: each crate adds
/// the first one's bonus (`1 + level * (magnitude - 1)`), and a magnitude
/// below one multiplies `level` times (plain products, which round alike on
/// every platform), down to a thousandth.
fn stacked_factor(magnitude: f64, level: u16) -> f64 {
    const FLOOR: f64 = 1e-3;
    if level == 0 || magnitude.is_nan() {
        return 1.0;
    }
    if magnitude >= 1.0 {
        return (1.0 + f64::from(level) * (magnitude - 1.0)).min(f64::MAX);
    }
    let mut factor = 1.0;
    for _ in 0..level {
        factor *= magnitude;
        if factor < FLOOR {
            return FLOOR;
        }
    }
    factor
}

/// The ratio one more Speed crate of `magnitude` multiplies an object's
/// crate speed by, at `level` crates taken ([`SPEED_STACK_CAP`] at most).
pub(crate) fn speed_level_ratio(magnitude: NativeF64Bits, level: u16) -> f64 {
    let m = f64::from_bits(magnitude.bits());
    let factor = |n: u16| stacked_factor(m, n).clamp(0.1, SPEED_STACK_CAP);
    factor(level.saturating_add(1)) / factor(level)
}

/// Whether one more Speed crate of `magnitude` still changes the speed of an
/// object at `level` crates: false once the stack is at its cap.
pub(crate) fn speed_crate_changes(magnitude: NativeF64Bits, level: u16) -> bool {
    (speed_level_ratio(magnitude, level) - 1.0).abs() > 1e-9
}

fn one() -> NativeF64Bits {
    NativeF64Bits::ONE
}

/// The points promotion `promotions` past elite takes: `base` times
/// `factor` percent, once more for each promotion before it, rounded up at
/// each step in integers so every platform agrees, and held below an
/// unreachable ceiling.
fn promotion_step(base: i64, factor: u16, promotions: u16) -> i64 {
    const CEILING: i64 = i64::MAX / 1024;
    let factor = i64::from(factor.max(100));
    let mut step = base;
    for _ in 0..=promotions {
        if factor == 100 || step >= CEILING {
            break;
        }
        step = (step.saturating_mul(factor) + 99) / 100;
    }
    step.min(CEILING)
}

impl Default for CrateMultipliers {
    /// The constructor's 1.0 seeds.
    fn default() -> Self {
        Self {
            armor: NativeF64Bits::ONE,
            firepower: NativeF64Bits::ONE,
            levels: [0; STOCK_UPGRADE_KINDS],
            extra_levels: [0; UPGRADE_KINDS - STOCK_UPGRADE_KINDS],
            promotion_points: 0,
            promotions: 0,
        }
    }
}

impl CrateMultipliers {
    /// How many `kind` crates the object took under the Upgrade Crate Limit
    /// or Extra Upgrade Crates.
    pub(crate) fn level(&self, kind: UpgradeKind) -> u16 {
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

    /// Whether the object took any counted upgrade crate.
    pub(crate) fn has_levels(&self) -> bool {
        self.levels != [0; STOCK_UPGRADE_KINDS]
            || self.extra_levels != [0; UPGRADE_KINDS - STOCK_UPGRADE_KINDS]
    }

    /// The stock kinds' counts, for the state hash.
    pub(crate) const fn levels(&self) -> [u16; STOCK_UPGRADE_KINDS] {
        self.levels
    }

    /// The extra kinds' counts, for the state hash.
    pub(crate) const fn extra_levels(&self) -> [u16; UPGRADE_KINDS - STOCK_UPGRADE_KINDS] {
        self.extra_levels
    }

    /// One more `kind` crate taken.
    pub(crate) fn bump(&mut self, kind: UpgradeKind) {
        let index = kind as usize;
        let level = match index.checked_sub(STOCK_UPGRADE_KINDS) {
            None => &mut self.levels[index],
            Some(extra) => &mut self.extra_levels[extra],
        };
        *level = level.saturating_add(1);
    }

    /// Test seam: `kind` at `level` crates, the factors it scales with it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_level_for_test(&mut self, kind: UpgradeKind, level: u16) {
        let index = kind as usize;
        match index.checked_sub(STOCK_UPGRADE_KINDS) {
            None => self.levels[index] = level,
            Some(extra) => self.extra_levels[extra] = level,
        }
    }

    /// An elite object's kill `points` toward its promotions past elite.
    /// Rookie to veteran and veteran to elite each take `cost *
    /// VeteranRatio` points; with a `factor` in percent (150 is 1.5x) the
    /// first promotion past elite takes `factor` times that, and each one
    /// after `factor` times the one before (100: each the same). Returns how
    /// many promotions the points completed; the remainder carries over.
    pub(crate) fn add_promotion_points(
        &mut self,
        points: i32,
        cost: i32,
        veteran_ratio: f64,
        factor: u16,
    ) -> u32 {
        let base = (f64::from(cost.max(1)) * veteran_ratio).ceil().max(1.0) as i64;
        self.promotion_points = self
            .promotion_points
            .saturating_add(i64::from(points.max(0)));
        let mut completed = 0;
        loop {
            let step = promotion_step(base, factor, self.promotions);
            if self.promotion_points < step || completed >= 1024 {
                return completed;
            }
            self.promotion_points -= step;
            self.promotions = self.promotions.saturating_add(1);
            completed += 1;
        }
    }

    /// The points toward the next promotion past elite and the promotions
    /// past elite earned, for the state hash.
    pub(crate) const fn promotion_progress(&self) -> (i64, u16) {
        (self.promotion_points, self.promotions)
    }

    /// Whether the object took any Range crate.
    pub(crate) fn has_range(&self) -> bool {
        self.level(UpgradeKind::Range) > 0
    }

    /// The weapon range factor of the Range crates taken.
    pub(crate) fn range_factor(&self) -> f64 {
        1.0 + RANGE_STEP * f64::from(self.level(UpgradeKind::Range))
    }

    /// The rearm delay factor of the Rate of Fire crates taken: exactly 1.0
    /// without one.
    pub(crate) fn rof_factor(&self) -> f64 {
        1.0 / (1.0 + ROF_STEP * f64::from(self.level(UpgradeKind::RateOfFire)))
    }

    /// The hit points the Healing crates taken heal every [`HEAL_PERIOD`]
    /// frames out of `strength`; 0 without one.
    pub(crate) fn heal_amount(&self, strength: i32) -> i32 {
        let level = i32::from(self.level(UpgradeKind::Healing));
        if level == 0 {
            return 0;
        }
        (strength.saturating_mul(HEAL_PERCENT).saturating_mul(level) / 100).max(1)
    }

    /// Permanent armor crate baseline (Ares Ext+88), never an AE product:
    /// `Techno+0x158` itself in a game Ares doesn't play in.
    pub(crate) const fn crate_armor(self) -> NativeF64Bits {
        self.armor
    }

    /// Permanent firepower crate baseline (Ares Ext+80), never an AE product:
    /// `Techno+0x160` itself in a game Ares doesn't play in.
    pub(crate) const fn crate_firepower(self) -> NativeF64Bits {
        self.firepower
    }

    /// Install a fixture's armor multiplier.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_armor_multiplier_for_test(&mut self, value: NativeF64Bits) {
        self.armor = value;
    }

    /// Install a fixture's firepower multiplier.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_firepower_multiplier_for_test(&mut self, value: NativeF64Bits) {
        self.firepower = value;
    }
}

/// Ground-layer objects within `radius` of `center`, in layer order, with the
/// native `Sqrt_Approx`/`ftol` distance and strict `<` (`0x00482E38..0x00482E51`).
fn ground_members_in_radius(
    substrate: &ObjectSubstrate,
    center: DriveCoord,
    radius: i32,
) -> Vec<u64> {
    substrate
        .display
        .members(DisplayLayer::GROUND)
        .iter()
        .copied()
        .filter(|&id| {
            substrate.entities.get(id).is_some_and(|entity| {
                let position = position_world_coord(&entity.position);
                distance_3d_leptons(
                    [center.x, center.y, center.z],
                    [position.x, position.y, position.z],
                ) < radius
            })
        })
        .collect()
}

/// CellClass::PickupCrate @00482840..0048296D: every marked ground-layer
/// Techno strictly inside CrateRadius receives the permanent +3D2 flag.
/// This arm starts no cloak transition, plays no sound and spends no RNG.
pub(crate) fn apply_cloak_crate(
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    interner: &StringInterner,
    center: DriveCoord,
    radius: i32,
) {
    let ares = rules.ares_form();
    for id in ground_members_in_radius(substrate, center, radius) {
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.stealth_ability.grant();
            // Installed Cloak2@1005F920 writes permanent Ext+98 then aggregates.
            if ares {
                entity.recompute_ares_attached_stats(rules, interner);
            }
        }
    }
}

/// The Armor and Firepower arms: every Techno within the radius whose
/// multiplier is exactly 1.0 takes `multiplier * magnitude` (x87 double
/// multiply, `0x00482E6D..0x00482E79`). Returns the owners of the changed
/// objects, in the Ground set's order rather than gamemd's sorted vector's
/// (`DisplayLayers::submit`); the arm announces when one of them is the
/// local player (`vt+0x3C` then `0x0050B6F0`, `0x00482E7F..0x00482E8D`).
///
/// `limit` is VERA's Upgrade Crate Limit (`GameOptions::upgrade_crate_limit`):
/// `None` plays gamemd's arm; `Some(n)` lets an object below `n` crates of
/// this kind take one more, each adding the first one's bonus
/// ([`stacked_factor`]).
pub(crate) fn apply_multiplier_crate(
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    interner: &StringInterner,
    center: DriveCoord,
    radius: i32,
    magnitude: NativeF64Bits,
    which: Multiplier,
    limit: Option<u16>,
) -> Vec<InternedId> {
    let ares = rules.ares_form();
    let mut changed_owners = Vec::new();
    let kind = match which {
        Multiplier::Armor => UpgradeKind::Armor,
        Multiplier::Firepower => UpgradeKind::Firepower,
    };
    for id in ground_members_in_radius(substrate, center, radius) {
        let Some(entity) = substrate.entities.get_mut(id) else {
            continue;
        };
        let multipliers = &mut entity.seldom.crate_multipliers;
        let level = multipliers.level(kind);
        let slot = match which {
            Multiplier::Armor => &mut multipliers.armor,
            Multiplier::Firepower => &mut multipliers.firepower,
        };
        match limit {
            None => {
                if *slot != NativeF64Bits::ONE {
                    continue;
                }
                *slot = X87::store_f64_masked_chop(X87::mul(
                    X87::load_f64(magnitude),
                    X87::load_f64(*slot),
                ));
            }
            Some(limit) => {
                if level >= limit {
                    continue;
                }
                let m = f64::from_bits(magnitude.bits());
                let ratio = stacked_factor(m, level.saturating_add(1)) / stacked_factor(m, level);
                let value = (f64::from_bits(slot.bits()) * ratio).min(f64::MAX);
                *slot = NativeF64Bits::from_bits(value.to_bits());
                multipliers.bump(kind);
            }
        }
        // Ares Armor2@1005F870 writes Ext+88 then calls RecalculateStats
        // @1005F89D; Firepower2 (1005F970, hook 0x483226) does the same for
        // Ext+80 at 1005F997. Both store the magnitude into a 1.0 slot, the
        // product above, and aggregate before the recipient callback/next
        // actor (Ares Crates.cpp).
        if ares {
            entity.recompute_ares_attached_stats(rules, interner);
        }
        let owner = entity.owner();
        if !changed_owners.contains(&owner) {
            changed_owners.push(owner);
        }
    }
    changed_owners
}

/// The self-heal step's amount with the Healing crates' `crate_heal` (VERA's
/// Extra Upgrade Crates) at `current` of `strength` hit points: the stock
/// pulse alone without one, else both together up to Strength, so a frame
/// where both heal never lifts an object past it.
pub(crate) fn with_crate_heal(amount: i32, crate_heal: i32, current: i32, strength: i32) -> i32 {
    if crate_heal <= 0 || current <= 0 || current >= strength {
        return amount;
    }
    amount.saturating_add(crate_heal).min(strength - current)
}

/// VERA's Extra Upgrade Crates: the Range, Rate of Fire, HP or Healing
/// crate for every object strictly inside the radius below `limit` crates
/// of `kind`, walked as the Armor arm walks them. HP multiplies the Armor
/// crate's multiplier by the next step's share (1 + n * 0.5), so the damage
/// taken is divided; the other kinds are read from the count where they act.
/// Returns the owners of the changed objects.
pub(crate) fn apply_extra_crate(
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    interner: &StringInterner,
    center: DriveCoord,
    radius: i32,
    kind: UpgradeKind,
    limit: u16,
) -> Vec<InternedId> {
    let ares = rules.ares_form();
    let mut changed_owners = Vec::new();
    for id in ground_members_in_radius(substrate, center, radius) {
        let Some(entity) = substrate.entities.get_mut(id) else {
            continue;
        };
        let multipliers = &mut entity.seldom.crate_multipliers;
        let level = multipliers.level(kind);
        if level >= limit {
            continue;
        }
        if kind == UpgradeKind::Hp {
            let step = |n: u16| 1.0 + HP_STEP * f64::from(n);
            let value = (f64::from_bits(multipliers.armor.bits())
                * (step(level.saturating_add(1)) / step(level)))
            .min(f64::MAX);
            multipliers.armor = NativeF64Bits::from_bits(value.to_bits());
        }
        multipliers.bump(kind);
        if ares && kind == UpgradeKind::Hp {
            entity.recompute_ares_attached_stats(rules, interner);
        }
        let owner = entity.owner();
        if !changed_owners.contains(&owner) {
            changed_owners.push(owner);
        }
    }
    changed_owners
}

/// VERA's Promotion Upgrades: a promotion past elite grants one upgrade
/// crate's bonus, as the crate would give it, of the kind `pick` selects
/// (modulo the kinds with room below `limit`): Armor, Firepower, Speed (a
/// Foot only, and no Aircraft outside Ares) and, with `extra`, the Extra
/// Upgrade Crates' kinds (Range and Rate of Fire only when `armed`). `None`
/// when no kind has room.
pub(crate) fn grant_upgrade(
    entity: &mut crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
    interner: &StringInterner,
    extra: bool,
    armed: bool,
    limit: u16,
    pick: u32,
) -> Option<UpgradeKind> {
    let speeds = entity.category().is_foot()
        && (rules.ares() || entity.category() != EntityCategory::Aircraft);
    let kinds: Vec<UpgradeKind> = UpgradeKind::ALL
        .into_iter()
        .filter(|kind| extra || (*kind as usize) < STOCK_UPGRADE_KINDS)
        .filter(|kind| *kind != UpgradeKind::Speed || speeds)
        .filter(|kind| armed || !matches!(kind, UpgradeKind::Range | UpgradeKind::RateOfFire))
        .filter(|kind| entity.seldom.crate_multipliers.level(*kind) < limit)
        // A Speed stack at its cap gains nothing, as the Speed crate refuses it.
        .filter(|kind| {
            *kind != UpgradeKind::Speed
                || speed_crate_changes(
                    rules.powerups.magnitudes[crate::rules::powerups::POWERUP_SPEED],
                    entity.seldom.crate_multipliers.level(UpgradeKind::Speed),
                )
        })
        .collect();
    let kind = *kinds.get(pick as usize % kinds.len().max(1))?;
    let multipliers = &mut entity.seldom.crate_multipliers;
    let level = multipliers.level(kind);
    let magnitude = |slot: usize| f64::from_bits(rules.powerups.magnitudes[slot].bits());
    let stack = |value: NativeF64Bits, m: f64| {
        let value =
            f64::from_bits(value.bits()) * stacked_factor(m, level + 1) / stacked_factor(m, level);
        NativeF64Bits::from_bits(value.to_bits())
    };
    match kind {
        UpgradeKind::Armor => {
            let m = magnitude(crate::rules::powerups::POWERUP_ARMOR);
            multipliers.armor = stack(multipliers.armor, m);
        }
        UpgradeKind::Firepower => {
            let m = magnitude(crate::rules::powerups::POWERUP_FIREPOWER);
            multipliers.firepower = stack(multipliers.firepower, m);
        }
        UpgradeKind::Hp => multipliers.armor = stack(multipliers.armor, 1.0 + HP_STEP),
        UpgradeKind::Speed => {
            let m = rules.powerups.magnitudes[crate::rules::powerups::POWERUP_SPEED];
            entity
                .foot_speed
                .stack_speed_crate(speed_level_ratio(m, level));
        }
        UpgradeKind::Range | UpgradeKind::RateOfFire | UpgradeKind::Healing => {}
    }
    entity.seldom.crate_multipliers.bump(kind);
    if rules.ares_form() {
        entity.recompute_ares_attached_stats(rules, interner);
    }
    Some(kind)
}

/// `FCOMP a, b` followed by `TEST AH, 1`: C0 set only for an ordered `a < b`.
fn ordered_less(a: f64, b: f64) -> bool {
    a.partial_cmp(&b) == Some(std::cmp::Ordering::Less)
}

/// The Veteran arm `0x00482986..0x00482B19`: every marked Techno
/// (`Object+0x74`) within the radius whose type is `Trainable=` climbs one
/// rank per whole unit of `magnitude` while `0.0 < magnitude`
/// (`0x00482A99..0x00482B00`): a veteran becomes elite, a rookie a veteran, a
/// negative accumulator a rookie, each test on the live value in that order.
/// No owner test: allied and enemy objects in the radius are promoted too.
/// The promotion anim and EVA follow from the next `AI_Update` sample, as for
/// a kill promotion.
pub(super) fn apply_veteran_crate(
    interner: &StringInterner,
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    center: DriveCoord,
    radius: i32,
    magnitude: NativeF64Bits,
) {
    let magnitude = f64::from_bits(magnitude.bits());
    // `FCOMP` then `TEST AH,1` (`0x00482A99..0x00482AAA`): the C0 "less than"
    // bit alone, so a NaN magnitude promotes nobody.
    if !ordered_less(0.0, magnitude) {
        return;
    }
    for id in ground_members_in_radius(&*substrate, center, radius) {
        let Some(entity) = substrate.entities.get(id) else {
            continue;
        };
        // `Object+0x74`: ObjectClass::Mark sets it on PUT and clears it on
        // REMOVE (`0x005F58F7`, `jumpjet_cruise` `0x0054D0FF..0x0054D12C`),
        // which is the cell-membership byte `lifecycle.cell_marked` owns.
        if !entity.lifecycle.cell_marked() {
            continue;
        }
        if !interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.trainable)
        {
            continue;
        }
        let entity = substrate.entities.get_mut(id).expect("checked above");
        let mut level = 0_i32;
        loop {
            if veterancy::raw_is_veteran(entity.veterancy.raw()) {
                entity.veterancy.set_elite();
            }
            if veterancy::raw_is_rookie(entity.veterancy.raw()) {
                entity.veterancy.set_veteran();
            }
            if veterancy::raw_is_negative(entity.veterancy.raw()) {
                entity.veterancy.set_rookie();
            }
            level += 1;
            if !ordered_less(f64::from(level), magnitude) {
                break;
            }
        }
    }
}

/// The HealBase arm's live Logic loop `0x00482C18..0x00482C9C`: each
/// same-house Techno receives `Health - Type.Strength` through
/// `ReceiveDamage(&amount, 0, C4Warhead=, NULL, 1, 1, NULL)`. Each receiver
/// finishes before the next live slot, collector owner, type and health read.
///
/// The arm's world caller (`pickup_crate`) walks it: each receiver
/// [`Self::next`] answers goes through `commit_direct_damage_receiver`
/// before the next read.
#[derive(Debug, Clone, Copy)]
pub(super) struct HealBaseWalk {
    /// The Logic slot the walk reads next.
    index: usize,
    /// `[CombatDamage] C4Warhead=`.
    warhead: InternedId,
}

impl HealBaseWalk {
    /// The walk from the first Logic slot, with `C4Warhead=` interned.
    #[must_use = "walk it: next, then commit_direct_damage_receiver each receiver"]
    pub(super) fn new(interner: &mut StringInterner, rules: &RuleSet) -> Self {
        Self {
            index: 0,
            warhead: interner.intern(&rules.bridge_warheads.c4_name),
        }
    }

    /// The next same-house Techno's healing receiver, read from the live
    /// Logic vector and the world as the last receiver left them. `None` at
    /// the vector's end or once `collector` is gone (the native loop breaks).
    #[must_use = "commit_direct_damage_receiver the receiver"]
    pub(super) fn next(
        &mut self,
        logic: &[u64],
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        collector: u64,
    ) -> Option<crate::sim::combat::EntityDamageEvent> {
        while let Some(&id) = logic.get(self.index) {
            self.index += 1;
            // Non-Techno Logic members have their own stores. The native loop
            // tests the collector's Techno bit, not the recipient's category.
            let Some(entity) = entities.get(id) else {
                continue;
            };
            let collector = entities.get(collector)?;
            if entity.owner() != collector.owner() {
                continue;
            }
            let Some(object_type) = interner.object_type(entity.type_ref(), rules) else {
                continue;
            };
            let amount = entity.health.current().wrapping_sub(object_type.strength);
            return Some(crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                amount,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                self.warhead,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: true,
                },
            ));
        }
        None
    }
}

/// The Money arm's amount `0x00482479..0x004824A5`: the solo override when
/// set, otherwise `RandomRanged(ftol(magnitude), ftol(magnitude) + 900)` on
/// the Scenario RNG. `HouseClass::Add_Credits @ 0x004F9950` then adds it.
pub(super) fn money_crate_amount(
    scenario_rng: &mut SimRng,
    rules: &RuleSet,
    solo_money: i32,
    magnitude: NativeF64Bits,
) -> i32 {
    if solo_money != 0 {
        return solo_money;
    }
    let base = magnitude_amount(magnitude);
    // Ares 3.0 1002C8A0 (hook 0x48248D): `base + RandomRanged(0,
    // [CrateRules] RandomCrateMoney)`; its default 900 draws the same span.
    if rules.ares_form() {
        return base.wrapping_add(
            scenario_rng.next_range_i32_inclusive(0, rules.ares_random_crate_money()),
        );
    }
    scenario_rng.next_range_i32_inclusive(base, base.wrapping_add(900))
}

/// `Math__ftol` of one `[Powerups]` magnitude double, the damage base the Gas
/// (`fld` at `0x00481E08`), Napalm (`fld` at `0x004827E8`, `call` at
/// `0x004827EC`) and Explosion (`fld` at `0x00482579`) arms convert out of the
/// shared `local_170` magnitude load at `0x00481DC3`.
fn magnitude_amount(magnitude: NativeF64Bits) -> i32 {
    crate::util::native_x87::X87Chop53::ftol_f64_low_masked(f64::from_bits(magnitude.bits()))
}

/// The Gas arm `0x00481DE7..0x00481E99`: the named "GAS" warhead on the crate
/// cell and each `0x0089F688` neighbour (centre first, then N, NE, E, SE, S,
/// SW, W, NW), each one `Apply_area_damage(cellCentre, amount, 0, warhead, 0,
/// 0)` whose arg3 source of 0 walks no per-cell spread. No RNG and no sound:
/// the arm jumps to the shared anim tail past `0x004832F0`.
///
/// The nine calls are left for the world caller in that order
/// ([`DamageNote::Area`]): the centres are listed first, and each one reads
/// only its cell's coordinates, which no damage writes.
pub(super) fn apply_gas_crate(
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    cell: (i16, i16),
    magnitude: NativeF64Bits,
) {
    // `0x00481DE7..0x00481E06` walks the 0x8874C4 WarheadType array for
    // "GAS" through the `strcasecmp` finder 0x75E4A0; the WarheadType
    // factory 0x75E3B0 (which reads `FlameDamage=`) scans and allocates into
    // the same array. `rules.warhead` is the same case-insensitive name
    // search over the parsed warheads.
    let Some(warhead) = rules.warhead("GAS") else {
        // 0x75E4A0 returns NULL for a missing name (0x75E4D3), and
        // Apply_area_damage returns on a null warhead (0x004892D7), so all
        // nine calls are inert; the anim tail still runs.
        return;
    };
    let warhead_ref = interner.intern(&warhead.id);
    let amount = magnitude_amount(magnitude);
    // The nine-cell centres go through the same retained-Cell centre owner as
    // the dispatcher (`crate_center`); the direction adds are native WORD adds.
    let mut targets = Vec::with_capacity(9);
    targets.push(cell);
    for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
        targets.push((
            cell.0.wrapping_add(dx as i16),
            cell.1.wrapping_add(dy as i16),
        ));
    }
    for target in targets {
        let receiver = resolved_terrain.map(|terrain| {
            crate::map::resolved_terrain::NativeCellQuery::canonical(terrain).lookup(target)
        });
        let centre = super::pickup::crate_center(resolved_terrain, target, receiver);
        // CellClass::PickupCrate481A00 passes affectsTiberium=false at
        // 481E19/481E71 (original gamemd.exe); ordinary receivers still run.
        call_follow_ups.damage(DamageNote::Area {
            impact: crate::sim::projectile::ProjectileCoord::new(centre.x, centre.y, centre.z),
            damage: amount,
            affects_tiberium: false,
            origin: (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
        });
    }
}

/// The Tiberium arm `0x00481E99..0x00481F68`: one `IncreaseTiberium(type, 1)`
/// on the crate cell, then `RandomRanged(10, 20)` further ones at coordinates
/// the shared `0x0049F420` random-direction helper (snap 1) moves up to
/// `RandomRanged(0, 0x300)` leptons away — two draws per loop pass, with no
/// validity retry, so a refused cell still spends its pair.
pub(super) fn apply_tiberium_crate(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    cell: (i16, i16),
    base: DriveCoord,
) -> Result<(), crate::sim::crates::RuntimeOverlayError> {
    // `0x00481EAD..0x00481ED1`: `RandomRanged(0, Tiberiums.Count - 1)` picks
    // the ore type, and a drawn 1 clamps it to 0 (`cmp edi,1`/`jne`/`xor
    // edi,edi` at `0x00481ECC..0x00481ED1`) — both paths fall into the same
    // `IncreaseTiberium(type, 1)` at `0x00481ED3..0x00481ED8`, so the arm
    // never abandons on the draw.
    let cell_grid = crate::sim::world::cell_grid(
        playfield_bounds,
        playfield_size_height,
        map.resolved_terrain.as_ref(),
    );
    let tiberium_count = rules.tiberium_types.len();
    if tiberium_count == 0 {
        // Unpinned defensive edge: with no registered ore type native would
        // draw `RandomRanged(0, -1)` and index an empty array; VERA leaves
        // the arm (and its RNG) alone instead.
        return Ok(());
    }
    let drawn = rng.next_range_i32_inclusive(0, tiberium_count as i32 - 1);
    // Unpinned: past 256 ore types `u8::try_from` fails where native keeps
    // indexing the type array with the raw value; VERA drops the arm there.
    let Ok(type_index) = u8::try_from(if drawn == 1 { 0 } else { drawn }) else {
        return Ok(());
    };
    let type_id = crate::rules::tiberium_type::TiberiumTypeId(type_index);
    let (Ok(pickup_x), Ok(pickup_y)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return Ok(());
    };
    // `CellClass::IncreaseTiberium @ 0x00487190` runs on the live map: the
    // shared placement owner already consumes the exact native draw order —
    // the twelve-image flat variant pick, the growth-queue priority draw and
    // the spread feeds — so the arm drives it with the scenario RNG and never
    // draws around it (see `place_tiberium`).
    let mut placed_cells = Vec::new();
    let result = (|| {
        if let Some(placement) = crate::sim::tiberium::place_tiberium(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            rng,
            native_unique_ids_slot,
            load_objects,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            rules,
            registry,
            (pickup_x, pickup_y),
            type_id,
            1,
        )? {
            placed_cells.push(placement.cell());
        }
        //481EDD..481F68 keeps every distance/direction draw on refused cells.
        let count = rng.next_range_i32_inclusive(10, 20);
        for _ in 0..count.max(0) {
            let distance = rng.next_range_i32_inclusive(0, 0x300);
            let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
                cell_grid,
                &mut *rng,
                base.x,
                base.y,
                distance,
                crate::sim::combat::inviso_scatter::RandomDirectionSnap::CellCenter,
            );
            let target = (
                crate::util::lepton::lepton_to_cell(x)
                    .try_into()
                    .unwrap_or(u16::MAX),
                crate::util::lepton::lepton_to_cell(y)
                    .try_into()
                    .unwrap_or(u16::MAX),
            );
            if let Some(placement) = crate::sim::tiberium::place_tiberium(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                debug_tools,
                rng,
                native_unique_ids_slot,
                load_objects,
                lifecycle_test_events,
                sounds,
                lighting_sources,
                projectiles,
                waves,
                houses,
                map,
                dirty_cells,
                alpha_shapes,
                rules,
                registry,
                target,
                type_id,
                1,
            )? {
                placed_cells.push(placement.cell());
            }
        }
        Ok(())
    })();
    // Keep the existing batch publication even when malformed input stops a
    // later selection. Completed constructor writes remain authoritative.
    publish_tiberium_cells(
        playfield_bounds,
        &substrate.entities,
        &*interner,
        object_placement_scope_depth,
        &mut map.zone_grid,
        &mut map.path_grid,
        &mut map.structure_navigation_cells,
        &mut map.resolved_terrain,
        map.bridge_state.as_ref(),
        &mut map.overlay_grid,
        &mut *dirty_cells,
        rules,
        registry,
        &placed_cells,
    );
    result
}

/// The Explosion arm `0x00482565..0x0048271E`: the picker first takes
/// `ReceiveDamage(&amount, 0, C4Warhead, NULL, 1, 0, NULL)`, then five
/// blasts — each `RandomRanged(0, 0x200)` plus the raw draw inside the
/// unsnapped `0x0049F420`, `Apply_area_damage` at the scattered coordinate,
/// the `SelectAnim @ 0x0048A4F0` animation (`AnimClass(type, &coord, 0, 1,
/// 0x2600, -15, 0)`) and the `0x0048A620` flash.
pub(super) fn apply_explosion_crate(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    actor_id: u64,
    center: DriveCoord,
    magnitude: NativeF64Bits,
    frame_effects: &mut FrameEffects<'_>,
) {
    // `0x00482572`: Rules+0xFA8. A null C4Warhead leaves ReceiveDamage
    // (701BF6), SelectAnim (48A4FF), Flash (48A652) and Apply_area_damage
    // (4892D7) each inert natively, but the five passes still spend their
    // ten draws.
    let c4 = rules
        .warhead(&rules.bridge_warheads.c4_name)
        .map(|warhead| (warhead, sim.interner.intern(&warhead.id)));
    let amount = magnitude_amount(magnitude);
    // `0x0048258D..0x004825A2`. The blasts read the pre-receive copy at
    // `[esp+0x1C]` (`0x004825A1`, `0x0048263E`), never the receiver's
    // in/out amount.
    if let Some((_, warhead_ref)) = c4 {
        sim.commit_direct_damage_receiver(
            rules,
            registry,
            crate::sim::combat::EntityDamageEvent::direct_receiver(
                actor_id,
                amount,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                warhead_ref,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: false,
                },
            ),
            frame_effects,
        );
    }
    for _ in 0..5 {
        // `0x004825AA..0x004825C2` and the 0x49F420 copy: one distance draw,
        // one raw direction draw, no cell snap.
        let distance = sim.scenario_rng.next_range_i32_inclusive(0, 0x200);
        let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
            cell_grid(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.map.resolved_terrain.as_ref(),
            ),
            &mut sim.scenario_rng,
            center.x,
            center.y,
            distance,
            crate::sim::combat::inviso_scatter::RandomDirectionSnap::Preserve,
        );
        let Some((warhead, warhead_ref)) = c4 else {
            continue;
        };
        let scattered = crate::sim::projectile::ProjectileCoord::new(x, y, center.z);
        let receipt = crate::sim::combat::world_receiver::apply_area_damage(
            sim,
            rules,
            registry,
            scattered,
            amount,
            warhead,
            true,
            (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
            frame_effects,
        );
        // `0x0048A4F0` selection feeding the combat constructor shape
        // `spawn_combat_explosion_anim` owns (`0x2600`/`-15`, Start at
        // construction). The same owners serve TAction42's DoExplosionAt.
        // `0x0048267D` passes the constant LandType 0 (Clear), so the
        // water-splash branch never fires here.
        if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
            &mut sim.interner,
            &mut sim.scenario_rng,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &sim.lightning_storm,
            rules,
            warhead,
            amount,
            0,
            scattered,
            scattered,
            receipt.crit_active,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.houses,
                &sim.effect_anims,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                rules,
                effect,
            );
        }
        sim.combat_light_requests
            .emit(crate::sim::combat::CombatLightRequest::Impact {
                target_id: None,
                damage: amount,
                warhead_ref,
                coord: scattered,
                force_create: false,
                flags: 0,
            });
    }
}

/// The Napalm arm `0x0048271E..0x00482840`: `AnimTypeArray8B4154[0]` at the
/// componentwise midpoint of the crate centre and the picker coordinate, the
/// picker's `ReceiveDamage(&buf, 0, FlameDamage, NULL, 1, 0, NULL)`, then one
/// `Apply_area_damage(mid, ftol(magnitude), 0, FlameDamage, 1, 0)`. No RNG
/// and no sound.
///
/// The picker's damage and the area damage are notes its caller commits on
/// return, before the shared pickup anim (`0x004832F5`).
pub(super) fn apply_napalm_crate(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    actor_id: u64,
    cell_center: DriveCoord,
    magnitude: NativeF64Bits,
) {
    let mid = substrate.entities.get(actor_id).map(|entity| {
        let picker = position_world_coord(&entity.position);
        DriveCoord {
            x: cell_center.x.wrapping_add(picker.x) / 2,
            y: cell_center.y.wrapping_add(picker.y) / 2,
            z: cell_center.z.wrapping_add(picker.z) / 2,
        }
    });
    let Some(mid) = mid else {
        // A picker the synchronous crate trigger already deleted has no
        // modeled coordinate; native would read its lingering object. Unpinned.
        return;
    };
    if let Some(fire_anim) = rules.anim_type_runtime_key_by_index(0) {
        // `0x004827C9..0x004827E3`: AnimClass(type, &mid, 0, 1, 0x600, 0, 0).
        spawn_named_anim(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *resolved_terrain,
            shared_cell_dummy,
            &mut *overlay_grid,
            &mut *smudge_grid_slot,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            &fire_anim,
            crate::sim::anim_class::AnimWorldCoord {
                x: mid.x,
                y: mid.y,
                z: mid.z,
            },
            0,
            0x600,
            0,
        );
    }
    // `0x00482803`/`0x00482827`: Rules+0xF84. A null warhead drops the
    // ReceiveDamage (701BF6) and returns from Apply_area_damage (4892D7).
    let Some(warhead) = rules
        .combat_damage
        .flame_damage()
        .and_then(|name| rules.warhead(name))
    else {
        return;
    };
    let warhead_ref = interner.intern(&warhead.id);
    let amount = magnitude_amount(magnitude);
    let notes = &mut substrate.call_follow_ups;
    notes.damage(DamageNote::Object(
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            actor_id,
            amount,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead_ref,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
    ));
    notes.damage(DamageNote::Area {
        impact: crate::sim::projectile::ProjectileCoord::new(mid.x, mid.y, mid.z),
        damage: amount,
        affects_tiberium: true,
        origin: (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
    });
}

/// The ICBM arm `0x00482CA1..0x00482D56`. `FindFirstOfAction(20)` at
/// `0x00482CB8` names the first type whose `Action=` is Nuke (retail
/// `NukeSpecial`). A scan of the picker House's Supers for one whose type's
/// `Type=` (`+0xB4`) is 0, MultiMissile, gates the grant
/// (`0x00482CC9..0x00482D07`; the matched index is discarded), then
/// `Grant(1, 0, 0)` runs on the found type's own Super (`+0x98`,
/// `0x00482D0D..0x00482D20`). No RNG and no sound.
pub(super) fn apply_icbm_crate(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
) {
    // The House constructor holds one Super per registered type, so a
    // registered MultiMissile type is the scan's admission.
    if crate::sim::superweapon::super_types_with_type(rules, 0)
        .next()
        .is_none()
    {
        return;
    }
    let Some(type_name) = crate::sim::superweapon::first_super_type_with_action(rules, "Nuke")
    else {
        // Unpinned: native dereferences the null type here (`0x00482D0D`).
        return;
    };
    let Some(type_id) = interner.get(type_name) else {
        return;
    };
    crate::sim::superweapon::trigger_grant_super(
        interner,
        session,
        &mut *substrate,
        houses,
        &mut *super_weapons,
        rules,
        owner,
        type_id,
        true,
    );
    // `0x00482D2D..0x00482D4C`: a successful grant adds the current player's
    // cameo (`AddCameo(0x1F, ..)`); the sidebar projects active Supers.
}

/// What the Unit arm `0x00482041..0x00482461` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnitCrateOutcome {
    /// The vehicle stands on the map; the pickup returns false
    /// (`0x00482449`) without the anim tail.
    Placed,
    /// `CreateObject` returned null or no type was chosen: the anim tail with
    /// the Unit slot (`0x004832F5`).
    NoObject,
    /// Both Unlimbo attempts failed: the object is deleted (`vt+0x20(1)`)
    /// and the Money arm runs with slot 0 (`0x00482454..0x00482461`).
    FellBackToMoney,
}

/// The Unit arm's type choice `0x00482055..0x004821F7`. `preempted` is the
/// MCV pre-empt flag; `bases` the lobby Bases byte (`0x00A8B258`).
///
/// A pre-empted pickup asks for the first ownable `BaseUnit=`. Otherwise, a
/// house with one of the first two `[AI] BuildRefinery=` types tracked
/// (Rules `+0x8E4`, items `+0x8E8`, against House `+0x5500` at
/// `0x0048208A..0x004820DD`) and neither of the first two `HarvesterUnit=`
/// types tracked (`0x004820DF..0x00482131`) gets its first ownable
/// `HarvesterUnit=`. `[CrateRules] UnitCrateType=` overrides both.
/// With no type yet, draw `RandomRanged(0, UnitTypes.Count - 1)` until a
/// `CrateGoodie=` type passes: with Bases on, a `BaseUnit=` type is accepted
/// for a human house or a pre-empted pickup; with Bases off, never.
///
/// gamemd's retry at `0x00482166..0x004821E9` never terminates when no type
/// passes all of those gates. This returns `None` without a draw instead
/// (a rules-data-only divergence), including when every goodie is a forbidden
/// base unit. When a candidate exists, retain the original full-array draws.
pub(super) fn choose_unit_crate_type<'r>(
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
    preempted: bool,
) -> Option<&'r crate::rules::object_type::ObjectType> {
    use crate::sim::ai_buildable::first_owner_compatible;
    let house = houses.get(&owner)?;
    let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
    let mut chosen = None;
    if preempted {
        chosen = first_owner_compatible(
            rules,
            &rules.general.base_unit_types,
            ObjectCategory::Vehicle,
            country_bit,
        );
    }
    if chosen.is_none() {
        let tracked = |category: EntityCategory, type_id: &str| -> i32 {
            interner
                .get(type_id)
                .map_or(0, |type_id| house.tracking().owned_count(category, type_id))
        };
        let has_refinery = rules
            .build_refinery_types
            .iter()
            .take(2)
            .any(|type_id| tracked(EntityCategory::Structure, type_id) > 0);
        let has_harvester = rules
            .harvester_unit_types
            .iter()
            .take(2)
            .any(|type_id| tracked(EntityCategory::Unit, type_id) != 0);
        if has_refinery && !has_harvester {
            chosen = first_owner_compatible(
                rules,
                &rules.harvester_unit_types,
                ObjectCategory::Vehicle,
                country_bit,
            );
        }
    }
    if let Some(named) = rules
        .crate_rules
        .unit_crate_type
        .as_deref()
        .and_then(|name| rules.object_in_category(ObjectCategory::Vehicle, name))
    {
        chosen = Some(named);
    }
    if chosen.is_some() {
        return chosen;
    }
    let player_rules = house.uses_player_rules(session.rule_policy());
    let bases = session.game_options().bases;
    let ids = rules.type_array_ids(ObjectCategory::Vehicle);
    let eligible = |candidate: &crate::rules::object_type::ObjectType| {
        let is_base_unit = rules
            .general
            .base_unit_types
            .iter()
            .any(|base| base.eq_ignore_ascii_case(&candidate.id));
        candidate.crate_goodie && (!is_base_unit || (bases && (player_rules || preempted)))
    };
    let any_eligible = ids.iter().any(|id| {
        rules
            .object_in_category(ObjectCategory::Vehicle, id)
            .is_some_and(eligible)
    });
    if !any_eligible {
        return None;
    }
    let count = i32::try_from(ids.len()).unwrap_or(i32::MAX);
    loop {
        let index = scenario_rng.next_range_i32_inclusive(0, count.wrapping_sub(1));
        let Some(candidate) = usize::try_from(index)
            .ok()
            .and_then(|index| ids.get(index))
            .and_then(|id| rules.object_in_category(ObjectCategory::Vehicle, id))
        else {
            continue;
        };
        if eligible(candidate) {
            return Some(candidate);
        }
    }
}

/// The Unit arm's construction and placement `0x004821FA..0x00482461`:
/// `CreateObject(house)`, `Unlimbo` at the crate cell's centre on its ground
/// (`0x0047B3A0`), else at the nearest passable cell for the type's SpeedType
/// (`Find_Nearby_Passable_Cell @ 0x0056DC20`, z = 0), else delete.
pub(super) fn place_unit_crate(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    owner: InternedId,
    type_id: &str,
    cell: (i16, i16),
    center: DriveCoord,
    frame_effects: &mut FrameEffects<'_>,
) -> UnitCrateOutcome {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    use crate::sim::world::PlacementEvidence;
    let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return UnitCrateOutcome::NoObject;
    };
    let level =
        u8::try_from(center.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS).unwrap_or(0);
    let Some(id) = sim.construct_object_limbo_at_height(
        type_id,
        owner,
        rx,
        ry,
        0,
        level,
        rules,
        frame_effects,
    ) else {
        return UnitCrateOutcome::NoObject;
    };
    if sim
        .reveal_constructed_object_at_coord_with_overlay_context(
            id,
            center,
            0,
            PlacementEvidence::EvaluateMark,
            rules,
            Some(registry),
            frame_effects,
        )
        .is_some()
    {
        return UnitCrateOutcome::Placed;
    }
    let nearby = rules
        .object_in_category(ObjectCategory::Vehicle, type_id)
        .and_then(|object| {
            // `0x0048231E..0x00482366` push `(cell, Type+0x67C, -1, 0, 0, 1,
            // 1, 0, 0, 0, 1, &0, 0, 0)`: the type's SpeedType, zone -1 and
            // MovementZone Normal in the NearbyLocation shape.
            nearby_passable_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                (i32::from(rx), i32::from(ry)),
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type: object.speed_type,
                        required_zone_id: None,
                        movement_zone: MovementZone::Normal,
                        bridge_aware_zone: false,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
        });
    if let Some((nx, ny)) = nearby {
        let coord = DriveCoord {
            x: i32::from(nx).wrapping_mul(256).wrapping_add(128),
            y: i32::from(ny).wrapping_mul(256).wrapping_add(128),
            z: 0,
        };
        if sim
            .reveal_constructed_object_at_coord_with_overlay_context(
                id,
                coord,
                0,
                PlacementEvidence::EvaluateMark,
                rules,
                Some(registry),
                frame_effects,
            )
            .is_some()
        {
            return UnitCrateOutcome::Placed;
        }
    }
    sim.discard_constructed_limbo(id, rules, frame_effects);
    UnitCrateOutcome::FellBackToMoney
}

#[cfg(all(test, tests_sim_c_g))]
mod extra_upgrade_tests {
    use super::*;

    /// Range and rate-of-fire crates scale from identity; Healing heals 2%
    /// of Strength a crate, at least 1.
    #[test]
    fn range_rof_and_healing_crates_scale_from_identity() {
        let mut m = CrateMultipliers::default();
        assert!(!m.has_range() && !m.has_levels());
        assert_eq!(m.rof_factor(), 1.0);
        assert_eq!(m.heal_amount(200), 0);
        m.bump(UpgradeKind::Range);
        m.bump(UpgradeKind::Range);
        m.bump(UpgradeKind::RateOfFire);
        m.bump(UpgradeKind::Healing);
        assert_eq!(m.range_factor(), 1.5);
        assert_eq!(m.rof_factor(), 0.8);
        assert_eq!(m.heal_amount(200), 4);
        assert_eq!(m.heal_amount(10), 1);
        assert_eq!(m.levels(), [0; STOCK_UPGRADE_KINDS]);
        assert_eq!(m.extra_levels(), [2, 1, 0, 1]);
    }

    /// A Healing crate's heal on the stock self-heal pulse's frame stops at
    /// Strength, so the pulse (which runs while below it) cannot lift an
    /// object past it; without a crate heal the stock amount is untouched.
    #[test]
    fn healing_crates_and_the_stock_pulse_stop_at_strength() {
        assert_eq!(with_crate_heal(1, 7, 99, 100), 1);
        assert_eq!(with_crate_heal(1, 7, 80, 100), 8);
        assert_eq!(with_crate_heal(0, 7, 96, 100), 4);
        assert_eq!(with_crate_heal(1, 0, 99, 100), 1);
        assert_eq!(with_crate_heal(1, 7, 100, 100), 1);
        assert_eq!(with_crate_heal(0, 7, 0, 100), 0);
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod promotion_upgrade_tests {
    use super::*;

    /// The first promotion past elite takes twice the `cost *
    /// VeteranRatio` points elite took, each one after twice the one
    /// before; the remainder carries over.
    #[test]
    fn each_promotion_past_elite_takes_twice_the_points_of_the_last() {
        let mut m = CrateMultipliers::default();
        // Steps: 1200, 2400, 4800, 9600 (Cost 200 x VeteranRatio 3 = 600).
        assert_eq!(m.add_promotion_points(500, 200, 3.0, 200), 0);
        assert_eq!(m.add_promotion_points(700, 200, 3.0, 200), 1);
        assert_eq!(m.add_promotion_points(2399, 200, 3.0, 200), 0);
        assert_eq!(m.add_promotion_points(1, 200, 3.0, 200), 1);
        assert_eq!(m.add_promotion_points(4800 + 9599, 200, 3.0, 200), 1);
        assert_eq!(m.add_promotion_points(1, 200, 3.0, 200), 1);
        assert_eq!(m.promotion_progress(), (0, 4));
        let mut m = CrateMultipliers::default();
        assert_eq!(m.add_promotion_points(1200 + 2400, 200, 3.0, 200), 2);
        // A huge haul cannot overflow the doubling.
        let mut m = CrateMultipliers::default();
        assert!(m.add_promotion_points(i32::MAX, 1, 1.0, 200) < 40);
    }

    /// The option's factor sets each step: 1x keeps every promotion past
    /// elite at elite's own `cost * VeteranRatio`, 1.5x rounds up each
    /// step.
    #[test]
    fn the_factor_sets_each_promotions_points() {
        // Base 600 (Cost 200 x VeteranRatio 3).
        let mut m = CrateMultipliers::default();
        assert_eq!(m.add_promotion_points(600 * 5, 200, 3.0, 100), 5);
        assert_eq!(m.promotion_progress(), (0, 5));
        // 1.5x: 900, 1350, 2025, 3038 (3037.5 rounded up).
        let mut m = CrateMultipliers::default();
        assert_eq!(m.add_promotion_points(900 + 1350 + 2025, 200, 3.0, 150), 3);
        assert_eq!(m.add_promotion_points(3037, 200, 3.0, 150), 0);
        assert_eq!(m.add_promotion_points(1, 200, 3.0, 150), 1);
        assert_eq!(promotion_step(600, 125, 0), 750);
        assert_eq!(promotion_step(600, 500, 1), 15_000);
        // 1x with a huge haul stops at the per-kill cap.
        let mut m = CrateMultipliers::default();
        assert_eq!(m.add_promotion_points(i32::MAX, 1, 1.0, 100), 1024);
    }
}
