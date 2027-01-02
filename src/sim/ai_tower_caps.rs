// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA AI's towers against the threat it has seen (docs/en/vera-ai.md).
//!
//! `TowerCaps=` holds each kind of base defense ([`Tower`]) to a small
//! count that the threat it has seen sets ([`Towers`]):
//!
//! - those that hit aircraft (Patriot missiles, flak cannons, gattling
//!   cannons): one per [`AIR_WORTH`] of the enemy fliers that threaten its
//!   buildings ([`air_threat`]; a spawned flier at its spawner's share,
//!   [`flier_worth`]), at least one, normally at most [`AIR_MOST`].
//!   A naval missile salvo can raise the cap to six. Build none
//!   while each building they threaten already lies in the reach of
//!   [`AIR_COVER`] of them;
//! - those that cost [`POWERED_COST`] or more and draw power (prism towers,
//!   tesla coils, psychic towers, grand cannons): one per [`POWERED_WORTH`]
//!   of the raid its home guard is sized by, for [`RAID_FRAMES`] frames
//!   after it saw that raid ([`recent_raid`]), at least one, at most
//!   [`POWERED_MOST`];
//! - the rest (pillboxes, sentry guns, battle bunkers): one per
//!   [`OTHER_WORTH`] of that raid, at least [`OTHER_LEAST`], at most
//!   [`OTHER_MOST`];
//!
//! and none of them while its rated power has no room for it. Walls, gates
//! and tank bunkers are not capped. Its commander's `AirDefense=` asks for
//! an anti-aircraft defense only within the same cap.
//!
//! Everything is read from the house's buildings and its commander's saved
//! memory and raid, so a loaded game decides as the one that was saved.

use crate::map::entities::EntityCategory;
use crate::rules::armor::ArmorId;
use crate::rules::object_type::{BuildCategory, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::commander_state::{CommanderState, Memory};
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};

/// How near one of its buildings, in cells, an enemy aircraft that reloads
/// at an airfield (a Harrier, a Black Eagle) threatens it: it strikes and
/// flies home.
pub const AIR_REACH: i32 = 20;
/// How far past its own weapons' reach, in cells, any other flier (a
/// Kirov, a Rocketeer, a Siege Chopper) threatens a building. One that waits
/// farther off is not at the base.
pub const AIR_MARGIN: i32 = 3;
/// The anti-aircraft defenses that reach a threatened building past which
/// one more adds little.
pub const AIR_COVER: usize = 2;
/// The worth of threatening enemy fliers that calls for one defense that
/// hits aircraft.
pub const AIR_WORTH: i64 = 1500;
/// The usual cap for air threats. Naval missile salvos can require up to six.
pub const AIR_MOST: usize = 4;
/// A defense that costs this much or more and draws power counts as a
/// power-hungry one.
pub const POWERED_COST: i32 = 1500;
/// The worth of its biggest raid lately that calls for one power-hungry
/// defense.
pub const POWERED_WORTH: i64 = 5000;
/// The most power-hungry defenses, whatever the raid.
pub const POWERED_MOST: usize = 3;
/// The worth of its biggest raid lately that calls for one other defense.
pub const OTHER_WORTH: i64 = 3000;
/// The other defenses it may have with no raid seen.
pub const OTHER_LEAST: usize = 2;
/// The most other defenses, whatever the raid.
pub const OTHER_MOST: usize = 4;
/// How long, in frames, a raid counts.
pub const RAID_FRAMES: u32 = 5400;

/// A base defense `TowerCaps=` caps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tower {
    /// One that costs [`POWERED_COST`] or more and draws power.
    Powered,
    /// One whose weapons hit aircraft; `ground` when they hit the ground
    /// too (a gattling cannon).
    AntiAir { ground: bool },
    /// Any other.
    Other,
}

/// The weapons of `ty` it fires (not `NeverUse=`), with their projectiles.
fn weapons<'r>(
    rules: &'r RuleSet,
    ty: &'r ObjectType,
) -> impl Iterator<
    Item = (
        &'r crate::rules::weapon_type::WeaponType,
        Option<&'r crate::rules::projectile_type::ProjectileType>,
    ),
> + 'r {
    ty.weapon_list
        .iter()
        .flatten()
        .filter_map(|name| rules.weapon(name))
        .filter(|weapon| !weapon.never_use)
        .map(|weapon| {
            (
                weapon,
                weapon
                    .projectile
                    .as_deref()
                    .and_then(|name| rules.projectile(name)),
            )
        })
}

/// A weapon's reach in cells.
fn cells(weapon: &crate::rules::weapon_type::WeaponType) -> i32 {
    if weapon.range_leptons < 0 {
        64
    } else {
        weapon.range_leptons / 256
    }
}

/// The farthest reach, in cells, of `ty`'s weapons that hit aircraft; 0
/// without one.
pub fn air_reach(rules: &RuleSet, ty: &ObjectType) -> i32 {
    weapons(rules, ty)
        .filter(|(_, projectile)| projectile.is_some_and(|projectile| projectile.aa))
        .map(|(weapon, _)| cells(weapon))
        .max()
        .unwrap_or(0)
}

/// The farthest reach, in cells, of `ty`'s weapons that hit the ground (a
/// weapon without a projectile does); `None` without one.
fn ground_reach(rules: &RuleSet, ty: &ObjectType) -> Option<i32> {
    weapons(rules, ty)
        .filter(|(_, projectile)| projectile.is_none_or(|projectile| projectile.ag))
        .map(|(weapon, _)| cells(weapon))
        .max()
}

