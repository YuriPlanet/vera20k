//! Production building (`Ctrl+G`) and support/superweapon building (`G`) guard
//! bindings and target selection.

use super::targeting::{TargetScanCtx, visible_hostile_in_radius};
use super::{
    Cell, FACTORY_EXIT_RADIUS_CELLS, GUARD_RADIUS_CELLS, GuardKind,
    SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS, cell_dist_sq, within,
};
use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::combat::combat_weapon;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::world::{ControlProjection, Simulation};

/// Behavioral mode for a support/superweapon building bound to a deploy zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SupportMode {
    /// Drops friendly combat units (e.g. ParaDrop, AmerParaDrop, UnitDelivery,
    /// DropPod) onto the zone and auto-enrolls them into GroundGuard.
    Reinforcement,
    /// Offensive/destructive superweapon (e.g. Nuke, Lightning Storm, Psychic
    /// Dominator, Genetic Mutator, Ion Cannon, EMPulse) fired when visible
    /// enemies are in the zone without friendly units in the blast center.
    OffensiveStrike,
    /// Recon/reveal superweapon (SpyPlane, PsychicReveal, SonarPulse) fired at
    /// the zone center when ready.
    Recon,
}

/// One guard-compatible superweapon attached to a support building.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SupportPowerSpec {
    pub name: String,
    pub kind: SuperWeaponKind,
    pub mode: SupportMode,
}

/// Live support building with its resolved type and guard-compatible powers.
pub(super) struct SupportBuilding<'a> {
    pub object: &'a ObjectType,
    pub powers: Vec<SupportPowerSpec>,
}

/// One superweapon binding on a support building (e.g. Tech Airport, Nuclear
/// Silo, Weather Control, American Air Force HQ).
///
/// - When `per_building == false` (retail shared house charge, e.g. multiple
///   captured Tech Airports sharing one `ParaDropSpecial`), there is at most
///   one active binding per `sw_name` globally (last-set wins).
/// - When `per_building == true` (VERA20k `SuperWeaponPerBuilding=yes` /
///   Superweapon Limit), each building keeps its own independent zone and fires
///   when `SuperWeaponInstance::charge_owner()` belongs to that building.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SupportGuard {
    pub building_id: u64,
    pub sw_name: String,
    pub sw_kind: SuperWeaponKind,
    pub mode: SupportMode,
    pub per_building: bool,
    pub center: Cell,
    pub last_fired_at: Option<u64>,
    /// When a Reinforcement superweapon is launched, newly landed owned combat
    /// units near `center` before this tick automatically join `GroundGuard`.
    pub enroll_until: Option<u64>,
}

/// A production building whose newly produced armed mobile units automatically
/// join the specified guard zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FactoryGuard {
    pub building_id: u64,
    pub center: Cell,
    pub kind: GuardKind,
}

/// Whether `id` is a friendly production building (barracks, war factory, naval
/// yard, or airfield) that can auto-enroll newly produced units into a guard
/// zone.
pub(super) fn guard_factory_alive<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<(&'a GameEntity, &'a ObjectType, GuardKind)> {
    let (entity, core) = sim.entities().get_with_core(id)?;
    let status = core.status();
    if !entity.category().is_structure()
        || !core.is_alive()
        || status.is_dying()
        || status.in_limbo()
        || !control.can_order_from(entity.owner(), owner)
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let kind = factory_guard_kind(object)?;
    Some((entity, object, kind))
}

fn factory_guard_kind(object: &ObjectType) -> Option<GuardKind> {
    match object.factory_type() {
        Some(FactoryType::AircraftType) => Some(GuardKind::Air),
        Some(FactoryType::InfantryType | FactoryType::UnitType) => Some(GuardKind::Ground),
        _ if object.unit_reload => Some(GuardKind::Air),
        _ => None,
    }
}

fn factory_produces_category(building_obj: &ObjectType, category: EntityCategory) -> bool {
    match category {
        EntityCategory::Infantry => building_obj.factory_type() == Some(FactoryType::InfantryType),
        EntityCategory::Unit => building_obj.factory_type() == Some(FactoryType::UnitType),
        EntityCategory::Aircraft => {
            building_obj.factory_type() == Some(FactoryType::AircraftType)
                || building_obj.unit_reload
        }
        _ => false,
    }
}

