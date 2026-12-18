//! Visible threat geometry for expensive front-line decisions. Mind control
//! is not ordinary damage: a captured tank joins the enemy and starts shooting
//! us. Only current sight and live rule-defined warheads enter this analysis.

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::{EnemyEntity, Engage, Observation};
use crate::sim::control::engagement::{DirectShot, Assessment, assess, losing_direct_trade};

use super::threats::distance;

/// The longest weapon range which may mind-control its victim, in cells.
/// `None` means the type has no such weapon, not that it is safe to shoot.
/// Non-DPS urgency of a **visible** threat. Suicide explosions, C4, mind
/// control and high-altitude bombers can destroy an economy before their
/// ordinary per-shot score becomes large. Read behaviors from actual rules;
/// do not special-case retail names. Time-limited invulnerability is an
/// instance state and is evaluated separately through Observation.
pub(super) fn emergency_threat_score(rules: &RuleSet, ty: &ObjectType) -> i32 {
    let suicide_weapon = (0..ty.weapon_record_count()).any(|slot| {
        ty.weapon_at(slot).and_then(|name| rules.weapon(name))
            .is_some_and(|weapon| weapon.suicide)
    });
    let bomb = suicide_weapon || (ty.explodes && ty.death_weapon.is_some());
    let air = ty.category == ObjectCategory::Aircraft || ty.balloon_hover || ty.jumpjet;
    let mind = mind_control_reach(rules, ty).is_some();
    if bomb { 1_200 }
    else if ty.c4 { 1_100 }
    else if mind { 1_050 }
    else if air && ty.strength >= 500 { 1_000 }
    else if anti_infantry_standoff(rules,ty) { 900 }
    else if air { 550 }
    else if ty.strength >= 700 { 330 }
    else { 0 }
}