/// The stock Psychic Tower and Grand Cannon omit IsBaseDefense. Require
/// a usable weapon so unarmed combat buildings do not consume tower slots.
pub(crate) fn base_defense(rules: &RuleSet, ty: &ObjectType) -> bool {
    ty.is_base_defense
        || (ty.build_cat == Some(BuildCategory::Combat)
            && ty.cost >= POWERED_COST
            && ty.power < 0
            && weapons(rules, ty).next().is_some())
}

pub fn siege_cannon(rules: &RuleSet, ty: &ObjectType) -> bool {
    ty.category == crate::rules::object_type::ObjectCategory::Building
        && !ty.required_houses.is_empty()
        && ty.cost >= POWERED_COST
        && ty.power < 0
        && base_defense(rules, ty)
        && ground_reach(rules, ty).is_some_and(|r| r >= SIEGE_RANGE)
}

/// The kind of base defense `ty` is to `TowerCaps=`; none for what is no
/// base defense, a wall, a gate or a tank bunker.
pub fn tower(rules: &RuleSet, ty: &ObjectType) -> Option<Tower> {
    if ty.wall || ty.gate || ty.bunker || !base_defense(rules, ty) {
        return None;
    }
    if ty.cost >= POWERED_COST && ty.power < 0 {
        Some(Tower::Powered)
    } else if air_reach(rules, ty) > 0 {
        Some(Tower::AntiAir {
            ground: ground_reach(rules, ty).is_some(),
        })
    } else {
        Some(Tower::Other)
    }
}

/// A flier: an aircraft, a jumpjet (a Rocketeer) or one considered an
/// aircraft.
fn flies(ty: &ObjectType) -> bool {
    ty.category == ObjectCategory::Aircraft || ty.jumpjet || ty.considered_aircraft
}

/// What one `ty` flier weighs in the air threat: its `Cost=`; for one a
/// spawner launches (`Spawned=`: a Carrier's Hornet, a Dreadnought's or a
/// Boomer's missile), the most any type that `Spawns=`
/// it pays per spawn (`Cost=` / `SpawnsNumber=`) when that is more. A
/// Hornet costs 50, but its Carrier's 2000 buys three. It is read from the
/// rules by type, so a flier weighs the same whether its spawner is seen,
/// unknown or dead; one that no type spawns weighs its own `Cost=`.
pub fn flier_worth(rules: &RuleSet, ty: &ObjectType) -> i64 {
    let own = i64::from(ty.cost.max(0));
    if !ty.spawned {
        return own;
    }
    rules
        .all_objects()
        .filter(|spawner| {
            spawner.spawns_number > 0
                && spawner
                    .spawns
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id))
        })
        .map(|spawner| i64::from(spawner.cost.max(0)) / i64::from(spawner.spawns_number))
        .fold(own, i64::max)
}

// Both a full map diagonal and a modded weapon range can exceed
// i32 when squared. Widen before either multiplication.
pub(crate) fn distance_sq(a: (u16, u16), b: (u16, u16)) -> i64 {
    let dx = i64::from(a.0) - i64::from(b.0);
    let dy = i64::from(a.1) - i64::from(b.1);
    dx * dx + dy * dy
}

/// Use the same yard for planning a new defense and placing it after
/// construction. A single yard leaves the existing base center alone.
pub fn industrial_center(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    yard_center(entities, interner, rules, owner, false)
}

/// Losing the original yard must not remove air cover from the remaining
/// outpost. Only defense uses a surviving industrial cluster as its anchor.
pub fn defense_center(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    yard_center(entities, interner, rules, owner, true)
}

fn yard_center(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    defense: bool,
) -> Option<(u16, u16)> {
    let mut yards = Vec::new();
    let mut industry = Vec::new();
    for &id in entities.owned_ids(owner, EntityCategory::Structure) {
        let Some((entity, hot)) = entities.get_with_hot(id) else {
            continue;
        };
        if !hot.status().is_live_on_map(hot.is_alive())
            || hot.status().is_dying()
            || entity.building_down(hot.mission())
            || hot.mission().queued().known() == Some(crate::sim::mission::MissionType::Selling)
        {
            continue;
        }
        let Some(ty) =
            interner.object_type_in_category(entity.type_ref(), ObjectCategory::Building, rules)
        else {
            continue;
        };
        let pos = (entity.position.rx(), entity.position.ry());
        if ty.construction_yard {
            yards.push((id, pos));
        } else if ty.factory_type().is_some()
            || crate::sim::commander_bridge::is_refinery(rules, ty)
        {
            industry.push(pos);
        }
    }
    if let [(_, yard)] = yards.as_slice() {
        if !defense || industry.iter().any(|&at| distance_sq(at, *yard) <= 16 * 16) {
            return None;
        }
        return industry.iter().copied().find(|&at|
            industry.iter().filter(|&&p| distance_sq(at, p) <= 16 * 16).nth(1).is_some());
    }
    yards
        .into_iter()
        .min_by_key(|&(id, yard)| {
            let count = industry
                .iter()
                .filter(|&&cell| distance_sq(yard, cell) <= 16 * 16)
                .count();
            (std::cmp::Reverse(count), id)
        })
        .map(|(_, pos)| pos)
}

/// The normal opening shot against a land contact. A primary that
/// cannot reach the target does not by itself select the secondary.
fn land_weapon<'a>(
    rules: &'a RuleSet,
    unit: &ObjectType,
    target: Option<&ObjectType>,
) -> Option<&'a crate::rules::weapon_type::WeaponType> {
    if unit.land_targeting == 1 {
        return None;
    }
    let primary = rules.weapon(unit.primary()?)?;
    let secondary = unit
        .weapon_at(crate::rules::object_type::WEAPON_SLOT_SECONDARY)
        .and_then(|name| rules.weapon(name))
        .filter(|w| !w.never_use);
    if unit.land_targeting == 2 && secondary.is_none() {
        return None;
    }
    let immune = |weapon| {
        target.is_some_and(|t| {
            crate::sim::combat::combat_weapon::verses_is_zero(
                rules.weapon_warhead(weapon),
                t.armor_id(),
            )
        })
    };
    let gun = secondary
        .filter(|w| {
            !unit.is_gattling && !immune(w) && (unit.land_targeting == 2 || immune(primary))
        })
        .unwrap_or(primary);
    let projectile = gun
        .projectile
        .as_deref()
        .and_then(|name| rules.projectile(name));
    (!gun.never_use
        && cells(gun) > 0
        && projectile.is_none_or(|p| p.ag && !(rules.kratos() && p.aa && p.aa_only)))
    .then_some(gun)
}