/// Find the closest friendly production building capable of producing `unit`
/// within [`FACTORY_EXIT_RADIUS_CELLS`] (or already in radio contact, e.g. an
/// airfield pad).
pub(super) fn find_nearest_compatible_factory(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    unit_id: u64,
    unit: &GameEntity,
) -> Option<u64> {
    let unit_cell = (unit.position.rx(), unit.position.ry());
    let category = unit.category();
    let mut best: Option<((bool, i64, u64), u64)> = None;
    for candidate in sim.entities().values() {
        let candidate_id = candidate.stable_id();
        let Some((building, building_obj, _)) =
            guard_factory_alive(sim, control, rules, candidate_id, owner)
        else {
            continue;
        };
        if !factory_produces_category(building_obj, category) {
            continue;
        }
        let radio_linked = building.seldom.radio_contacts.contains(unit_id)
            || unit.seldom.radio_contacts.contains(candidate_id);
        let bcell = (building.position.rx(), building.position.ry());
        let dist_sq = cell_dist_sq(unit_cell, bcell);
        if !radio_linked && dist_sq > FACTORY_EXIT_RADIUS_CELLS * FACTORY_EXIT_RADIUS_CELLS {
            continue;
        }
        let key = (!radio_linked, dist_sq, candidate_id);
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, candidate_id));
        }
    }
    best.map(|(_, id)| id)
}

/// Classify a [`SuperWeaponKind`] into its support-guard automation mode.
/// Defensive/two-click/toggle powers return `None`.
fn support_mode_for_kind(kind: SuperWeaponKind) -> Option<SupportMode> {
    match kind {
        SuperWeaponKind::ParaDrop
        | SuperWeaponKind::AmerParaDrop
        | SuperWeaponKind::UnitDelivery
        | SuperWeaponKind::DropPod => Some(SupportMode::Reinforcement),
        SuperWeaponKind::MultiMissile
        | SuperWeaponKind::LightningStorm
        | SuperWeaponKind::PsychicDominator
        | SuperWeaponKind::GeneticConverter
        | SuperWeaponKind::GenericWarhead
        | SuperWeaponKind::IonCannon
        | SuperWeaponKind::EMPulse
        | SuperWeaponKind::HunterSeeker => Some(SupportMode::OffensiveStrike),
        SuperWeaponKind::SpyPlane
        | SuperWeaponKind::PsychicReveal
        | SuperWeaponKind::SonarPulse => Some(SupportMode::Recon),
        _ => None,
    }
}

/// Whether an offensive superweapon can cause significant friendly fire around
/// its detonation point and must avoid cells near friendly/allied forces.
fn support_needs_friendly_clearance(kind: SuperWeaponKind) -> bool {
    matches!(
        kind,
        SuperWeaponKind::MultiMissile
            | SuperWeaponKind::LightningStorm
            | SuperWeaponKind::PsychicDominator
            | SuperWeaponKind::GeneticConverter
            | SuperWeaponKind::GenericWarhead
            | SuperWeaponKind::IonCannon
    )
}

/// Whether `id` is a friendly support/superweapon building whose attached
/// superweapon(s) can automatically operate on a deploy zone.
pub(super) fn guard_support_building_alive<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<SupportBuilding<'a>> {
    let (entity, core) = sim.entities().get_with_core(id)?;
    let status = core.status();
    if !entity.category().is_structure()
        || !core.is_alive()
        || status.is_dying()
        || status.in_limbo()
        || !control.can_order_from(entity.owner(), owner)
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let mut powers = Vec::new();
    for sw_name in [
        object.super_weapon.as_deref(),
        object.super_weapon2.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        let Some(sw_type) = rules.super_weapon(sw_name) else {
            continue;
        };
        let Some(mode) = support_mode_for_kind(sw_type.kind) else {
            continue;
        };
        if !powers
            .iter()
            .any(|spec: &SupportPowerSpec| spec.name.eq_ignore_ascii_case(sw_name))
        {
            powers.push(SupportPowerSpec {
                name: sw_name.to_string(),
                kind: sw_type.kind,
                mode,
            });
        }
    }
    if powers.is_empty() {
        return None;
    }
    Some(SupportBuilding { object, powers })
}

