//! Target visibility, threat prioritization, overkill estimation, ranged
//! standoff profiles, and friendly airfield dock lookup for Guard Zone.

use std::collections::BTreeMap;

use super::{
    AIR_OVERKILL_HARD_CAP_PCT, AIR_OVERKILL_SOFT_CAP_PCT, Cell, GROUND_HOLD_RADIUS_CELLS,
    GROUND_LEASH_RADIUS_CELLS, GUARD_RADIUS_CELLS, GuardKind, OVERKILL_SOFT_CAP_PCT,
    RANGED_STANDOFF_THRESHOLD_CELLS, cell_dist_sq, within,
};
use crate::app::input::context_order::{AttackAction, attack_action_with};
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::cloak_disguise::cloak_rejects_candidate;
use crate::sim::combat::{TargetKind, combat_weapon};
use crate::sim::game_entity::{GameEntity, GameEntityRuntime};
use crate::sim::intern::InternedId;
use crate::sim::world::{ControlProjection, Simulation};
use crate::util::lepton::LEPTONS_PER_CELL_I32;

/// Borrowed world context shared across target scans in one check pass.
#[derive(Clone, Copy)]
pub(super) struct TargetScanCtx<'a> {
    pub sim: &'a Simulation,
    pub control: &'a ControlProjection<'a>,
    pub rules: &'a RuleSet,
    pub owner: InternedId,
    pub viewer: InternedId,
}

/// Live acting guard unit with its resolved type.
#[derive(Clone, Copy)]
pub(super) struct ActorRef<'a> {
    pub id: u64,
    pub entity: &'a GameEntity,
    pub object: &'a ObjectType,
}

/// Range profile of a ground unit's weapon, used for standoff positioning and
/// en-route engagement.
#[derive(Debug, Clone, Copy)]
pub(super) struct WeaponProfile {
    pub range_cells: i64,
    pub min_range_cells: i64,
}

impl WeaponProfile {
    pub(super) fn is_ranged_standoff(self) -> bool {
        self.range_cells >= RANGED_STANDOFF_THRESHOLD_CELLS
    }

    pub(super) fn hold_radius(self) -> i64 {
        if self.is_ranged_standoff() {
            (self.range_cells - 1).clamp(GROUND_HOLD_RADIUS_CELLS, GUARD_RADIUS_CELLS)
        } else {
            GROUND_HOLD_RADIUS_CELLS
        }
    }

    pub(super) fn leash_radius(self) -> i64 {
        if self.is_ranged_standoff() {
            GUARD_RADIUS_CELLS
        } else {
            GROUND_LEASH_RADIUS_CELLS
        }
    }
}

/// Sort key for choosing the best target in a guard zone (smaller is better).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct CandidateRank {
    saturated: bool,
    saturation_pct: i64,
    needs_advance: bool,
    tier: u8,
    neg_priority_score: i32,
    dist_actor_sq: i64,
    dist_center_sq: i64,
    candidate_id: u64,
}

/// Overkill saturation thresholds `(soft_cap, hard_cap)` for a candidate target
/// with current health `hp`.
pub(super) fn overkill_caps(hp: i32, finite_ammo_air: bool) -> (i64, i64) {
    let hp = i64::from(hp.max(1));
    let soft_pct = if finite_ammo_air {
        AIR_OVERKILL_SOFT_CAP_PCT
    } else {
        OVERKILL_SOFT_CAP_PCT
    };
    let soft = ((hp * soft_pct) / 100).max(hp + 1);
    let hard = ((hp * AIR_OVERKILL_HARD_CAP_PCT) / 100).max(hp + 1);
    (soft, hard)
}