fn damaging_land_weapon<'a>(
    rules: &'a RuleSet,
    unit: &ObjectType,
    target: &ObjectType,
) -> Option<&'a crate::rules::weapon_type::WeaponType> {
    let gun = land_weapon(rules, unit, Some(target))?;
    let armor = rules.weapon_warhead(gun)?.interaction(target.armor_id());
    (gun.damage > 0
        && armor.can_fire()
        && (unit.category != ObjectCategory::Building || armor.can_passively_acquire())
        && f64::from_bits(armor.multiplier().bits()) > 0.0)
        .then_some(gun)
}

/// Estimate the cell where the raider can start shooting. A tower on
/// the far side of a yard may be unable to reach this approach.
fn yard_approach(yard: (u16, u16), size: (u16, u16), from: (u16, u16), range: i32) -> (u16, u16) {
    let nearest = |origin: u16, width: u16, at: u16| {
        at.clamp(origin, origin.saturating_add(width.saturating_sub(1)))
    };
    let edge = (
        nearest(yard.0, size.0, from.0),
        nearest(yard.1, size.1, from.1),
    );
    let d = distance_sq(edge, from);
    let reach = i64::from(range);
    if d <= reach * reach {
        return from;
    }
    let length = (d * 256 * 256).isqrt();
    let project = |start: u16, end: u16| {
        let delta = i64::from(start.abs_diff(end)) * reach * 256;
        let step = ((delta + length / 2) / length) as u16;
        if start < end {
            start.saturating_add(step)
        } else {
            start.saturating_sub(step)
        }
    };
    (project(edge.0, from.0), project(edge.1, from.1))
}

/// A contact and the approach a new defense must cover.
#[derive(Clone, Copy)]
pub struct YardRaid {
    pub type_id: InternedId,
    pub cell: (u16, u16),
    pub(crate) center: (i32, i32),
    pub(crate) approach: (u16, u16),
}

pub(crate) fn yard_air_request(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    frame: u32,
    tower: &ObjectType,
) -> bool {
    let Some(brain) = houses.get(&owner).and_then(|h| h.vera_commander()) else { return false };
    let Some(core) = defense_center(entities, interner, rules, owner) else { return false };
    let contacts = brain.memory.objects.values().filter(|e| {
        !e.building && e.owner != owner && !e.lost && e.hp > 0
            && frame.saturating_sub(e.seen) <= 2700
            && interner.object_type(e.type_id, rules).is_some_and(|ty| flies(ty) && yard_gun(rules, tower, ty))
    }).map(|e| (e.type_id, e.cell)).collect::<Vec<_>>();
    !contacts.is_empty() && entities.owned_ids(owner, EntityCategory::Structure).iter().any(|&id| {
        entities.get(id).is_some_and(|yard| {
            !yard_raiders(entities, interner, rules, owner, core, yard, contacts.iter().copied()).is_empty()
        })
    })
}

/// The nearest short-range attacker of each type at a remote yard.
/// Decide which guns work once per type, even in a large formation.
pub fn yard_raiders(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    core: (u16, u16),
    yard: &crate::sim::game_entity::GameEntity,
    enemies: impl Iterator<Item = (InternedId, (u16, u16))>,
) -> Vec<YardRaid> {
    let site = (yard.position.rx(), yard.position.ry());
    if distance_sq(site, core) <= 14 * 14 {
        return Vec::new();
    }
    let Some((_, hot)) = entities.get_with_hot(yard.stable_id()) else {
        return Vec::new();
    };
    if !hot.status().is_live_on_map(hot.is_alive())
        || hot.status().is_dying()
        || yard.building_down(hot.mission())
        || hot.mission().queued().known() == Some(crate::sim::mission::MissionType::Selling)
    {
        return Vec::new();
    }
    let Some(building) = interner
        .object_type_in_category(yard.type_ref(), ObjectCategory::Building, rules)
        .filter(|b| b.construction_yard)
    else {
        return Vec::new();
    };
    let mut coverage = std::collections::BTreeMap::new();
    let mut closest = std::collections::BTreeMap::new();
    for (id, cell) in enemies {
        let distance = distance_sq(site, cell);
        if distance > 24 * 24 || distance >= distance_sq(core, cell) {
            continue;
        }
        let Some((reach, guns)) = coverage.entry(id).or_insert_with(|| {
            let unit = interner.object_type(id, rules)?;
            if !matches!(
                unit.category,
                ObjectCategory::Infantry | ObjectCategory::Vehicle
            ) || unit.naval
                || unit.airport_bound
                || unit.harvester
                || unit.resource_gatherer
                || unit.slaved
                || unit.engineer
                || unit.spawned
                || unit.missile_spawn
            {
                return None;
            }
            let reach = damaging_land_weapon(rules, unit, building)
                .map(cells)
                .filter(|&r| flies(unit) || r <= 7)?;
            let guns: Vec<_> = entities
                .owned_ids(owner, EntityCategory::Structure)
                .iter()
                .filter_map(|&id| {
                    let (defense, hot) = entities.get_with_hot(id)?;
                    let status = hot.status();
                    let at = (defense.position.rx(), defense.position.ry());
                    if distance_sq(at, site) > 10 * 10
                        || !status.is_live_on_map(hot.is_alive())
                        || status.is_dying()
                        || defense.building_down(hot.mission())
                        || hot.mission().queued().known()
                            == Some(crate::sim::mission::MissionType::Selling)
                        || status.is_warped_out()
                        || status.is_offline()
                        || defense.emp_remaining() > 0
                        || !defense.building_online()
                    {
                        return None;
                    }
                    let ty = interner.object_type_in_category(
                        defense.type_ref(),
                        ObjectCategory::Building,
                        rules,
                    )?;
                    let range = yard_gun_range(rules, ty, unit)?;
                    let (w, h) = ty.foundation.dimensions();
                    let center = (at.0.saturating_add(w / 2), at.1.saturating_add(h / 2));
                    Some((center, range))
                })
                .collect();
            Some((reach, guns))
        }) else {
            continue;
        };
        let approach = yard_approach(site, building.foundation.dimensions(), cell, *reach);
        if guns
            .iter()
            .any(|(center, range)| range.contains(&distance_sq(*center, approach)))
        {
            continue;
        }
        // A covered contact must not hide an uncovered one of its type.
        let entry = closest.entry(id).or_insert((distance, cell, approach));
        *entry = (*entry).min((distance, cell, approach));
    }
    let (w, h) = crate::sim::ai_base_site::foundation_size(building);
    let center = (i32::from(site.0) + w / 2, i32::from(site.1) + h / 2);
    let mut raids: Vec<_> = closest
        .into_iter()
        .map(|(type_id, (_, cell, approach))| YardRaid {
            type_id,
            cell,
            center,
            approach,
        })
        .collect();
    raids.sort_unstable_by_key(|raid| (distance_sq(site, raid.cell), raid.cell, raid.type_id));
    raids
}