/// Choose the highest-value visible enemy cluster inside `GUARD_RADIUS_CELLS`
/// of `center` for an offensive superweapon, skipping aim cells with friendly
/// or allied units/buildings within [`SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS`].
pub(super) fn find_support_strike_cell(
    ctx: TargetScanCtx<'_>,
    center: Cell,
    kind: SuperWeaponKind,
) -> Option<Cell> {
    let infantry_only = kind == SuperWeaponKind::GeneticConverter;
    let check_friendly_fire = support_needs_friendly_clearance(kind);

    let mut enemies: Vec<(u64, Cell, i64)> = Vec::new();
    let mut friendlies: Vec<Cell> = Vec::new();

    for (_, entity, core) in ctx.sim.entities().iter_with_core() {
        let status = core.status();
        if !core.is_alive()
            || status.is_dying()
            || status.in_limbo()
            || ctx
                .sim
                .entities()
                .passenger_role(entity.stable_id())
                .is_inside_transport()
            || status.is_warped_out()
        {
            continue;
        }
        let cell = (entity.position.rx(), entity.position.ry());
        if combat_weapon::is_ally_by_object(
            Some(ctx.sim.house_alliances()),
            ctx.sim.interner(),
            ctx.owner,
            entity.owner(),
        ) {
            if check_friendly_fire
                && within(
                    cell,
                    center,
                    GUARD_RADIUS_CELLS + SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS,
                )
            {
                friendlies.push(cell);
            }
            continue;
        }
        if infantry_only && !entity.category().is_infantry() {
            continue;
        }
        let Some((obj, cell)) = visible_hostile_in_radius(ctx, entity, center, GUARD_RADIUS_CELLS)
        else {
            continue;
        };
        let weight = i64::from(obj.cost.max(obj.strength).max(100));
        enemies.push((entity.stable_id(), cell, weight));
    }

    if enemies.is_empty() {
        return None;
    }

    let mut best: Option<((i64, i64, u64), Cell)> = None;
    for &(id, cell, _) in &enemies {
        if check_friendly_fire
            && friendlies
                .iter()
                .any(|&fcell| within(cell, fcell, SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS))
        {
            continue;
        }
        let cluster_score: i64 = enemies
            .iter()
            .filter(|&&(_, other_cell, _)| within(cell, other_cell, 3))
            .map(|&(_, _, weight)| weight)
            .sum();
        let key = (-cluster_score, cell_dist_sq(center, cell), id);
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, cell));
        }
    }
    best.map(|(_, cell)| cell)
}

/// Build one factory guard binding for `building_id` at `clicked`.
pub(super) fn factory_guard_for(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    building_id: u64,
    clicked: Cell,
) -> Option<FactoryGuard> {
    let (_, _, kind) = guard_factory_alive(sim, control, rules, building_id, owner)?;
    let center = if sim.playfield_bounds().is_some() {
        sim.clamped_click_cell(clicked)
    } else {
        clicked
    };
    Some(FactoryGuard {
        building_id,
        center,
        kind,
    })
}

/// Build one or more support/superweapon deployment bindings for `building_id`
/// at `clicked` (one per guard-compatible superweapon attached to the building).
pub(super) fn support_guards_for(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    building_id: u64,
    clicked: Cell,
) -> Vec<SupportGuard> {
    let Some(building) = guard_support_building_alive(sim, control, rules, building_id, owner)
    else {
        return Vec::new();
    };
    let center = if sim.playfield_bounds().is_some() {
        sim.clamped_click_cell(clicked)
    } else {
        clicked
    };
    let per_building = building.object.super_weapon_per_building;
    building
        .powers
        .into_iter()
        .map(|power| SupportGuard {
            building_id,
            sw_name: power.name,
            sw_kind: power.kind,
            mode: power.mode,
            per_building,
            center,
            last_fired_at: None,
            enroll_until: None,
        })
        .collect()
}