/// Permanent validity check for a guarding mobile unit: dead, dying, limbo,
/// captured/mind-controlled, inside a transport, or non-armed/healer units
/// cannot hold a guard assignment.
pub(super) fn guard_unit_alive<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<(&'a GameEntity, &'a ObjectType)> {
    let (entity, core) = sim.entities().get_with_core(id)?;
    let status = core.status();
    if !core.is_alive()
        || status.is_dying()
        || status.in_limbo()
        || !control.can_order_from(entity.owner(), owner)
        || entity.passenger_role().is_inside_transport()
        || !matches!(
            entity.category(),
            EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
        )
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let armed = object.primary().is_some()
        || combat_weapon::is_armed(entity, object, sim.entities(), rules, sim.interner());
    if !armed {
        return None;
    }
    // Exclude pure healers (negative primary weapon damage) so repair/medic
    // units are not ordered to attack enemies.
    let heals =
        combat_weapon::weapon_damage_value(entity, object, sim.entities(), rules, sim.interner())
            < 0;
    if heals {
        return None;
    }
    Some((entity, object))
}

/// Temporary controllability check: missile spawners mid-launch
/// (`0 < count < SpawnsNumber`), EMP'd/immobilized units, and warping chrono
/// units fail this temporarily without losing their guard zone assignment.
pub(super) fn guard_unit_orderable_now(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    id: u64,
    entity: &GameEntity,
) -> bool {
    !sim.entities().berserk_is_active(id)
        && !sim.entities().is_warped_out(id)
        && !entity.is_mission_only()
        && sim.local_techno_controllable_with(control, id, rules)
        && sim.local_techno_is_active_with(control, id, rules)
}

pub(super) fn guard_kind_for(entity: &GameEntity) -> GuardKind {
    if entity.category().is_aircraft() {
        GuardKind::Air
    } else {
        GuardKind::Ground
    }
}

pub(super) fn unit_weapon_profile(
    sim: &Simulation,
    rules: &RuleSet,
    entity: &GameEntity,
    object: &ObjectType,
) -> WeaponProfile {
    let weapon =
        combat_weapon::current_weapon(entity, object, sim.entities(), rules, sim.interner())
            .or_else(|| {
                combat_weapon::get_weapon(entity, object, 0, sim.entities(), rules, sim.interner())
            });
    let Some(weapon) = weapon else {
        return WeaponProfile {
            range_cells: 5,
            min_range_cells: 0,
        };
    };
    let range_cells = if weapon.range_leptons > 0 {
        i64::from(weapon.range_leptons / LEPTONS_PER_CELL_I32).max(1)
    } else {
        5
    };
    let min_range_cells = i64::from(weapon.minimum_range_leptons.max(0) / LEPTONS_PER_CELL_I32);
    WeaponProfile {
        range_cells,
        min_range_cells,
    }
}

/// Inspect a candidate enemy's armed weapon slots to determine whether it can
/// fire back at aircraft (`aa`) or ground units (`ag`).
fn candidate_threat_capabilities(
    sim: &Simulation,
    rules: &RuleSet,
    candidate: &GameEntity,
    candidate_obj: &ObjectType,
) -> (bool, bool) {
    if sim.entities().is_offline(candidate.stable_id()) {
        return (false, false);
    }
    let mut can_hit_air = false;
    let mut can_hit_ground = false;
    for slot in [0_i32, 1_i32] {
        let Some(weapon) = combat_weapon::get_weapon(
            candidate,
            candidate_obj,
            slot,
            sim.entities(),
            rules,
            sim.interner(),
        ) else {
            continue;
        };
        if weapon.damage <= 0 {
            continue;
        }
        if let Some(projectile) = rules.weapon_projectile(weapon) {
            if projectile.aa {
                can_hit_air = true;
            }
            if projectile.ag && !projectile.aa_only {
                can_hit_ground = true;
            }
        } else {
            can_hit_ground = true;
        }
    }
    (can_hit_air, can_hit_ground)
}