/// Both the advertised role and the weapon must fit the attacker.
pub fn yard_gun(rules: &RuleSet, tower: &ObjectType, attacker: &ObjectType) -> bool {
    yard_gun_range(rules, tower, attacker).is_some()
}

/// Legal squared distances in cells for the selected gun.
pub(crate) fn yard_gun_range(
    rules: &RuleSet,
    tower: &ObjectType,
    attacker: &ObjectType,
) -> Option<std::ops::RangeInclusive<i64>> {
    let airborne = flies(attacker);
    let fits = airborne || match attacker.category {
        ObjectCategory::Infantry => tower.anti_infantry_value > 0,
        ObjectCategory::Vehicle => tower.anti_armor_value > 0,
        _ => false,
    };
    // The commander buys a standalone gun that acquires its own targets.
    // Occupants supply their own weapons to a garrison.
    if !fits
        || !tower.is_base_defense
        || !tower.can_passive_acquire
        || tower.can_be_occupied
        || tower.wall
        || tower.gate
        || tower.naval
        || tower.bunker
        || tower.refinery
        || tower.construction_yard
        || crate::sim::superweapon::type_super_weapons(tower)
            .next()
            .is_some()
    {
        return None;
    }
    const CELL_SQUARED: i64 = 256 * 256;
    let w = if airborne {
        // Match the anti-air weapon against the actual flier. A longer
        // ground weapon on the same tower cannot cover this approach.
        weapons(rules, tower).find_map(|(gun, projectile)| {
            let armor = rules.weapon_warhead(gun)?.interaction(attacker.armor_id());
            (projectile?.aa && gun.damage > 0 && cells(gun) > 0 && armor.can_fire()
                && armor.can_passively_acquire() && f64::from_bits(armor.multiplier().bits()) > 0.0)
                .then_some(gun)
        })?
    } else {
        damaging_land_weapon(rules, tower, attacker)?
    };
    let near = i64::from(w.minimum_range_leptons.max(0));
    let far = if w.range_leptons < 0 {
        i64::from(cells(w)) * 256
    } else {
        i64::from(w.range_leptons)
    };
    let inner = (near * near + CELL_SQUARED - 1) / CELL_SQUARED;
    let outer = far * far / CELL_SQUARED;
    (inner <= outer).then_some(inner..=outer)
}

/// The enemy fliers its commander knows that threaten its buildings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AirThreat {
    /// Missiles the known ships in striking distance can launch together.
    pub salvo: usize,
    /// Payloads still lacking cover over at least one threatened building.
    pub uncovered_missiles: Vec<ArmorId>,
    /// Their worth ([`flier_worth`]) scaled by their health.
    pub value: i64,
    /// Each building they threaten lies in the reach of [`AIR_COVER`] or
    /// more of its defenses that hit aircraft (none threatened: false).
    pub covered: bool,
}

/// One of its standing buildings.
struct Own<'r> {
    cell: (u16, u16),
    gun_online: bool,
    ty: &'r ObjectType,
}

fn own_buildings<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &'r RuleSet,
    owner: InternedId,
) -> Vec<Own<'r>> {
    entities
        .values_of_category_with_status(EntityCategory::Structure)
        .filter(|(entity, status)| {
            entity.owner() == owner && status.is_object_alive() && !status.in_limbo()
        })
        .filter_map(|(entity, status)| {
            Some(Own {
                cell: (entity.position.rx(), entity.position.ry()),
                ty: interner.object_type_in_category(
                    entity.type_ref(),
                    ObjectCategory::Building,
                    rules,
                )?,
                gun_online: gun_online(entity, status),
            })
        })
        .collect()
}

pub(crate) fn gun_online(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
) -> bool {
    !status.is_dying()
        && !status.is_warped_out()
        && !status.is_offline()
        && entity.emp_remaining() <= 0
        && entity.building_online()
}