/// Long-range personnel-killers (Sniper/Virus and rule-equivalent mods).
/// Classify the actual weapon by its range and interaction, not its name.
pub(super) fn anti_infantry_standoff(rules:&RuleSet,ty:&ObjectType)->bool {
    if ty.category!=ObjectCategory::Infantry {return false;}
    (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .any(|w|!w.never_use && w.damage>=35
            && super::siege_counter::max_range_cells(w)>=8
            && rules.weapon_projectile(w).is_some_and(|p|p.ag)
            && w.warhead.as_deref().and_then(|name|rules.warhead(name)).is_some_and(|head|{
                let soft=["none","flak","plate"].into_iter().map(|armor|
                    f64::from_bits(head.interaction(crate::rules::armor::armor_index(armor)).multiplier().bits()))
                    .fold(0.0f64,f64::max);
                let steel=f64::from_bits(head.interaction(crate::rules::armor::armor_index("heavy")).multiplier().bits());
                soft*f64::from(w.damage)>=50.0 && steel<=soft*0.25
            }))
}

/// A candidate can close on a personnel specialist when its actual armour
/// makes even the enemy's best ordinary volley a small fraction of its HP.
pub(super) fn personnel_resistant(rules:&RuleSet,enemy:&ObjectType,ours:&ObjectType)->bool {
    use crate::rules::combat_capability::{UnitProfile, WeaponMatch, weapon_match};
    if !matches!(ours.category,ObjectCategory::Vehicle|ObjectCategory::Aircraft)
        || ours.strength<=0 || ours.speed<=0 {return false;}
    let air=UnitProfile::of(ours).airborne_type;
    // A fresh Gunner has only slot 0. An unresolved special/indirect
    // mechanism must not be used as evidence of armor resistance.
    if enemy.gunner || enemy.open_topped || enemy.spawns.is_some() {return false;}
    let mut worst=0u64;
    for weapon in (0..enemy.weapon_record_count()).filter_map(|slot|rules.weapon(enemy.weapon_at(slot)?)) {
        match weapon_match(rules,weapon,ours,air) {
            WeaponMatch::Direct(fire) => worst=worst.max(fire.volley_milli),
            WeaponMatch::Incompatible => {}
            WeaponMatch::Unmodeled(_) => return false,
        }
    }
    worst<=ours.strength as u64*100
}

pub(super) fn psychic_immune(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->bool {
    obs.own_control_immune(rules,actor)
}

pub(super) fn actor_control_reach(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->Option<i32> {
    if !obs.owns_object(actor)&&!obs.visible_enemy_contains(actor){return None;}
    if obs.entity_type(rules,actor).is_some_and(|ty|
        ty.category==crate::rules::object_type::ObjectCategory::Building)
        &&!obs.owns_object(actor)&&!obs.visible_enemy_building_operational(rules,actor){
        return None;
    }
    obs.observed_weapon_ranges(rules,actor).1
}

pub(super) fn actor_reach(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->i32 {
    let live=obs.observed_weapon_ranges(rules,actor).0;
    // Retain the deployed type's pre-existing range policy as an additional
    // conservative bound, without bypassing the visible weapon projection.
    if obs.is_deployed(actor) && (obs.owns_object(actor)||obs.visible_enemy_contains(actor)) {
        return obs.entity_type(rules,actor).map_or(live,|ty|
            live.max(super::advance::weapon_range_cells(rules,ty,true)));
    }
    live
}

pub(super) fn mind_control_reach(rules: &RuleSet, ty: &ObjectType) -> Option<i32> {
    (0..ty.weapon_record_count()).filter_map(|slot| {
        let weapon = rules.weapon(ty.weapon_at(slot)?)?;
        let head = rules.warhead(weapon.warhead.as_deref()?)?;
        if !head.mind_control || weapon.never_use {
            return None;
        }
        let per_cell = crate::util::lepton::LEPTONS_PER_CELL_I32;
        Some((weapon.range_leptons.max(0) + per_cell - 1) / per_cell)
    }).max()
}

/// A *currently visible* mind-controller whose reach covers a proposed cell.
/// If two cover it, the closer one takes priority; ID is the tie breaker.
pub(super) fn controller_covering(
    rules: &RuleSet, obs: &Observation<'_>, cell: (u16,u16),
) -> Option<(u64, (u16,u16), i32)> {
    obs.visible_enemy_entities().filter_map(|enemy| {
        let reach = actor_control_reach(rules,obs,enemy.entity_id)?;
        // One cell of grace for moving targets and turning the turret.
        (distance(cell, enemy.cell) <= reach + 1)
            .then_some((enemy.entity_id, enemy.cell, reach))
    }).min_by_key(|(id, origin, _)| (distance(*origin, cell), *id))
}

/// Whether a straight proposed march enters a Chebyshev weapon box.
/// Checking only its endpoint missed the common case of an army marching
/// *through* a Yuri's control radius to reach the next base. Clip the line
/// segment to the actual square instead of sampling a handful of tiles.
pub(super) fn path_enters_control_box(
    from: (u16, u16), to: (u16, u16), at: (u16, u16), radius: i32,
) -> bool {
    let mut first = 0.0_f64;
    let mut last = 1.0_f64;
    for (a, b, center) in [
        (from.0, to.0, at.0),
        (from.1, to.1, at.1),
    ] {
        let start = f64::from(a);
        let change = f64::from(b) - start;
        let low = f64::from(center) - f64::from(radius);
        let high = f64::from(center) + f64::from(radius);
        if change == 0.0 {
            if start < low || start > high { return false; }
        } else {
            let near = ((low - start) / change).min((high - start) / change);
            let far = ((low - start) / change).max((high - start) / change);
            first = first.max(near);
            last = last.min(far);
            if first > last { return false; }
        }
    }
    first <= last
}

/// A controller currently visible to this house which would control the
/// proposed route, even if neither end of the march is in its radius.
/// Never peek at controllers inside fog or at future world state.
pub(super) fn controller_covering_path(
    rules: &RuleSet, obs: &Observation<'_>,
    from: (u16, u16), to: (u16, u16),
) -> Option<(u64, (u16, u16), i32)> {
    obs.visible_enemy_entities().filter_map(|enemy| {
        let reach = actor_control_reach(rules,obs,enemy.entity_id)?;
        path_enters_control_box(from, to, enemy.cell, reach + 2)
            .then_some((enemy.entity_id, enemy.cell, reach))
    }).min_by_key(|(id, cell, _)| (distance(from, *cell), *id))
}

/// A ready gun outside the controller's observed reach may fire from its
/// present cell, even in the extra one-cell planning buffer. Native range,
/// current sight and a modeled direct weapon are mandatory; no immunity
/// or permission to advance into actual control range is inferred.
fn standoff_distance(at:(u16,u16),target:(u16,u16),reach:i32)->bool {
    reach>0 && distance(at,target)>reach
}

pub(super) fn ready_control_standoff(rules:&RuleSet,obs:&Observation<'_>,
    actor:u64,target:u64,at:(u16,u16))->bool {
    use crate::sim::control::observation::Engage;
    let Some(target_at)=obs.observed_object_cell(target) else{return false;};
    let Some(reach)=actor_control_reach(rules,obs,target) else{return false;};
    if !standoff_distance(at,target_at,reach)
        || !obs.visible_enemy_contains(target) || obs.visible_enemy_invulnerable(target)
        || obs.visible_liberation_target(target).is_some()
        || !obs.entity_type(rules,target).is_some_and(|ty|
            ty.category!=crate::rules::object_type::ObjectCategory::Building)
        || obs.out_of_ammo(actor) || obs.engage(rules,actor,target)!=Engage::Ready
        || !obs.can_contribute_attack(rules,actor,target) {return false;}
    let fire=obs.known_direct_counter_fire(rules,actor,target);
    !fire.uncertain && fire.output90_milli>0
        && fire.direct_reach_cells>reach
}

/// Walk a short distance away from the controller instead of charging into
/// the same fire again. All candidates use native movement-zone connectivity.
pub(super) fn evade_controller(
    brain:&super::AssistBrain,rules: &RuleSet, obs: &Observation<'_>, actor: u64,
    at: (u16,u16), threat: (u16,u16),
) -> Option<(u16,u16)> {
    let zone = obs.entity_type(rules, actor)?.movement_zone;
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut guns=super::safety::envelopes(rules,obs,actor,&visible,true);
    guns.extend(brain.safety.control_envelopes());
    let dx = (i32::from(at.0) - i32::from(threat.0)).signum();
    let dy = (i32::from(at.1) - i32::from(threat.1)).signum();
    // The nearest wall may block the direct escape. Try all eight directions
    // at increasing standoff distances; prefer paths moving *away* from the
    // controller over sideways retreats, and reject every destination still
    // covered by any currently visible controller.
    let mut candidates = Vec::new();
    for step in [6, 8, 10, 12, 14] {
        for (sx, sy) in [(-1,-1), (-1,0), (-1,1), (0,-1),
                         (0,1), (1,-1), (1,0), (1,1)] {
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(at.0) + sx * step),
                u16::try_from(i32::from(at.1) + sy * step),
            ) else { continue; };
            let cell = (x, y);
            if distance(cell, threat) <= distance(at, threat)
                || !obs.is_cell_in_playfield(x,y)
                || !obs.is_ground_walkable(x, y)
                || !obs.can_reach(zone, at, cell)
                || controller_covering(rules, obs, cell).is_some()
                || !super::safety::safe_leg(&guns,at,cell,true)
            { continue; }
            let alignment = (sx - dx).abs() + (sy - dy).abs();
            candidates.push((alignment, step, cell));
        }
    }
    candidates.sort_unstable_by_key(|(alignment, step, cell)| (*alignment, *step, *cell));
    candidates.first().map(|(_, _, cell)| *cell)
}

/// A visible battery actually meeting the current front. Owning or being
/// able to buy a longer-range weapon is not proof that its fire is effective.
pub(super) fn siege_barrier(
    rules: &RuleSet, obs: &Observation<'_>,
    target: (u16,u16), fighters: &[&super::census::Unit],
) -> Option<(crate::sim::control::observation::EnemyEntity,i32)> {
    obs.visible_enemy_entities().filter_map(|enemy| {
        let ty = obs.entity_type(rules,enemy.entity_id)?;
        if !super::siege_counter::dangerous_battery(rules,ty)
            || !obs.visible_enemy_building_operational(rules, enemy.entity_id)
            || distance(enemy.cell,target) > 14
            || !fighters.iter().any(|unit| distance(unit.cell,enemy.cell) <= 18
                && (obs.can_hurt(rules,enemy.entity_id,unit.entity_id)
                    || mind_control_reach(rules,ty).is_some())
                && (distance(unit.cell,enemy.cell)<=actual_threat_reach(
                    rules,obs,enemy.entity_id,unit.entity_id).max(mind_control_reach(rules,ty).unwrap_or(0))+1
                    || obs.object_type(rules,unit.type_id).is_some_and(|kind|
                        super::orders::building_approachable(obs,kind.movement_zone,unit.cell,enemy.cell))))
        { return None; }
        let reach = super::siege_counter::battery_reach(rules,ty);
        // Light defenses are handled by normal local superiority and
        // fragility checks; heavy / control guns get a dedicated operation.
        (reach >= 7 || mind_control_reach(rules,ty).is_some())
            .then_some((enemy,reach,ty.strength))
    }).max_by_key(|(enemy,reach,hp)| (*reach,*hp,enemy.entity_id))
        .map(|(enemy,reach,_)| (enemy,reach))
}


/// A valuable, already damaged fighter can be one volley from disappearing
/// before the ordinary 30% health retreat triggers. Keep the retreat *owner*
/// in `orders::managed`: this only answers whether the danger is imminent.
/// Both the attacker and its weapon must be currently visible and rule-legal.
fn early_extraction(health_permille: u16, tier: usize, single_volley_lethal: bool) -> bool {
    let caution_line = if tier >= 2 { 600 } else { 450 };
    health_permille <= caution_line && (single_volley_lethal || health_permille <= 400)
}

pub(super) fn exposed_casualty(
    rules: &RuleSet, obs: &Observation<'_>, unit: &super::census::Unit,
) -> bool {
    use super::census::Slot;
    if !unit.traits.combat || !unit.controllable() || unit.in_service()
        || !matches!(unit.slot, Slot::Vehicle | Slot::Infantry)
        || obs.is_deployed(unit.entity_id) || unit.health_permille > 600
    { return false; }
    let Some(victim) = obs.entity_type(rules, unit.entity_id) else { return false; };
    let health = obs.health(unit.entity_id).unwrap_or(0);
    if health <= 0 { return false; }
    obs.visible_enemy_entities().any(|enemy| {
        if !obs.can_hurt(rules, enemy.entity_id, unit.entity_id) { return false; }
        let Some(attacker) = obs.entity_type(rules, enemy.entity_id) else { return false; };
        let reach=danger_reach_against(rules,obs,enemy.entity_id,unit.entity_id);
        if reach<=0 || distance(enemy.cell,unit.cell)>reach+1 {return false;}
        let fire=obs.fire_estimate(rules,enemy.entity_id,unit.entity_id);
        let lethal=fire.volley_milli>=health as u64*1000
            || (fire.uncertain && super::avoidance::kills_outright(rules,attacker,victim,health));
        // A gun that is firing at somebody else should not empty our entire
        // front just because it happens to cover the area. A lethal volley is
        // the exception: when it changes target there will be no second turn.
        let targeting = obs.attack_target(enemy.entity_id) == Some(unit.entity_id);
        (targeting || lethal) && early_extraction(unit.health_permille, unit.tier, lethal)
    })
}

/// Effective range for the weapons that can *actually* engage this target.
/// Checking just a unit's primary weapon loses its secondary AA missile,
/// which is exactly what makes anti-air look harmless to rocket soldiers.
pub(super) fn effective_reach_against(
    rules: &RuleSet, obs: &Observation<'_>, attacker: u64, victim: u64,
) -> i32 {
    use crate::rules::object_type::ObjectCategory;
    if !(obs.owns_object(attacker)||obs.visible_enemy_contains(attacker))
        || !(obs.owns_object(victim)||obs.visible_enemy_contains(victim)) {return 0;}
    let Some(gun) = obs.entity_type(rules, attacker) else { return 0; };
    // An unpowered defense does not have a real weapon envelope; continue
    // treating its *building* as a hostile strategic target, not live fire.
    if gun.category==ObjectCategory::Building && obs.is_hostile(attacker)
        && !obs.visible_enemy_building_operational(rules,attacker)
    { return 0; }
    let estimate=obs.fire_estimate(rules,attacker,victim);
    let Some(target) = obs.entity_type(rules, victim) else { return 0; };
    // The launcher is not an ordinary direct gun. Use the selected native
    // maritime payload even when the generic fire estimate saw its dummy head.
    if gun.naval&&!target.underwater&&!super::siege_counter::combat_air_actor(rules,obs,victim) {
        let fire=super::naval::live_fire(rules,obs,attacker,target);
        if fire.indirect&&fire.output90_milli>0{return fire.reach_cells;}
    }
    if !estimate.uncertain {return estimate.direct_reach_cells;}
    let air = target.category == ObjectCategory::Aircraft || target.balloon_hover
        || (target.jumpjet && !obs.is_deployed(victim));
    if gun.gunner {
        let Some(weapon) = obs.active_gunner_weapon(rules, attacker) else { return 0; };
        if weapon.never_use { return 0; }
        let projectile_ok = rules.weapon_projectile(weapon).is_some_and(|p|
            if air { p.aa } else { p.ag });
        let verses_ok = super::siege_counter::effective_ground_warhead(
            rules,gun,weapon,target);
        return estimate.direct_reach_cells.max(if projectile_ok && verses_ok {
            super::siege_counter::max_range_cells(weapon)
        } else { 0 });
    }
    (0..gun.weapon_record_count()).filter_map(|slot| {
        let weapon = obs.observed_actor_weapon(rules,attacker,slot)?;
        if weapon.never_use { return None; }
        let viable = rules.weapon_projectile(weapon).is_some_and(|projectile|
            if air { projectile.aa } else { projectile.ag })
            && super::siege_counter::effective_ground_warhead(
                rules,gun,weapon,target);
        viable.then_some(super::siege_counter::max_range_cells(weapon))
    }).max().unwrap_or(0).max(estimate.direct_reach_cells)
}

/// Incoming danger is intentionally not the same as ordinary attack range.
/// A compatible controller, parasite, temporal or indirect weapon cannot be
/// declared harmless just because it has no ordinary direct-fire DPS.
pub(super) fn danger_reach_against(rules:&RuleSet,obs:&Observation<'_>,attacker:u64,victim:u64)->i32 {
    if !obs.visible_enemy_contains(attacker) || !obs.owns_object(victim) {return 0;}
    let estimate=obs.fire_estimate(rules,attacker,victim);
    effective_reach_against(rules,obs,attacker,victim).max(estimate.special_reach_cells)
}

/// A ranking estimate, not a damage receiver or a guaranteed kill. It
/// only compares visible targets for ordinary positive-damage fire.
pub(super) fn shots_to_finish(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64)->u32 {
    let Some(hp)=obs.health(target) else { return u32::MAX; };
    obs.fire_estimate(rules,actor,target).shots_to_finish(hp)
}

/// Explicit rollback for the AP015 local changes, fixed for the process.
/// The legacy score and ordinary owner remain intact when disabled.
pub(super) fn uca_enabled() -> bool {
    super::uca_enabled()
}

/// Called for already screened local candidates. Preserve the original
/// shots-to-finish ordering except for a known, very slow direct attack.
/// The penalty does not turn unknown/special effects into a weak attack.
pub(super) fn local_fire_rank(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64)->(u8,u32) {
    let Some(hp)=obs.health(target) else{return (0,u32::MAX);};
    let fire=obs.fire_estimate(rules,actor,target);
    let slow=uca_enabled() && assess(true,fire,hp)==Assessment::Slow;
    (u8::from(slow),fire.shots_to_finish(hp))
}

/// Only an ordinary, native-ready, genuinely slow shot may be reconsidered.
/// The caller already owns the actor; specialized batteries, liberation,
/// current hostile attacks on our objects and other task gates stay protected.
pub(super) fn weak_native_shot(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64)->Option<DirectShot> {
    if !uca_enabled() || !obs.forces_enabled() || !obs.owns_object(actor)
        || obs.owned_by_hand(actor) || obs.attack_target(actor)!=Some(target)
        || !obs.visible_enemy_contains(target) {return None;}
    let fire=DirectShot::from_estimate(obs.fire_estimate(rules,actor,target),obs.health(target)?)?;
    if !fire.slow() || !obs.intelligence_contact(rules,target)
        || obs.visible_enemy_invulnerable(target) || obs.out_of_ammo(actor)
        || obs.visible_liberation_target(target).is_some()
        || obs.own_destination_object(actor).is_some_and(|id|id!=target)
        || obs.engage(rules,actor,target)!=Engage::Ready
        || !unambiguous_live_weapon(rules,obs,actor)
        || obs.attack_target(target).is_some_and(|id|obs.owns_object(id))
        || actor_control_reach(rules,obs,target).is_some()
        || obs.entity_type(rules,target).is_some_and(|ty|
            ty.category==ObjectCategory::Building
                && super::siege_counter::dangerous_battery(rules,ty)
                && obs.visible_enemy_building_operational(rules,target))
    {return None;}
    Some(fire)
}

/// Voluntary replacement needs stronger evidence than ordinary ranking.
/// Do not treat a hypothetical second slot's higher output as proof of what
/// the actor will actually fire. A Gunner uses the one current native slot.
fn unambiguous_live_weapon(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->bool {
    let Some(ty)=obs.entity_type(rules,actor) else{return false;};
    if ty.gunner {return obs.active_gunner_weapon(rules,actor).is_some_and(|w|!w.never_use);}
    let count=ty.weapon_record_count();
    if count==0 || count>8 {return false;}
    let mut first:Option<&str>=None;
    for slot in 0..count {
        let Some(w)=obs.observed_actor_weapon(rules,actor,slot).filter(|w|!w.never_use) else{continue;};
        if first.is_some_and(|id|id!=w.id.as_str()){return false;}
        first=Some(w.id.as_str());
    }
    first.is_some()
}

/// New voluntary retargets never authorize a chase or interrupt a special
/// service contract. Actual route, task, controlled-friend and admission
/// checks are still the responsibility of the existing caller and final gate.
pub(super) fn better_ready_contact(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64,old:DirectShot)->bool {
    obs.attack_target(actor)!=Some(target) && obs.intelligence_contact(rules,target)
        && !obs.visible_enemy_invulnerable(target)
        && obs.visible_liberation_target(target).is_none()
        && obs.entity_type(rules,target).is_some_and(|ty|ty.category!=ObjectCategory::Building)
        && obs.engage(rules,actor,target)==Engage::Ready
        && obs.can_contribute_attack(rules,actor,target)
        && obs.health(target).and_then(|hp|
            DirectShot::from_estimate(obs.fire_estimate(rules,actor,target),hp))
            .is_some_and(|new|new.decisively_improves(old))
}

/// A verified native-ready shot deserves continuity across independent
/// ordinary target selectors. It is not a timed lock: invalid targets,
/// unsafe trades, emergencies and a proven AP015 upgrade remain interruptible.
pub(super) fn keep_ready_contact(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    candidate:u64,emergency:bool)->bool {
    use crate::sim::control::observation::Engage;
    if emergency{return false;}
    let Some(old)=obs.attack_target(actor).filter(|old|*old!=candidate)else{return false;};
    if !obs.owns_object(actor)||obs.owned_by_hand(actor)||!obs.forces_enabled()
        ||!obs.intelligence_contact(rules,old)||!obs.is_hostile(old)
        ||obs.visible_enemy_invulnerable(old)||obs.out_of_ammo(actor)
        ||obs.visible_liberation_target(old).is_some()
        ||obs.own_destination_object(actor).is_some_and(|id|id!=old)
        ||obs.engage(rules,actor,old)!=Engage::Ready
        ||!obs.can_contribute_attack(rules,actor,old)
        ||unfavourable_direct_trade(rules,obs,actor,old)
        ||(!psychic_immune(rules,obs,actor)&&obs.observed_object_cell(actor)
            .is_some_and(|at|controller_covering(rules,obs,at).is_some()))
    {return false;}
    !weak_native_shot(rules,obs,actor,old)
        .is_some_and(|shot|better_ready_contact(rules,obs,actor,candidate,shot))
}

/// A conservative opportunity to complete one already reachable exchange,
/// not permission to charge an enemy or to ignore a controller. Engage::Ready
/// means range, so explicitly check the own reload clock as well.
pub(super) fn finish_window(rules:&RuleSet,obs:&Observation<'_>,
    actor:u64,target:u64,cell:(u16,u16),visible:&[crate::sim::control::observation::EnemyEntity])->bool {
    use crate::sim::control::observation::Engage;
    if !obs.is_hostile(target) || obs.visible_enemy_invulnerable(target)
        || obs.visible_liberation_target(target).is_some()
        || !obs.weapon_ready(actor) || obs.out_of_ammo(actor)
        || obs.engage(rules,actor,target)!=Engage::Ready
        || !obs.can_hurt(rules,actor,target) || shots_to_finish(rules,obs,actor,target)!=1
        || !obs.entity_type(rules,target).is_some_and(|ty|
            ty.category!=ObjectCategory::Building)
        || (!psychic_immune(rules,obs,actor) && controller_covering(rules,obs,cell).is_some())
    {return false;}
    // No other live nearby attacker is allowed to turn this estimate into
    // a license to stand in concentrated fire. Use actual weapon ranges.
    if visible.iter().any(|e|e.entity_id!=target
        && distance(e.cell,cell)<=24
        && obs.can_hurt(rules,e.entity_id,actor)
        && {let reach=danger_reach_against(rules,obs,e.entity_id,actor);
            reach>0 && distance(e.cell,cell)<=reach+1})
    {return false;}
    // A loaded lethal opposing volley is not a reliable finish.
    let retaliates=shots_to_finish(rules,obs,target,actor);
    !obs.can_hurt(rules,target,actor) || !obs.weapon_ready(target)
        || obs.engage(rules,target,actor)!=Engage::Ready
        || (retaliates>1 && retaliates!=u32::MAX)
}

pub(super) fn actual_threat_reach(
    rules: &RuleSet, obs: &Observation<'_>, attacker: u64, victim: u64,
) -> i32 {
    effective_reach_against(rules, obs, attacker, victim)
}

/// The old name was vehicle-only. All ordinary direct-fire matchups now
/// share the same trade estimate (including infantry and defenses).
pub(super) fn unfavourable_direct_trade(
    rules: &RuleSet, obs: &Observation<'_>, actor: u64, enemy: u64,
) -> bool {
    let (Some(own_hp), Some(enemy_hp)) = (obs.health(actor), obs.health(enemy))
    else { return false; };
    if !obs.can_hurt(rules,enemy,actor) { return false; }
    let ours = obs.fire_estimate(rules,actor,enemy);
    let theirs = obs.fire_estimate(rules,enemy,actor);
    // A special effect, deployment or unknown capability is neither a losing
    // nor winning DPS proof. Existing controller/parasite/dodge paths own it.
    if ours.uncertain || theirs.uncertain { return false; }
    if ours.finish_ticks(enemy_hp).is_some_and(|ticks|
        ticks.saturating_add(30)<obs.own_invulnerability_left(actor))
    {return false;}
    losing_direct_trade(
        ours.output90_milli.min(i64::MAX as u64) as i64,
        theirs.output90_milli.min(i64::MAX as u64) as i64,
        own_hp, enemy_hp, ours.range_cells, theirs.range_cells,
    )
}

/// An advantage is only a reason not to interrupt an already legal attack.
/// It never authorizes entry into a controller, an unsafe path or lethal blast.
/// The sum of all nearby compatible ordinary guns matters, not just the
/// selected target. Unknown mechanisms deliberately fail closed here.
pub(super) fn favourable_ready_trade(
    rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64,
    at:(u16,u16),allies:impl Iterator<Item=u64>,
)->bool {
    use crate::sim::control::observation::Engage;
    if !obs.visible_enemy_contains(target)
        || obs.engage(rules,actor,target)!=Engage::Ready || !obs.can_hurt(rules,actor,target)
        || obs.out_of_ammo(actor)
        || (!psychic_immune(rules,obs,actor)&&controller_covering(rules,obs,at).is_some())
    {return false;}
    let (Some(own_hp),Some(enemy_hp))=(obs.health(actor),obs.health(target))
    else{return false;};
    use crate::sim::control::knowledge_query::{Coverage, Query, QueryBudget};
    // The caller already supplies its local eligible roster. Do not invent
    // a strategic cohort; independently bound and deduplicate its gun probes.
    let answer = Query::new(obs, rules, QueryBudget::new(1024))
        .regional_fire(actor, target, at, u16::MAX, allies);
    if answer.coverage == Coverage::BudgetExhausted { return false; }
    let Some(support) = answer.value.filter(|quote| quote.lead_ready) else { return false; };
    let output = support.output90_milli;
    // Count only actual committed, in-range friendly guns, discounted for
    // movement, imperfect simultaneous fire and target selection.
    let effective=output.saturating_mul(65)/100;
    if effective==0 || enemy_hp<=0 {return false;}
    let ticks=(enemy_hp as u64*90_000).div_ceil(effective).saturating_add(20);
    let mut volley=0u64;
    let mut rate=0u64;
    // No fixed 24-cell truncation here. The broad live weapon reach rejects
    // distant contacts before the pair calculation. Include special carriers
    // near the fight even if their chassis has no direct weapon record.
    for e in obs.visible_threat_candidates(rules,at) {
        let Some(ty)=obs.object_type(rules,e.type_id) else{return false;};
        let gap=distance(e.cell,at);
        let broad=obs.observed_weapon_ranges(rules,e.entity_id).0;
        let complex=ty.open_topped || ty.bunker || ty.can_occupy_fire || ty.c4
            || ty.spawns.is_some() || ty.naval || ty.explodes;
        if gap>broad.saturating_add(2).max(if complex{24}else{0})
            && obs.attack_target(e.entity_id)!=Some(actor) {continue;}
        if ty.category==ObjectCategory::Building
            && !obs.visible_enemy_building_operational(rules,e.entity_id) {continue;}
        let reply=obs.fire_estimate(rules,e.entity_id,actor);
        if reply.uncertain && (complex || gap<=broad.saturating_add(2)
            || obs.attack_target(e.entity_id)==Some(actor)) {return false;}
        if gap>reply.direct_reach_cells.saturating_add(1) {continue;}
        volley=volley.saturating_add(reply.volley_milli);
        rate=rate.saturating_add(reply.output90_milli);
    }
    // Native protection only discounts the known direct damage window.
    // Keep the earlier uncertain/special-effect rejection and reserve a
    // margin for the first volley after expiration.
    let shield=obs.own_invulnerability_left(actor);
    if shield>ticks.saturating_add(30){return true;}
    favourable_exchange(own_hp,ticks.saturating_sub(shield.saturating_sub(30)),volley,rate)
}

fn favourable_exchange(own_hp:i32,ticks:u64,volley:u64,rate:u64)->bool {
    if own_hp<=0 {return false;}
    // Include one full opposing volley plus sustained damage while we finish.
    // This is deliberately conservative: no hit/armor/shield prediction can
    // be an invulnerability grant. Preserve half of current HP as margin.
    let incoming=volley.saturating_add(rate.saturating_mul(ticks).div_ceil(90));
    incoming <= own_hp as u64 * 500
}

/// Actual friendly guns already attacking the same target can change a
/// losing solo trade into a viable exchange. Count useful output, not hulls.
pub(super) fn supported_direct_trade(
    census: &super::census::Census, rules: &RuleSet,
    obs: &Observation<'_>, actor: u64, enemy: u64, at: (u16, u16),
) -> bool {
    use crate::sim::control::observation::Engage;
    let (Some(own_hp),Some(enemy_hp))=(obs.health(actor),obs.health(enemy))
    else {return false;};
    let own=obs.fire_estimate(rules,actor,enemy);
    let reply=obs.fire_estimate(rules,enemy,actor);
    if own.uncertain || reply.uncertain {return false;}
    let mut output=own.output90_milli;
    let mut support=0u64;
    for unit in census.units.iter().filter(|unit|
        unit.entity_id!=actor && unit.controllable() && unit.traits.combat
        && !unit.in_service() && distance(unit.cell,at)<=9
        && obs.attack_target(unit.entity_id)==Some(enemy)
        && !obs.out_of_ammo(unit.entity_id)
        && obs.engage(rules,unit.entity_id,enemy)==Engage::Ready)
    {
        let fire=obs.fire_estimate(rules,unit.entity_id,enemy);
        if !fire.uncertain {
            support=support.saturating_add(fire.output90_milli);
        }
    }
    output=output.saturating_add(support);
    support>0 && !losing_direct_trade(
        output.min(i64::MAX as u64) as i64,
        reply.output90_milli.min(i64::MAX as u64) as i64,
        own_hp,enemy_hp,own.range_cells,reply.range_cells)
}

/// A short-ranged unit must not march through a visible weapon envelope
/// that it cannot answer. This includes AA against jumpjet infantry, snipers
/// against infantry and fixed artillery against short-range tanks. A whole
/// army may have adequate points while one such unit has no useful trade.
/// Combat strength is a group property, not a reason to kite every healthy
/// armored unit from a single weak pillbox. Never apply this to fragile air or
/// infantry, and never override the psychic controller emergency.
pub(super) fn overwhelming_armor_commit(
    armored: bool, health_permille: u16, ours: i32, theirs: i32,
) -> bool {
    armored && health_permille >= 650 && theirs > 0
        && ours >= theirs.saturating_mul(3)
}

/// Heavy fixed artillery can destroy a column before its first shot. Its
/// range mismatch is not repaired by the 3:1 HP exception used for bunkers.
/// No type name: mods with another long-range cannon receive the same safety.
pub(super) fn extreme_battery_mismatch(own_reach: i32, hostile_reach: i32) -> bool {
    hostile_reach >= 11 && own_reach.saturating_add(3) < hostile_reach
}

fn loses_range_trade(own_reach: i32, hostile_reach: i32, can_answer: bool) -> bool {
    hostile_reach > 0 && (!can_answer || own_reach <= hostile_reach + 1)
}

pub(super) fn lethal_approach(
    rules: &RuleSet, obs: &Observation<'_>, actor: u64,
    from: (u16, u16), destination: (u16, u16),
) -> Option<((u16,u16), i32)> {
    use crate::rules::object_type::ObjectCategory;
    let actor_ty = obs.entity_type(rules, actor)?;
    let fragile = matches!(actor_ty.category,
        ObjectCategory::Infantry | ObjectCategory::Aircraft) || actor_ty.jumpjet;

    obs.visible_enemy_entities().filter_map(|enemy| {
        let hostile = obs.entity_type(rules, enemy.entity_id)?;
        // A tank vs tank exchange is decided by micro, not by the siege gate.
        // Only fixed guns, or a long-ranged anti-personnel / anti-air weapon,
        // should stop a normal marching soldier before reaching the line.
        if !hostile.is_base_defense && !fragile { return None; }
        let reach = effective_reach_against(rules, obs, enemy.entity_id, actor);
        if reach <= 0 { return None; }
        if reach < 4 || (!hostile.is_base_defense && reach < 6) { return None; }
        let own_reach = effective_reach_against(rules, obs, actor, enemy.entity_id);
        if !loses_range_trade(own_reach, reach,
            obs.can_hurt(rules, actor, enemy.entity_id)) { return None; }
        let in_lane = distance(enemy.cell, destination) <= reach + 1
            || distance(enemy.cell, from) <= reach + 1
            || super::orders::path_crosses(&[enemy.cell], from, destination, reach);
        in_lane.then_some((enemy.cell, reach))
    }).max_by_key(|(cell, reach)| (*reach, std::cmp::Reverse(distance(from,*cell))))
}

/// A rally post is usable only outside all visible fixed guns and psychic
/// coverage. The decision is shared by artillery staging and reinforcement
/// assembly, so neither can send its men to the danger the other avoids.
pub(super) fn unsafe_post(
    rules: &RuleSet, obs: &Observation<'_>, actor: u64, post: (u16,u16),
) -> bool {
    (!psychic_immune(rules,obs,actor) && controller_covering(rules,obs,post).is_some())
        || obs.visible_enemy_entities().any(|enemy| {
        let Some(ty) = obs.entity_type(rules, enemy.entity_id) else { return false; };
        effective_reach_against(rules, obs, enemy.entity_id, actor) > 0
            && (ty.is_base_defense
                || obs.entity_type(rules, actor).is_some_and(|ours| {
                    ours.jumpjet || matches!(ours.category,
                        crate::rules::object_type::ObjectCategory::Infantry
                        | crate::rules::object_type::ObjectCategory::Aircraft)
                }))
            && distance(enemy.cell,post) <= effective_reach_against(
                rules,obs,enemy.entity_id,actor) + 1
    })
}

/// Find a legal standoff cell on the *friendly* side of a visible gun. This
/// does not choose an attack target: the target/mission belongs to `advance`.
/// Every candidate is checked against all currently visible defensive guns,
/// not just the first one, so a second pillbox cannot make the staging post
/// more dangerous than the road we are leaving.
fn standoff_lane(
    from: (u16,u16), gun: (u16,u16), radius: i32, shift: i32,
) -> Option<(u16,u16)> {
    let mut dx = (i32::from(from.0) - i32::from(gun.0)).signum();
    let dy = (i32::from(from.1) - i32::from(gun.1)).signum();
    if dx == 0 && dy == 0 { dx = 1; }
    let lateral = (-dy,dx);
    let (Ok(x),Ok(y)) = (
        u16::try_from(i32::from(gun.0) + dx * radius + lateral.0 * shift),
        u16::try_from(i32::from(gun.1) + dy * radius + lateral.1 * shift),
    ) else { return None; };
    Some((x,y))
}

pub(super) fn siege_post(
    rules: &RuleSet, obs: &Observation<'_>, actor: u64,
    from: (u16,u16), gun: (u16,u16), reach: i32,
) -> Option<(u16,u16)> {
    siege_post_impl(rules,obs,actor,from,from,gun,reach,&[],&[],0,None)
}

/// Main-fist staging uses a common approach direction. If that direction
/// is unsafe or unreachable, the actor can still use its own safe side.
pub(super) fn siege_post_on_lane(
    rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    from:(u16,u16),approach_from:(u16,u16),gun:(u16,u16),reach:i32,
    visible:&[EnemyEntity], reserved:&[(u64,(u16,u16))], gap:i32,
)->Option<(u16,u16)> {
    let guns=super::safety::envelopes(rules,obs,actor,visible,false);
    let zone=obs.entity_type(rules,actor)?.movement_zone;
    let existing=obs.destination(actor).filter(|post|
        obs.attack_target(actor).is_none()
        && distance(*post,gun)>=reach+2 && distance(*post,gun)<=reach+8
        && standoff_lane(approach_from,gun,reach+2,0)
            .is_some_and(|centre|distance(centre,*post)<=8)
        && obs.is_ground_walkable(post.0,post.1)
        && obs.can_reach(zone,from,*post)
        && super::safety::safe_leg(&guns,from,*post,true)
        && !unsafe_post(rules,obs,actor,*post));
    if gap==0 && existing.is_some() {return existing;}
    // Prefer retaining the current legal position to shuffling at a safe
    // post. A lower-ID reservation wins a conflict, so two neighbours do
    // not continually trade destinations. Candidate scoring still avoids
    // all neighbours, not only the higher-priority ones.
    let stable=existing.or_else(|| (gap>0 && distance(from,gun)>=reach+2
        && distance(from,gun)<=reach+8 && !unsafe_post(rules,obs,actor,from)
        && super::safety::safe_leg(&guns,from,from,false)).then_some(from));
    if stable.is_some_and(|cell| crowding(actor,cell,reserved,gap,true)==0) {return stable;}
    siege_post_impl(rules,obs,actor,from,approach_from,gun,reach,&guns,reserved,gap,stable)
        .or_else(|| {
            (approach_from!=from).then(||
                siege_post_impl(rules,obs,actor,from,from,gun,reach,&guns,reserved,gap,stable)).flatten()
        })
}

fn crowding(actor:u64,cell:(u16,u16),reserved:&[(u64,(u16,u16))],gap:i32,priority_only:bool)->i32 {
    reserved.iter().filter(|(id,_)| *id!=actor && (!priority_only || *id<actor))
        .map(|(_,other)|(gap-distance(cell,*other)).max(0)).sum()
}

/// Whole-cell blast radius from the real weapon, not a named unit. A cap
/// avoids turning large modded blast radii into map-wide dispersal orders.
pub(super) fn battery_spacing(rules:&RuleSet,ty:&crate::rules::object_type::ObjectType)->i32 {
    (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .filter(|w|w.damage>0 && !w.never_use && rules.weapon_projectile(w).is_some_and(|p|p.ag))
        .filter_map(|w|rules.warhead(w.warhead.as_deref()?))
        .map(|head|head.cell_spread_f64.floor() as i32)
        .max().filter(|&r|r>0).map_or(0,|r|r.saturating_add(1).clamp(2,4))
}

fn siege_post_impl(
    rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    from:(u16,u16),approach_from:(u16,u16),gun:(u16,u16),reach:i32,
    guns:&[super::safety::Envelope], reserved:&[(u64,(u16,u16))],gap:i32,
    stable:Option<(u16,u16)>,
)->Option<(u16,u16)> {
    let zone = obs.entity_type(rules, actor)?.movement_zone;
    // Give adjacent units distinct lanes; one shared post would turn the
    // staging line into a traffic jam. Actor IDs break ties deterministically.
    let lane = (actor % 5) as i32 - 2;
    // The first safe annulus is Reach+2; Range is an OUTER radius and a
    // Prism Tank (Range=10) can fire on a prism tower (Range=8) here.
    // Starting at +3 made an otherwise winning gun park out of range.
    let mut best=stable.map(|cell|(crowding(actor,cell,reserved,gap,false),cell));
    let shifts=[lane*2,0,-lane*2,-4,4,-6,6];
    for radius in [reach + 2, reach + 3, reach + 5, reach + 7] {
        for &shift in &shifts[..if gap>0 {shifts.len()} else {3}] {
            let Some((x,y)) = standoff_lane(approach_from,gun,radius,shift) else { continue; };
            let post = (x,y);
            let penalty=crowding(actor,post,reserved,gap,false);
            if best.is_some_and(|(old,_)|penalty>=old) {continue;}
            if !obs.is_ground_walkable(x,y) || !obs.can_reach(zone,from,post) {
                continue;
            }
            if super::safety::safe_leg(guns,from,post,true)
                && !unsafe_post(rules,obs,actor,post) {
                if penalty==0 {return Some(post);}
                best=Some((penalty,post));
            }
        }
    }
    best.map(|(_,cell)|cell)
}

/// The army has enough strength in total, but not at the point of contact.
/// This is a case for one *bounded* reinforcement wave, not a reason to raise
/// the all-map attack threshold (which would hold victories at the home base).
fn support_gap(front: i32, rear: i32, enemy: i32, front_count: usize, rear_count: usize) -> bool {
    enemy > 0 && front_count >= 2 && rear_count >= 3
        && front.saturating_mul(1_000) < enemy.saturating_mul(1_200)
        && front.saturating_add(rear).saturating_mul(1_000)
            >= enemy.saturating_mul(1_250)
}

/// How much armed enemy strength is *presently visible* at the front. Historic
/// sightings guide scouting, but they must not create fictitious gun pressure.
fn visible_front_points(
    rules: &RuleSet, obs: &Observation<'_>, at: (u16,u16),
) -> i32 {
    obs.visible_enemy_entities()
        .filter(|enemy| distance(enemy.cell,at) <= 18)
        .filter_map(|enemy| {
            let ty = obs.entity_type(rules,enemy.entity_id)?;
            if ty.is_base_defense
                && !obs.visible_enemy_building_operational(rules, enemy.entity_id)
            { return None; }
            let health = obs.health(enemy.entity_id)?.max(0);
            let fraction = i64::from(health).saturating_mul(1_000)
                / i64::from(ty.strength.max(1));
            let fraction = u16::try_from(fraction.clamp(0,1_000)).unwrap_or(0);
            Some(super::census::fight_points(ty,fraction))
        })
        .fold(0i32, |total, points| total.saturating_add(points))
}

pub(super) fn waiting_for_support(
    rules: &RuleSet, obs: &Observation<'_>, target: (u16,u16),
    fighters: &[&super::census::Unit],
) -> bool {
    let enemy = visible_front_points(rules,obs,target);
    let mut front = 0i32;
    let mut rear = 0i32;
    let mut front_count = 0usize;
    let mut rear_count = 0usize;
    for fighter in fighters {
        if distance(fighter.cell,target) <= 18 {
            front = front.saturating_add(fighter.points);
            front_count += 1;
        } else {
            rear = rear.saturating_add(fighter.points);
            rear_count += 1;
        }
    }
    support_gap(front,rear,enemy,front_count,rear_count)
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn a_light_vehicle_does_not_trade_its_life_for_heavy_armor() {
        assert!(losing_direct_trade(12, 50, 200, 400, 5, 5));
        assert!(!losing_direct_trade(100, 100, 400, 200, 5, 5));
        assert!(!losing_direct_trade(12, 50, 200, 400, 12, 5));
    }

    #[test]
    fn a_weaponless_vehicle_must_not_challenge_an_armed_tank() {
        assert!(losing_direct_trade(0, 60, 250, 300, 5, 5));
        assert!(!losing_direct_trade(0, 0, 250, 300, 5, 5));
    }

    #[test]
    fn damaged_elites_leave_before_an_imminent_second_volley() {
        assert!(early_extraction(550,2,true));
        assert!(!early_extraction(700,2,true));
        assert!(!early_extraction(550,0,true));
        assert!(early_extraction(390,0,false));
    }

    #[test]
    fn spread_reservations_do_not_count_self_or_force_low_id_to_yield() {
        let posts=[(1,(20,20)),(2,(21,20)),(3,(30,30))];
        assert_eq!(crowding(1,(20,20),&posts,3,true),0);
        assert_eq!(crowding(2,(21,20),&posts,3,true),2);
        assert_eq!(crowding(2,(24,20),&posts,3,false),0);
        assert_eq!(crowding(2,(21,20),&posts,0,false),0);
    }

    #[test]
    fn staging_lanes_spread_tanks_and_keep_edge_cells_valid() {
        let leading = standoff_lane((20,40),(40,40),9,0);
        let adjacent = standoff_lane((20,40),(40,40),9,3);
        assert_eq!(leading,Some((31,40)));
        assert_eq!(adjacent,Some((31,37)));
        assert_eq!(standoff_lane((0,0),(1,0),8,0),None);
    }

    #[test]
    fn reinforcement_gate_requires_an_actual_winnable_wave() {
        assert!(support_gap(200,900,700,2,6));
        assert!(!support_gap(200,900,0,2,6));
        assert!(!support_gap(200,200,700,2,6));
        assert!(!support_gap(900,300,700,5,3));
        assert!(!support_gap(200,900,700,2,1));
    }

    #[test]
    fn retail_psychic_units_are_rule_identified() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        // Modded rules can carry the same trait under another object name.
        if let Some(yuri) = rules.object("YURI") {
            assert!(mind_control_reach(&rules, yuri).is_some());
        }
        if let Some(grizzly) = rules.object("MTNK") {
            assert!(mind_control_reach(&rules, grizzly).is_none());
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v14_counter_tests {
    use super::*;

    #[test]
    fn a_short_range_soldier_cannot_trade_into_a_long_range_gun() {
        assert!(loses_range_trade(5, 12, true));
        assert!(loses_range_trade(12, 5, false));
        assert!(!loses_range_trade(12, 5, true));
        assert!(!loses_range_trade(0, 0, false));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v18_commit_tests {
    use super::*;

    #[test]
    fn only_healthy_overwhelming_armor_may_ignore_a_minor_pillbox() {
        assert!(overwhelming_armor_commit(true, 900, 900, 300));
        assert!(!overwhelming_armor_commit(false, 900, 900, 300));
        assert!(!overwhelming_armor_commit(true, 500, 900, 300));
        assert!(!overwhelming_armor_commit(true, 900, 899, 300));
        assert!(!overwhelming_armor_commit(true, 900, 900, 0));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v26_long_range_battery_tests {
    use super::*;

    #[test]
    fn extreme_batteries_never_use_the_minor_bunker_overrun_exception() {
        assert!(extreme_battery_mismatch(5, 15));
        assert!(extreme_battery_mismatch(7, 12));
        assert!(!extreme_battery_mismatch(9, 11));
        assert!(!extreme_battery_mismatch(5, 7),
            "normal pillboxes still admit the old healthy-armor overrun");
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v23_mind_control_route_tests {
    use super::path_enters_control_box;

    #[test]
    fn march_crosses_controller_even_when_both_endpoints_are_safe() {
        assert!(path_enters_control_box((2, 10), (40, 10), (22, 13), 4));
        assert!(!path_enters_control_box((2, 10), (40, 10), (22, 18), 4));
    }

    #[test]
    fn zero_length_and_diagonal_routes_handle_square_boundaries() {
        assert!(path_enters_control_box((14, 14), (14, 14), (16, 16), 2));
        assert!(!path_enters_control_box((14, 14), (14, 14), (17, 17), 2));
        assert!(path_enters_control_box((0, 0), (20, 20), (12, 12), 1));
        assert!(!path_enters_control_box((0, 0), (20, 20), (12, 18), 1));
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod u7_trade_tests {
    use super::*;
    #[test]
    fn advantage_accounts_for_the_whole_incoming_volley() {
        assert!(favourable_exchange(400,90,50_000,60_000));
        assert!(!favourable_exchange(400,90,150_000,100_000));
        assert!(!favourable_exchange(0,90,0,0));
    }
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap020_field_controller_standoff_and_tower_escape_are_distinct() {
    assert!(!standoff_distance((20,20),(25,20),5));
    assert!(standoff_distance((19,20),(25,20),5));
    assert!(!standoff_distance((19,20),(25,20),0));
    let guns=[super::safety::Envelope{at:(25,20),reach:7},
        super::safety::Envelope{at:(10,20),reach:4}];
    // Both moves increase distance to the controller, but only one avoids
    // the independent tower. No ordinary DPS forecast waives that gate.
    assert!(!super::safety::safe_leg(&guns,(19,20),(10,20),true));
    assert!(super::safety::safe_leg(&guns,(19,20),(13,10),true));
}