/// Select the weapon `actor` would use against `target_id` for damage and
/// warhead effectiveness estimation.
fn actor_weapon_against<'r>(
    sim: &Simulation,
    rules: &'r RuleSet,
    actor: ActorRef<'r>,
    target_id: u64,
) -> Option<&'r WeaponType> {
    let facts = combat_weapon::attacker_facts_with_gattling_stage(
        actor.entity,
        sim.entities().mission(actor.id).unwrap_or_default(),
        actor.object,
        sim.entities().gattling(actor.id).stage(),
    );
    let target_kind = TargetKind::Entity(target_id);
    let world = crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
        houses: sim.houses(),
        bombs: sim.bombs(),
        occupancy: Some(sim.occupancy()),
    };
    if let Some((_, Some(selected))) =
        crate::sim::combat::phobos_multiweapon::select_weapon_against_in_query_with_world(
            rules,
            actor.entity,
            actor.object,
            &facts,
            Some(&target_kind),
            sim.entities(),
            sim.terrain_objects(),
            sim.overlay_grid(),
            sim.session().binary_frame(),
            sim.interner(),
            None,
            Some(sim.house_alliances()),
            Some(&world),
        )
        && let Some(weapon) = rules.weapon(selected.weapon_id)
    {
        return Some(weapon);
    }
    combat_weapon::current_weapon(
        actor.entity,
        actor.object,
        sim.entities(),
        rules,
        sim.interner(),
    )
    .or_else(|| {
        combat_weapon::get_weapon(
            actor.entity,
            actor.object,
            0,
            sim.entities(),
            rules,
            sim.interner(),
        )
    })
}

/// Estimate `actor`'s expected salvo damage against `target` and warhead
/// effectiveness percentage (0..400).
pub(super) fn expected_salvo_and_effectiveness(
    sim: &Simulation,
    rules: &RuleSet,
    actor: ActorRef<'_>,
    target: &GameEntity,
    target_obj: &ObjectType,
) -> (i64, i32) {
    let Some(weapon) = actor_weapon_against(sim, rules, actor, target.stable_id()) else {
        return (1, 100);
    };
    let base_damage = weapon.damage.max(1);
    let burst = i64::from(weapon.burst.max(1));
    let versus_mult = rules.weapon_warhead(weapon).map_or(1.0, |warhead| {
        let bits = warhead
            .interaction(target_obj.armor_id())
            .multiplier()
            .bits();
        let mult = f64::from_bits(bits);
        if mult.is_finite() {
            mult.clamp(0.0, 4.0)
        } else {
            1.0
        }
    });
    let effectiveness_pct = (versus_mult * 100.0).round() as i32;
    let per_shot = ((f64::from(base_damage) * versus_mult).round() as i64).max(1);
    let shots = if actor.entity.category().is_aircraft() && actor.object.ammo > 0 {
        let ammo_cur = i64::from(
            actor
                .entity
                .ammo()
                .map_or(actor.object.ammo, |ammo| ammo.current())
                .max(1),
        );
        burst * ammo_cur.min(4)
    } else {
        // Two volleys per engagement window spreads ground fire naturally
        // across squads without under-committing against heavy armor.
        burst * 2
    };
    ((per_shot * shots).max(1), effectiveness_pct)
}