fn land_payload(rules: &RuleSet, child: &ObjectType) -> bool {
    child.missile_spawn
        || (child.spawned
            && flies(child)
            && child.land_targeting != 1
            && child.naval_targeting != 2
            && land_weapon(rules, child, None).is_some())
}

#[derive(Clone, Copy)]
pub(crate) struct NavalLaunch {
    pub radius: i32,
    pub shots: usize,
    armor: ArmorId,
}

/// Warning radius and simultaneous missiles. Conventional carrier
/// aircraft still contribute their value but no missile count.
pub(crate) fn naval_launch(rules: &RuleSet, ty: &ObjectType) -> Option<NavalLaunch> {
    if !ty.naval
        || ty.category != ObjectCategory::Vehicle
        || ty.land_targeting == 1
        || ty.spawns_number <= 0
    {
        return None;
    }
    let child = rules.object_in_category(ObjectCategory::Aircraft, ty.spawns.as_deref()?)?;
    if !land_payload(rules, child) || child.land_targeting == 1 {
        return None;
    }
    let range = cells(land_weapon(rules, ty, None).filter(|w| w.spawner)?);
    Some(NavalLaunch {
        radius: range
            + if child.missile_spawn {
                2 * AIR_MARGIN
            } else {
                AIR_MARGIN
            },
        shots: if child.missile_spawn {
            ty.spawns_number as usize
        } else {
            0
        },
        armor: child.armor_id(),
    })
}

/// Count only autonomous interceptors. Empty garrisons and manual
/// weapons cannot engage an incoming salvo on their own.
pub(crate) fn interceptor_reach(rules: &RuleSet, tower: &ObjectType, armor: ArmorId) -> i32 {
    if !base_defense(rules, tower)
        || !tower.can_passive_acquire
        || tower.can_be_occupied
        || tower.naval
        || tower.wall
        || tower.gate
        || tower.bunker
        || tower.refinery
        || tower.construction_yard
        || crate::sim::superweapon::type_super_weapons(tower)
            .next()
            .is_some()
    {
        return 0;
    }
    weapons(rules, tower)
        .filter(|(weapon, projectile)| {
            weapon.damage > 0
                && projectile.is_some_and(|p| p.aa)
                && (weapon.range_leptons < 0 || weapon.minimum_range_leptons < weapon.range_leptons)
                && rules.weapon_warhead(weapon).is_some_and(|wh| {
                    let hit = wh.interaction(armor);
                    hit.can_fire()
                        && hit.can_passively_acquire()
                        && f64::from_bits(hit.multiplier().bits()) > 0.0
                })
        })
        .map(|(weapon, _)| cells(weapon))
        .max()
        .unwrap_or(0)
}

impl AirThreat {
    pub fn can_intercept(&self, rules: &RuleSet, tower: &ObjectType) -> bool {
        self.uncovered_missiles.is_empty()
            || self
                .uncovered_missiles
                .iter()
                .any(|&armor| interceptor_reach(rules, tower, armor) > 2)
    }
}

/// The local salvo sets the number of guns. Check each payload against
/// its own armor and keep the closest approach for placing a new gun.
#[derive(Clone, Default)]
pub(crate) struct Incoming {
    shots: usize,
    approaches: Vec<(ArmorId, i64, (u16, u16))>,
}

impl Incoming {
    pub fn add(&mut self, launch: NavalLaunch, distance: i64, from: (u16, u16)) {
        if launch.shots == 0 {
            return;
        }
        self.shots = self.shots.saturating_add(launch.shots);
        if let Some((_, d, cell)) = self
            .approaches
            .iter_mut()
            .find(|(a, ..)| *a == launch.armor)
        {
            (*d, *cell) = (*d, *cell).min((distance, from));
        } else {
            self.approaches.push((launch.armor, distance, from));
        }
    }

    pub fn uncovered<'a>(
        &'a self,
        rules: &'a RuleSet,
        at: (u16, u16),
        guns: &'a [((u16, u16), &'a ObjectType)],
    ) -> impl Iterator<Item = (usize, ArmorId, i64, (u16, u16))> + 'a {
        let needed = AIR_COVER.max(self.shots.min(3));
        self.approaches
            .iter()
            .filter_map(move |&(armor, distance, from)| {
                let cover = guns
                    .iter()
                    .filter(|&&(cell, tower)| {
                        let reach = interceptor_reach(rules, tower, armor);
                        reach > 0 && distance_sq(at, cell) <= i64::from(reach).pow(2)
                    })
                    .take(needed)
                    .count();
                (cover < needed).then_some((cover, armor, distance, from))
            })
    }
}