/// Shared visibility, hostility, and legal-target check for any enemy entity
/// inside `radius_cells` of `center`, used by both unit target scans and
/// offensive support superweapon targeting so neither can cheat shroud, fog,
/// cloak, alliances, or passive houses.
pub(super) fn visible_hostile_in_radius<'a>(
    ctx: TargetScanCtx<'a>,
    candidate: &'a GameEntity,
    center: Cell,
    radius_cells: i64,
) -> Option<(&'a ObjectType, Cell)> {
    let Some((_, core)) = ctx.sim.entities().get_with_core(candidate.stable_id()) else {
        return None;
    };
    let status = core.status();
    if !core.is_alive()
        || status.is_dying()
        || status.in_limbo()
        || candidate.passenger_role().is_inside_transport()
        || status.is_warped_out()
    {
        return None;
    }
    if combat_weapon::is_ally_by_object(
        Some(ctx.sim.house_alliances()),
        ctx.sim.interner(),
        ctx.owner,
        candidate.owner(),
    ) {
        return None;
    }
    if ctx
        .sim
        .houses()
        .get(&candidate.owner())
        .is_some_and(|house| house.multiplay_passive())
    {
        return None;
    }
    let cell = (candidate.position.rx(), candidate.position.ry());
    if !within(cell, center, radius_cells) {
        return None;
    }
    let obj = ctx
        .sim
        .interner()
        .object_type(candidate.type_ref(), ctx.rules)?;
    if !obj.legal_target
        || !candidate.module_targetable()
        || (candidate.category().is_structure() && obj.invisible_in_game)
        || (obj.insignificant && !candidate.seldom.mind_control.is_mind_controlled())
    {
        return None;
    }
    if ctx.sim.clicked_cell_is_shrouded(ctx.viewer, cell) == Ok(true)
        || ctx
            .sim
            .fog()
            .is_object_fogged(ctx.viewer, candidate.stable_id())
    {
        return None;
    }
    let fully_cloaked = ctx
        .sim
        .entities()
        .cloak(candidate.stable_id())
        .is_some_and(|cloak| cloak.is_fully_cloaked());
    let sensed = ctx
        .sim
        .houses()
        .index_of(ctx.viewer)
        .and_then(|idx| u8::try_from(idx).ok())
        .is_some_and(|idx| ctx.sim.fog().is_cloaked_by_house(idx, cell.0, cell.1));
    if cloak_rejects_candidate(fully_cloaked, sensed, false) {
        return None;
    }
    Some((obj, cell))
}

/// Check whether `candidate_id` is a live, visible, hostile, undisguised,
/// attackable enemy inside `radius_cells` of `center`.
pub(super) fn enemy_valid_in_radius(
    ctx: TargetScanCtx<'_>,
    actor: ActorRef<'_>,
    candidate_id: u64,
    center: Cell,
    radius_cells: i64,
) -> bool {
    if candidate_id == actor.id {
        return false;
    }
    let Some(candidate) = ctx.sim.entities().get(candidate_id) else {
        return false;
    };
    let actor_ctx = TargetScanCtx {
        owner: actor.entity.owner(),
        ..ctx
    };
    if visible_hostile_in_radius(actor_ctx, candidate, center, radius_cells).is_none() {
        return false;
    }
    if !actor.object.detect_disguise
        && candidate.is_disguised_to(
            actor.entity.owner(),
            Some(ctx.sim.fog()),
            Some(ctx.sim.house_alliances()),
            ctx.sim.interner(),
        )
    {
        return false;
    }
    attack_action_with(
        ctx.sim,
        ctx.control,
        ctx.rules,
        actor.id,
        &TargetKind::Entity(candidate_id),
        false,
        Some(ctx.rules.overlay_registry()),
    ) == AttackAction::Attack
}

/// Whether there is any valid enemy inside `radius_cells` of `center` already
/// within `profile.range_cells` (and outside `min_range_cells`) of `actor`.
pub(super) fn has_any_in_range_enemy(
    ctx: TargetScanCtx<'_>,
    actor: ActorRef<'_>,
    center: Cell,
    radius_cells: i64,
    profile: WeaponProfile,
) -> bool {
    let actor_cell = (actor.entity.position.rx(), actor.entity.position.ry());
    ctx.sim.entities().values().any(|candidate| {
        let cell = (candidate.position.rx(), candidate.position.ry());
        if !within(actor_cell, cell, profile.range_cells) {
            return false;
        }
        if profile.min_range_cells > 0 && within(actor_cell, cell, profile.min_range_cells) {
            return false;
        }
        enemy_valid_in_radius(ctx, actor, candidate.stable_id(), center, radius_cells)
    })
}