fn air_threat_of(
    warn_bombers: bool,
    memory: &Memory,
    interner: &StringInterner,
    rules: &RuleSet,
    own: &[Own<'_>],
) -> AirThreat {
    let targets: Vec<(u16, u16)> = own
        .iter()
        .filter(|building| {
            !building.ty.wall
                && (!warn_bombers || !building.ty.gate)
                && !base_defense(rules, building.ty)
        })
        .map(|building| building.cell)
        .collect();
    // A launcher can account only for payloads from its own house.
    let mut naval = std::collections::BTreeMap::new();
    let mut value = 0_i64;
    let mut salvo = 0usize;
    // Missiles bound for a different shore do not increase the number
    // of guns needed over this particular building.
    let mut threatened = vec![None::<Incoming>; targets.len()];
    let mut bombers = vec![0usize; targets.len()];
    for object in memory.objects.values() {
        if object.building {
            continue;
        }
        let Some(ty) = interner.object_type(object.type_id, rules) else {
            continue;
        };
        if ty.spawned && !land_payload(rules, ty) {
            continue;
        }
        let launch = if warn_bombers && !object.lost && object.hp > 0 {
            naval_launch(rules, ty)
        } else {
            None
        };
        if !flies(ty) && launch.is_none() {
            continue;
        }
        // The missile itself has no gun. A launcher gets advance warning
        // based on its working spawner weapon.
        let Some(reach) = launch
            .map(|ship| ship.radius - AIR_MARGIN)
            .or_else(|| ground_reach(rules, ty))
            .or_else(|| ty.missile_spawn.then_some(0))
        else {
            continue;
        };
        let missiles = launch.map_or(0, |ship| ship.shots);
        // Bombers have almost no weapon range. Waiting for that range
        // leaves no time to finish a tower before the first bomb lands.
        let bomber = launch.is_none()
            && warn_bombers
            && !object.lost
            && !ty.airport_bound
            && !ty.spawned
            && ty.speed <= 6
            && reach <= 3
            && ty.passengers == 0;
        let near = if let Some(ship) = launch {
            ship.radius
        } else if bomber {
            // A short-range heavy aircraft can cross the old warning
            // radius before a second interceptor is built.
            (AIR_REACH + ty.speed.clamp(1, 6) * 4).min(44)
        } else if ty.airport_bound {
            AIR_REACH
        } else {
            reach + AIR_MARGIN
        };
        let near_sq = i64::from(near).pow(2);
        let hit_sq = if bomber {
            near_sq
        } else {
            i64::from((reach + AIR_MARGIN).max(AIR_MARGIN * 2)).pow(2)
        };
        let mut threatens = false;
        for (index, &cell) in targets.iter().enumerate() {
            let distance = distance_sq(cell, object.cell);
            if distance <= near_sq {
                threatens = true;
                // A jet's own reach is small; what it may strike is the
                // building it is over.
                if distance <= hit_sq {
                    bombers[index] += usize::from(bomber);
                    let approach = threatened[index].get_or_insert_default();
                    if let Some(ship) = launch {
                        approach.add(ship, distance, object.cell);
                    }
                }
            }
        }
        if threatens {
            salvo = salvo.saturating_add(missiles);
            let health = i64::from(object.hp.max(0));
            let most = i64::from(ty.strength.max(1));
            let worth = flier_worth(rules, ty) * health.min(most) / most;
            if launch.is_some() {
                let key = (
                    object.owner,
                    ty.spawns
                        .as_deref()
                        .unwrap_or_default()
                        .to_ascii_uppercase(),
                );
                naval.entry(key).or_insert([0_i64; 2])[0] += worth;
            } else if warn_bombers && (ty.missile_spawn || ty.spawned) {
                let key = (object.owner, ty.id.to_ascii_uppercase());
                naval.entry(key).or_insert([0_i64; 2])[1] += worth;
            } else {
                value += worth;
            }
        }
    }
    let guns: Vec<_> = own
        .iter()
        .filter(|building| {
            base_defense(rules, building.ty) && (!warn_bombers || building.gun_online)
        })
        .map(|building| (building.cell, building.ty))
        .collect();
    let defenses: Vec<_> = guns
        .iter()
        .filter_map(|&(cell, ty)| {
            let reach = air_reach(rules, ty);
            (reach > 0).then_some((cell, i64::from(reach).pow(2)))
        })
        .collect();
    let mut uncovered_missiles = Vec::new();
    let mut any = false;
    let mut covered = true;
    for ((&cell, incoming), count) in targets.iter().zip(&threatened).zip(bombers) {
        let Some(incoming) = incoming else {
            continue;
        };
        any = true;
        if incoming.shots == 0 || count > 0 {
            let needed = (AIR_COVER + count.saturating_sub(1)).min(AIR_MOST);
            covered &= defenses
                .iter()
                .filter(|&&(at, r)| distance_sq(at, cell) <= r)
                .take(needed)
                .count()
                >= needed;
        }
        for (_, armor, ..) in incoming.uncovered(rules, cell, &guns) {
            covered = false;
            if !uncovered_missiles.contains(&armor) {
                uncovered_missiles.push(armor);
            }
        }
    }
    AirThreat {
        salvo,
        uncovered_missiles,
        value: value
            + naval
                .values()
                .map(|&[ship, payload]| ship.max(payload))
                .sum::<i64>(),
        covered: any && covered,
    }
}

/// The enemy fliers in its commander's `memory` that threaten house
/// `owner`'s buildings: an aircraft that reloads at an airfield
/// within [`AIR_REACH`] cells of one, any other flier armed against the
/// ground within its weapons' reach and [`AIR_MARGIN`] cells (a missile
/// within [`AIR_MARGIN`] cells). Their worth ([`flier_worth`]),
/// and whether each building in their reach (and [`AIR_MARGIN`], at least
/// twice that) is already covered.
pub fn air_threat(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    memory: &Memory,
) -> AirThreat {
    let own = own_buildings(entities, interner, rules, owner);
    air_threat_of(false, memory, interner, rules, &own)
}

/// The raid that counts at `frame`: the one its commander keeps to size its
/// home guard (`raid`, seen at `raid_frame`: the biggest lately, which a
/// smaller raid replaces only once it is old), for [`RAID_FRAMES`] frames
/// after it saw it; 0 once older.
pub fn recent_raid(raid: i64, raid_frame: u32, frame: u32) -> i64 {
    if frame.saturating_sub(raid_frame) <= RAID_FRAMES {
        raid.max(0)
    } else {
        0
    }
}

/// One per `worth` of `value`, rounded up, held within `least..=most`.
fn per(value: i64, worth: i64, least: usize, most: usize) -> usize {
    let count = (value.max(0) as u64).div_ceil(worth as u64);
    usize::try_from(count)
        .unwrap_or(usize::MAX)
        .clamp(least, most)
}

/// What house `owner`'s base defenses and power stand at, as `TowerCaps=`
/// counts them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Towers {
    /// What its power plants make less what its buildings draw, by type
    /// (rated: not scaled by health, no Bio Reactor occupants).
    pub spare_power: i64,
    /// Its defenses that hit aircraft ([`Tower::AntiAir`]).
    pub anti_air: usize,
    /// Separated construction sites outside the industrial core. Only a
    /// requested weapon for a local raid can use this reserve.
    pub remote_yards: usize,
    /// Its power-hungry defenses ([`Tower::Powered`]).
    pub powered: usize,
    /// Use a separate Grand Cannon allowance for adaptive France.
    pub siege_reserve: bool,
    pub cannons: usize,
    /// Its other defenses, and those that hit aircraft and the ground.
    pub other: usize,
    pub air: AirThreat,
    /// The raid that counts ([`recent_raid`]).
    pub raid: i64,
    /// Range of approaching siege vehicles. Static guns must be able to reply.
    pub incoming_range: i32,
}

/// Minimum ground reach of an artillery vehicle in the Adaptive plan.
pub const SIEGE_RANGE: i32 = 9;

/// Use the current survey, including between commander turns. A column
/// already within sixteen cells threatens the site even when it stops.
pub fn siege_threatens(
    group: &crate::sim::commander_state::EnemyGroup,
    survey: u32,
    site: (u16, u16),
) -> bool {
    let distance = distance_sq(group.cell, site);
    group.seen == survey && distance <= 48 * 48
        && (distance <= 16 * 16 || group.closing_on(site) >= 3)
}

impl Towers {
    /// A damaged or disabled plant may provide less than its listed power.
    pub fn limit_to_grid(&mut self, power: &crate::sim::power_system::PowerState, frame: u32) {
        self.spare_power = self.spare_power.min(Self::live_power(power, frame));
    }

    fn live_power(power: &crate::sim::power_system::PowerState, frame: u32) -> i64 {
        let (out, drain) = power.effective_totals();
        if power.has_drained_power_source() || power.blackout_remaining(frame) > 0 {
            0
        } else {
            i64::from(out) - i64::from(drain)
        }
    }

    /// House `owner`'s, as its commander's `memory` and recent `raid`
    /// ([`recent_raid`]) weigh the threat.
    pub fn of(
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        owner: InternedId,
        memory: Option<&Memory>,
        raid: i64,
        warn_bombers: bool,
    ) -> Self {
        let own = own_buildings(entities, interner, rules, owner);
        let mut towers = Self {
            air: memory.map_or_else(AirThreat::default, |memory| {
                air_threat_of(warn_bombers, memory, interner, rules, &own)
            }),
            raid,
            ..Self::default()
        };
        if warn_bombers && own.iter().any(|b| b.ty.construction_yard)
            && let Some(core) = defense_center(entities, interner, rules, owner)
        {
            let mut posts = Vec::new();
            for yard in own.iter().filter(|b| b.ty.construction_yard) {
                if distance_sq(core, yard.cell) > 14 * 14
                    && posts.iter().all(|&at| distance_sq(at, yard.cell) > 14 * 14)
                {
                    posts.push(yard.cell);
                }
            }
            towers.remote_yards = posts.len();
        }
        for building in &own {
            if siege_cannon(rules, building.ty) {
                towers.cannons += 1;
            }
            towers.spare_power += i64::from(building.ty.power);
            match tower(rules, building.ty) {
                Some(Tower::Powered) => towers.powered += 1,
                Some(Tower::AntiAir { ground }) => {
                    towers.anti_air += 1;
                    if ground {
                        towers.other += 1;
                    }
                }
                Some(Tower::Other) => towers.other += 1,
                None => {}
            }
        }
        towers
    }

    /// House `owner`'s at `frame`, as its own commander weighs the threat.
    pub fn of_house(
        entities: &EntityStore,
        interner: &StringInterner,
        houses: &Houses,
        rules: &RuleSet,
        owner: InternedId,
        frame: u32,
    ) -> Self {
        let commander: Option<&CommanderState> =
            houses.get(&owner).and_then(|house| house.vera_commander());
        Self::with_commander(entities, interner, houses, rules, owner, frame, commander)
    }