/// Compute threat priority tier (lower is higher priority) for `candidate`
/// given whether the guard unit is `Air` or `Ground`.
fn threat_priority_tier(
    guard_kind: GuardKind,
    candidate: &GameEntity,
    candidate_obj: &ObjectType,
    can_hit_air: bool,
    can_hit_ground: bool,
    effectiveness_pct: i32,
) -> (u8, i32) {
    let value_weight = candidate_obj
        .cost
        .max(candidate_obj.threat_posed.saturating_mul(20))
        .max(0);
    match guard_kind {
        GuardKind::Air => {
            if can_hit_air {
                // Tier 0: Anti-air defenses and AA units that can shoot down
                // our aircraft. Prefer high-value AA defenses/vehicles first.
                let sub_tier = if candidate.category().is_structure()
                    || candidate.category().is_unit()
                {
                    0
                } else {
                    1
                };
                (sub_tier, -(value_weight + effectiveness_pct * 4))
            } else if can_hit_ground && effectiveness_pct >= 35 {
                // Tier 2: Armed combat threats (tanks, base defenses, siege)
                // that our aircraft damages effectively.
                (2, -(value_weight + effectiveness_pct * 4))
            } else if candidate_obj.cost >= 500
                || candidate_obj.factory_type().is_some()
                || candidate_obj.construction_yard
                || candidate_obj.harvester
                || can_hit_ground
            {
                // Tier 3: High-value economic/production targets or low-versus
                // armed targets (e.g. infantry vs anti-armor missiles).
                (3, -(value_weight + effectiveness_pct * 2))
            } else {
                // Tier 4: Cheap/low-effectiveness targets.
                (4, -(value_weight + effectiveness_pct))
            }
        }
        GuardKind::Ground => {
            if can_hit_ground {
                // Tier 0: Armed threats capable of hitting ground units (both
                // mobile combatants AND armed base defenses such as Prism
                // Towers, Tesla Coils, Pillboxes, Gattling Cannons).
                let tier = if effectiveness_pct >= 25 { 0 } else { 1 };
                (tier, -(value_weight / 4 + effectiveness_pct * 3))
            } else if can_hit_air {
                (2, -(value_weight / 4 + effectiveness_pct * 2))
            } else if !candidate.category().is_structure() {
                (3, -(value_weight / 4))
            } else {
                (4, -(value_weight / 4))
            }
        }
    }
}

/// Parameters controlling one enemy search for a guard unit.
#[derive(Clone, Copy)]
pub(super) struct EnemySearch {
    pub center: Cell,
    pub radius_cells: i64,
    pub guard_kind: GuardKind,
    pub profile: WeaponProfile,
    pub finite_ammo_air: bool,
}

/// Find the best visible, hostile, attackable enemy within `search.radius_cells`
/// of `search.center`, combining:
/// 1. Overkill prevention (uncovered targets beat saturated ones; extra
///    finite-ammo aircraft skip heavily oversaturated targets).
/// 2. Ranged/siege standoff (for ranged ground units, prefer enemies already
///    inside weapon range over enemies that force diving into defenses).
/// 3. Threat priority & warhead effectiveness (aircraft prioritize AA first;
///    ground units prioritize armed ground threats including defense turrets).
/// 4. Distance & deterministic stable-ID tie-breaking.
pub(super) fn find_guard_enemy(
    ctx: TargetScanCtx<'_>,
    actor: ActorRef<'_>,
    search: EnemySearch,
    assigned_damage: &BTreeMap<u64, i64>,
) -> Option<u64> {
    let actor_cell = (actor.entity.position.rx(), actor.entity.position.ry());
    let ranged_ground =
        search.guard_kind == GuardKind::Ground && search.profile.is_ranged_standoff();
    let mut best: Option<CandidateRank> = None;

    for (candidate_id, candidate, candidate_core) in ctx.sim.entities().iter_with_core() {
        if !enemy_valid_in_radius(ctx, actor, candidate_id, search.center, search.radius_cells) {
            continue;
        }
        let Some(candidate_obj) = ctx
            .sim
            .interner()
            .object_type(candidate.type_ref(), ctx.rules)
        else {
            continue;
        };

        let hp = candidate_core.health().current().max(1);
        let (soft_cap, hard_cap) = overkill_caps(hp, search.finite_ammo_air);
        let already = assigned_damage.get(&candidate_id).copied().unwrap_or(0);

        // Finite-ammo aircraft hold their payload in orbit rather than piling
        // onto a target already heavily oversaturated by allied aircraft.
        if search.finite_ammo_air && already >= hard_cap {
            continue;
        }
        let saturated = already >= soft_cap;
        let saturation_pct = if saturated {
            (already * 100) / i64::from(hp)
        } else {
            0
        };

        let cell = (candidate.position.rx(), candidate.position.ry());
        let dist_actor_sq = cell_dist_sq(actor_cell, cell);
        let dist_center_sq = cell_dist_sq(search.center, cell);

        // Ranged ground units prefer targets already inside their weapon
        // envelope (and outside minimum range) so they hold standoff distance.
        let needs_advance = if ranged_ground {
            !within(actor_cell, cell, search.profile.range_cells)
                || (search.profile.min_range_cells > 0
                    && within(actor_cell, cell, search.profile.min_range_cells))
        } else {
            false
        };

        let (can_hit_air, can_hit_ground) =
            candidate_threat_capabilities(ctx.sim, ctx.rules, candidate, candidate_obj);
        let (_, effectiveness_pct) =
            expected_salvo_and_effectiveness(ctx.sim, ctx.rules, actor, candidate, candidate_obj);
        let (tier, neg_priority_score) = threat_priority_tier(
            search.guard_kind,
            candidate,
            candidate_obj,
            can_hit_air,
            can_hit_ground,
            effectiveness_pct,
        );

        let rank = CandidateRank {
            saturated,
            saturation_pct,
            needs_advance,
            tier,
            neg_priority_score,
            dist_actor_sq,
            dist_center_sq,
            candidate_id,
        };
        if best.is_none_or(|best_rank| rank < best_rank) {
            best = Some(rank);
        }
    }
    best.map(|rank| rank.candidate_id)
}