    /// During a think the current survey belongs to the commander job.
    pub fn with_commander(
        entities: &EntityStore,
        interner: &StringInterner,
        houses: &Houses,
        rules: &RuleSet,
        owner: InternedId,
        frame: u32,
        commander: Option<&CommanderState>,
    ) -> Self {
        let mut result = Self::of(
            entities,
            interner,
            rules,
            owner,
            commander.map(|commander| &commander.memory),
            commander.map_or(0, |commander| {
                recent_raid(commander.army.raid, commander.army.raid_frame, frame)
            }),
            houses.get(&owner).and_then(|h| h.ai_rules(rules).vera_brain_tuning())
                .is_some_and(|t| t.next_gen),
        );
        result.siege_reserve=houses.get(&owner).is_some_and(|h|
            h.ai_rules(rules).vera_brain_tuning().is_some_and(|t|t.next_gen)
            && rules.all_objects().any(|ty|siege_cannon(rules,ty) && ty.required_houses.iter().any(|country|
                country.eq_ignore_ascii_case(interner.resolve(h.country().unwrap_or_else(||h.house_type_id()))))));
        if result.siege_reserve {
            for &id in entities.owned_ids(owner, EntityCategory::Structure) {
                let Some((entity, status)) = entities.get_with_status(id) else { continue };
                if !status.is_object_alive() || status.in_limbo() {
                    continue;
                }
                let Some(plant) = interner.object_type(entity.type_ref(), rules) else { continue };
                if plant.power > 0 && plant.strength > 0
                    && let Some(health) = entities.health(id)
                {
                    let missing = plant.strength.saturating_sub(health.current()).clamp(0, plant.strength);
                    result.spare_power -= (i64::from(plant.power) * i64::from(missing)
                        + i64::from(plant.strength) - 1) / i64::from(plant.strength);
                }
            }
        }
        if let Some(brain) = commander
            && houses.get(&owner).and_then(|h| h.ai_rules(rules).vera_brain_tuning())
                .is_some_and(|t| t.next_gen)
            && !brain.army.groups.is_empty()
        {
            // The commander replaces its memory on each survey. Never use
            // a retained trail with a contact from a different survey.
            let sites = own_buildings(entities, interner, rules, owner);
            result.incoming_range = brain.army.groups.iter().filter_map(|group| {
                let mut members = group.members.iter()
                    .filter_map(|id| brain.memory.objects.get(id))
                    .filter(|e| !e.lost && e.seen == group.seen);
                let first = members.next()?;
                if !sites.iter().any(|site| siege_threatens(group, first.seen, site.cell)) {
                    return None;
                }
                std::iter::once(first).chain(members)
                    .filter_map(|e| interner.object_type(e.type_id, rules))
                    .filter(|ty| !flies(ty) && !ty.naval && ty.category == ObjectCategory::Vehicle)
                    .filter_map(|ty| ground_reach(rules, ty))
                    .filter(|&range| range >= SIEGE_RANGE)
                    .max()
            }).max().unwrap_or(0);
        }
        result
    }

    fn ordinary_air_cap(&self) -> usize {
        per(self.air.value, AIR_WORTH, 1, AIR_MOST)
    }

    /// The most defenses that hit aircraft the threat calls for.
    pub fn anti_air_cap(&self) -> usize {
        self.ordinary_air_cap().max(self.air.salvo.min(5) + 1)
    }

    /// The most power-hungry defenses the raid calls for.
    pub fn powered_cap(&self) -> usize {
        per(self.raid, POWERED_WORTH, 1, POWERED_MOST)
    }

    /// The most other defenses the raid calls for.
    pub fn other_cap(&self) -> usize {
        per(self.raid, OTHER_WORTH, OTHER_LEAST, OTHER_MOST)
    }

    /// Whether its power has room for `ty`: what it draws does not take its
    /// spare power below zero.
    pub fn power_for(&self, ty: &ObjectType) -> bool {
        ty.power >= 0 || self.spare_power >= -i64::from(ty.power)
    }

    /// Whether one more defense that hits aircraft is wanted: under its
    /// cap, and not every building the threat hits covered.
    pub fn anti_air_room(&self) -> bool {
        self.anti_air < self.anti_air_cap()
            && !((self.air.value > 0 || self.air.salvo > 0) && self.air.covered)
    }

    /// Only the commander's chosen interceptor can spend the extra
    /// allowance. Check the grid again when the plan reaches that order.
    pub fn allows_request(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        power: Option<&crate::sim::power_system::PowerState>,
        frame: u32,
    ) -> bool {
        // A staffed plant can generate more than its type's base output.
        // The planning and placement checks both have the actual grid.
        if !self.power_for(ty) && self.air.value > 0 && self.anti_air_room()
            && matches!(tower(rules, ty), Some(Tower::AntiAir { .. }))
            && let Some(grid) = power
        {
            return Self::live_power(grid, frame) >= -i64::from(ty.power)
                && (self.anti_air < self.ordinary_air_cap()
                    || (!self.air.uncovered_missiles.is_empty() && self.air.can_intercept(rules, ty)));
        }
        self.allows(rules, ty)
            || (matches!(tower(rules, ty), Some(Tower::AntiAir { .. }))
                && self.anti_air_room()
                && !self.air.uncovered_missiles.is_empty()
                && self.air.can_intercept(rules, ty)
                && self.power_for(ty)
                && (ty.power >= 0
                    || power.is_some_and(|grid| Self::live_power(grid, frame) >= -i64::from(ty.power))))
    }

    /// The caller has a specific uncovered yard and a compatible weapon.
    /// Ordinary defense planning and missile coverage keep their own caps.
    pub fn yard_air_room(&self, rules: &RuleSet, ty: &ObjectType) -> bool {
        self.remote_yards > 0
            && self.anti_air < AIR_MOST.saturating_add(self.remote_yards)
            && self.power_for(ty)
            && match tower(rules, ty) {
                Some(Tower::AntiAir { .. }) => true,
                Some(Tower::Powered) => self.powered < POWERED_MOST
                    && self.powered < self.powered_cap().saturating_add(self.remote_yards)
                    && air_reach(rules, ty) > 0,
                _ => false,
            }
    }

    /// Ordinary defense nodes can use the usual air or ground budget.
    pub fn allows(&self, rules: &RuleSet, ty: &ObjectType) -> bool {
        let room = match tower(rules, ty) {
            None => return true,
            Some(Tower::Powered) if self.siege_reserve && siege_cannon(rules,ty) =>
                self.cannons < self.powered_cap().max(2) && self.powered < POWERED_MOST
                && self.spare_power+i64::from(ty.power)>=100
                && ground_reach(rules,ty).is_none_or(|range|range>=self.incoming_range),
            Some(Tower::Powered) => self.powered < self.powered_cap()
                && ground_reach(rules, ty).is_none_or(|range| range >= self.incoming_range),
            Some(Tower::AntiAir { ground }) => {
                (self.anti_air < self.ordinary_air_cap() && self.anti_air_room())
                    || (ground && self.other < self.other_cap())
            }
            Some(Tower::Other) => self.other < self.other_cap(),
        };
        room && self.power_for(ty)
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_tower_caps_tests.rs"]
mod tests;