/// Add `actor`'s expected salvo damage against `target_id` into `assigned_damage`.
pub(super) fn record_assigned_damage(
    sim: &Simulation,
    rules: &RuleSet,
    actor: ActorRef<'_>,
    target_id: u64,
    assigned_damage: &mut BTreeMap<u64, i64>,
) {
    let Some(target_entity) = sim.entities().get(target_id) else {
        return;
    };
    let Some(target_obj) = sim.interner().object_type(target_entity.type_ref(), rules) else {
        return;
    };
    let (salvo, _) = expected_salvo_and_effectiveness(sim, rules, actor, target_entity, target_obj);
    *assigned_damage.entry(target_id).or_insert(0) += salvo;
}

/// Find the nearest friendly `UnitReload` dock building matching the aircraft's
/// `Dock=` list, preferring docks with a free radio slot (or already linked).
pub(super) fn find_friendly_dock(
    sim: &Simulation,
    rules: &RuleSet,
    aircraft: ActorRef<'_>,
) -> Option<u64> {
    if aircraft.object.dock.is_empty() {
        return None;
    }
    let ac_cell = (aircraft.entity.position.rx(), aircraft.entity.position.ry());
    let mut best: Option<((bool, i64, u64), u64)> = None;
    for (_, candidate, core) in sim.entities().iter_with_core() {
        let status = core.status();
        if !candidate.category().is_structure()
            || !core.is_alive()
            || status.is_dying()
            || status.in_limbo()
            || candidate.owner() != aircraft.entity.owner()
        {
            continue;
        }
        let type_name = sim.interner().resolve(candidate.type_ref());
        if !aircraft
            .object
            .dock
            .iter()
            .any(|dock| dock.eq_ignore_ascii_case(type_name))
        {
            continue;
        }
        let Some(building_obj) = sim.interner().object_type(candidate.type_ref(), rules) else {
            continue;
        };
        if !building_obj.unit_reload {
            continue;
        }
        let has_slot = candidate.seldom.radio_contacts.has_free_or(aircraft.id);
        let cell = (candidate.position.rx(), candidate.position.ry());
        let key = (
            !has_slot,
            cell_dist_sq(ac_cell, cell),
            candidate.stable_id(),
        );
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, candidate.stable_id()));
        }
    }
    best.map(|(_, id)| id)
}
