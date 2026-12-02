//! Which enemy the push goes at.
//!
//! [`super::advance`] answers "does the army go" — the gate, the commit window,
//! the rest. This module answers the other question, "at what", and only that:
//! read the census, keep the structures, put the economy first, decide whether
//! this is a clean-up job, and pick the nearest target anybody can walk to.
//!
//! It was 136 lines of the middle of `advance`, between the gate and the
//! per-unit orders, so neither the gate nor the orders could be read without
//! reading it. The seam is the same one [`super::super::split-orders`] drew:
//! infrastructure versus decision. Here it is house versus world — the gate
//! looks inward at what the house has, this looks outward at what the enemy
//! has, and the two met in one function body.
//!
//! The geometry that choice is made of came with it: the reach test, the
//! structure that blocks a walk, the neutral door, the defence that covers a
//! candidate, and the ordered pick among the candidates anybody can reach.
//! They were the tail of `advance` rather than a second module, which made
//! the file read as gate, orders, geometry, tests — three subjects in the
//! order they were written rather than the order they matter in. They answer
//! one question between them, so they live where the question is asked.

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::{EnemyEntity, Observation};
use crate::sim::intern::InternedId;

use super::super::census::{Census, Unit};
use super::super::tracked::Tracker;
use super::cell_distance;
use super::{MOP_UP_OBJECTS, push_stalled, searching_cell};

/// The target one push goes at, and what the census looked like when it was
/// chosen.
pub(super) struct Chosen {
    /// The target object, or `0` when the target is a cell the army walks to
    /// because nothing hostile is known. `super::advance` reads the `0` as
    /// "searching" and orders an `AttackMove` to the ground instead of an
    /// `Attack` on an object.
    pub(super) entity_id: u64,
    pub(super) cell: (u16, u16),
    /// The reachable target before the blockers on the way to it were weighed.
    /// `super::advance` keeps it as the push's target for its own bookkeeping:
    /// the blocker is what the army shoots first, not where it is going.
    pub(super) nearest: (u64, (u16, u16)),
    /// Whether the target list was extended with enemy units, because the field
    /// is no longer a base. A clean-up army is allowed to lose to a garrison it
    /// cannot out-shoot, so `super::advance` reads this before it weighs a fight.
    pub(super) mopping_up: bool,
    pub(super) local_contact: bool,
}

/// What the push should aim at, or why it aims at nothing.
pub(super) enum Answer {
    Chosen(Chosen),
    /// Nothing hostile is known and the nearest unseen ground is off the map.
    NowhereToLook,
    /// Something was chosen and then found unreachable from anywhere.
    NoTarget,
}

/// Pick the push's target.
///
/// `progress` is the `(tick, structures standing)` pair the stall check keeps;
/// it is handed back updated, because it is a house-level memory and not the
/// world's to hold. `fighters` is the fist: it decides whether a candidate is
/// walkable to, not whether it is worth walking to.
pub(super) fn choose(
    census: &Census,
    tracked: &Tracker,
    tick: u64,
    mut progress: (u64, usize),
    anchor: (u16, u16),
    fighters: &[&Unit],
    rules: &RuleSet,
    obs: &Observation<'_>,
) -> (Answer, (u64, usize)) {
    choose_focused(census, tracked, tick, progress, anchor, fighters,
        rules, obs, None, None, None)
}

/// In multi-house games, concentrate on a single opponent's known buildings,
/// clearing reachable shallower territory before a deeper one. Defence of our own nearby
/// refineries still takes precedence; the grouping uses *visible* ownership,
/// never an omniscient scan of the enemy's starting positions.
pub(super) fn choose_focused(
    census: &Census,
    tracked: &Tracker,
    tick: u64,
    mut progress: (u64, usize),
    anchor: (u16, u16),
    fighters: &[&Unit],
    rules: &RuleSet,
    obs: &Observation<'_>,
    preferred: Option<InternedId>,
    remembered_search: Option<(u16,u16)>,
    deferred: Option<(u64,(u16,u16))>,
) -> (Answer, (u64, usize)) {
    choose_committed(census,tracked,tick,progress,anchor,fighters,rules,obs,
        preferred,remembered_search,deferred,None,None)
}

pub(super) fn choose_committed(
    census:&Census,tracked:&Tracker,tick:u64,mut progress:(u64,usize),
    anchor:(u16,u16),fighters:&[&Unit],rules:&RuleSet,obs:&Observation<'_>,
    preferred:Option<InternedId>,remembered_search:Option<(u16,u16)>,
    deferred:Option<(u64,(u16,u16))>,committed:Option<u64>,
    joint_prize:Option<u64>,
)->(Answer,(u64,usize)) {
    // Clear urgent local contact before selecting strategic buildings.
    // The resource chain is a priority both to protect and to pressure.
    //
    // A building an engineer or a spy is already walking into is left out: it
    // is being taken whole, and shooting it destroys the prize the walk was
    // paid for. Capturing outranks destroying wherever both are possible, so
    // the fist goes for something else while the walk is under way.
    // V36: The census can retain a **historic** enemy sighting for a while.
    // Historic coordinates are search evidence, not authority to target an
    // entity that is no longer in vision. Target selection must contain only
    // the currently seen enemy ids. Recon supplies a coordinate-only search
    // route when the live target list is empty.
    // Air units or detached units on another island must not lend their
    // reachability to the main ground column.
    let land:Vec<_>=fighters.iter().copied().filter(|u|
        ground_fighter(u,rules,obs)).collect();
    let connected:Vec<_>=land.iter().copied().filter(|u|
        super::super::orders::reachable(rules,obs,u.entity_id,anchor)).collect();
    let fighters=if !connected.is_empty() {connected.as_slice()}
        else if !land.is_empty() {land.as_slice()} else {fighters};
    let visible_ids: BTreeSet<u64> = obs.visible_enemy_entities()
        .map(|enemy| enemy.entity_id).collect();
    let structures: Vec<(&ObjectType, EnemyEntity)> = census
        .enemies
        .iter()
        .filter(|enemy| visible_ids.contains(&enemy.entity_id))
        .filter_map(|enemy| {
            obs.object_type(rules, enemy.type_id)
                .filter(|ty| ty.category == ObjectCategory::Building)
                .map(|ty| (ty, *enemy))
        })
        // Do not shell a recapturable derrick/hospital while a valid
        // engineer is approaching. Without this, one tank destroyed the
        // very asset that the capture planner was trying to win back.
        .filter(|(_, enemy)|joint_prize!=Some(enemy.entity_id)
            &&!super::super::orders::reclamation_reserved(
                rules, obs, census, tracked, *enemy))
        .filter(|(_, enemy)| {
            !tracked.claimed_by_other(
                tick,
                crate::sim::strategy::assist::tracked::TrackedKind::Capture,
                enemy.entity_id,
                0,
            )
        })
        .collect();
    // A refinery is an attractive target, but not from the far side of the
    // map while a forward enemy outpost is within firing distance. Keep every
    // structure eligible and give income infrastructure a *local* discount
    // in the reachable selection below instead of globally deleting every
    // nearby construction yard, barracks and defensive position.
    let mut targets: Vec<EnemyEntity> =
        structures.iter().map(|(_, enemy)| *enemy).collect();
    // Clean-up targets whatever is left. A house down to a handful of objects
    // is not a base: the army that only ever aims at structures stands in
    // front of the last two units until the match times out — measured, a
    // timeout at 36000 with two enemies alive. Outside local contact,
    // a normal push still aims at strategic buildings.
    // A long spell without a structure falling widens target selection to
    // enemy field units. It does not establish a favourable battle: the
    // committed force must still pass the attack and support checks.
    let standing = structures.len();
    if progress.1 == usize::MAX {
        progress = (tick, standing);
    }
    if standing < progress.1 {
        progress = (tick, standing);
    }
    let stalled = push_stalled(progress, tick, standing);
    // Local mobile threats must not be rewritten into a tower on their way
    // to the miner. Leave the tactical range/force/safety gates intact.
    let mut contact: Vec<_> = census.enemies.iter().filter(|e|
        visible_ids.contains(&e.entity_id) && !obs.visible_enemy_invulnerable(e.entity_id)
            && super::super::convergence::mobile_threat(rules,obs,e))
        .filter_map(|e| {
            if committed.is_some()&&!fighters.iter().any(|u|cell_distance(u.cell,e.cell)<=16) {
                return None;
            }
            let original=super::super::convergence::local_rank(census,anchor,e);
            let mut local=fighters.iter().filter(|u|cell_distance(u.cell,e.cell)<=12
                && u.controllable() && !u.in_service() && u.health_permille>=550
                && unit_target_reachable(e,u,rules,obs));
            let first=local.next();
            let second=local.next();
            let supported=first.zip(second).map(|(a,b)|{
                let d=cell_distance(a.cell,e.cell).min(cell_distance(b.cell,e.cell));
                (true,d,e.entity_id)
            });
            original.or(supported).map(|rank|(rank,*e))
        }).collect();
    contact.sort_by_key(|(rank,_)| *rank);
    if let Some((_,enemy)) = contact.into_iter().take(REACHABLE_CANDIDATES)
        .find(|(_,e)| target_reachable(e,fighters,rules,obs)) {
        return (Answer::Chosen(Chosen {entity_id:enemy.entity_id,cell:enemy.cell,
            nearest:(enemy.entity_id,enemy.cell),mopping_up:false,local_contact:true}),progress);
    }
    // Keep genuine cleanup/search behaviour when the visible structures
    // are gone or only a handful of known objects remain. A stall alone
    // must not turn a defended base into a cleanup target.
    let mopping_up = census.enemies.len() <= MOP_UP_OBJECTS;
    // A stall broadens the candidate list, but is not evidence that the
    // enemy is weak enough to bypass force and formation checks.
    if structures.is_empty() || mopping_up || stalled {
        targets.extend(
            census
                .enemies
                .iter()
                .filter(|enemy| visible_ids.contains(&enemy.entity_id))
                .filter(|enemy| obs.object_type(rules,enemy.type_id).is_some_and(|ty|
                    ty.category != ObjectCategory::Building))
                .copied(),
        );
    }
    if targets.is_empty() {
        // Nothing hostile is known: the army goes to look instead of
        // standing. That is what a player does after the ground in front of
        // them is clear, and what "everyone waits until the next target
        // appears" is missing. The cell is the nearest ground nobody has
        // seen yet, so the march is also the scouting pass.
        // V36: a building sighted earlier is a more informative *search*
        // destination than an arbitrary fog corner. Never click its old id:
        // it may have been demolished or captured out of vision. Scout intel
        // only supplies a coordinate for native AttackMove, and a reachable
        // alternative takes priority over a stale site across a cliff.
        let site = remembered_search.filter(|cell| fighters.iter().any(|unit|
            super::super::orders::reachable(rules,obs,unit.entity_id,*cell)));
        let Some(cell) = site.or_else(|| searching_cell(obs,anchor,fighters,rules)) else {
            return (Answer::NowhereToLook, progress);
        };
        targets.push(EnemyEntity {
            entity_id: 0,
            type_id: crate::sim::intern::InternedId::from_index(0),
            cell,
        });
    }

    // One target for the whole army, not the nearest for each unit: units
    // pointed at their own nearest structure arrive one at a time and are
    // killed one at a time. A fist is what takes a base.
    //
    // The target is re-read every frame, and that is deliberate: committing
    // the fist to one structure for a term was measured on the pinned 1v1 and
    // turned its win into a timeout — a structure the army cannot reach held
    // it for the whole term while the nearest one moved with the army.
    // Keep a stable territorial reference as the fist walks. Its
    // moving centre alone must not turn a deeper structure into the
    // next objective while a reachable shallower base is still standing.
    // Field operations/cleanup keep the original local ordering.
    let territory=if !mopping_up && !structures.is_empty() && !census.yard_cells.is_empty() {
        census.base_cell
    }else{None};
    let alternative = if deferred.is_some() {
        let alternatives: Vec<_> = targets.iter().copied().filter(|e|
            super::super::convergence::outside_deferred(e,deferred)).collect();
        reachable_target(&alternatives,anchor,fighters,rules,obs,territory)
    } else { None };
    let rotated = alternative.is_some();
    let Some(nearest) = alternative.or_else(|| reachable_target(&targets, anchor, fighters, rules, obs,territory))
        .or_else(|| {
            let mobile:Vec<_>=census.enemies.iter().copied().filter(|e|
                visible_ids.contains(&e.entity_id) && obs.object_type(rules,e.type_id)
                    .is_some_and(|ty|ty.category!=ObjectCategory::Building)).collect();
            reachable_target(&mobile,anchor,fighters,rules,obs,None)
        }) else {
        // Visible enemies on another island are not a reason to ignore
        // unexplored reachable ground on this one.
        let cell=remembered_search.filter(|cell|fighters.iter().any(|u|
            super::super::orders::reachable(rules,obs,u.entity_id,*cell)))
            .or_else(||searching_cell(obs,anchor,fighters,rules));
        return (cell.map_or(Answer::NoTarget,|cell|Answer::Chosen(Chosen{
            entity_id:0,cell,nearest:(0,cell),mopping_up:false,local_contact:false})),progress);
    };
    // A hostile forward base within reach of our ore chain is a defence
    // problem *now*, even if the army's first member stands nearer the
    // opponent's main yard. A nearby refinery/armed factory threatening our
    // miners outranks a distant base. Use only currently visible positions,
    // and only targets our fighters can actually reach.
    let local_raider = structures.iter()
        .filter(|(_,enemy)| !rotated || super::super::convergence::outside_deferred(enemy,deferred))
        .filter(|(ty, enemy)| {
            obs.is_cell_visible(enemy.cell.0, enemy.cell.1)
                && (ty.resource_destination || ty.weapons_factory
                    || ty.is_base_defense || ty.build_const_eligible())
        })
        .filter_map(|(_, enemy)| {
            let distance = census.refinery_cells.iter().map(|cell|
                    cell_distance(*cell, enemy.cell))
                .chain(census.units.iter().filter(|unit| unit.traits.harvester)
                    .map(|unit| cell_distance(unit.cell, enemy.cell)))
                .min()?;
            (distance <= 22 && target_reachable(enemy,fighters,rules,obs))
                .then_some((distance, *enemy))
        })
        .min_by_key(|(distance, enemy)| (*distance,
            cell_distance(anchor, enemy.cell), enemy.entity_id))
        .map(|(_, enemy)| enemy);
    // In any operating base, secure mining/production districts
    // before walking to a deeper objective. The main army's moving
    // centroid alone must not make an un-cleared side base irrelevant.
    // No map names, hidden waypoints, or permanent target lock.
    let perimeter = if !mopping_up {
        structures.iter()
            .filter(|(_,e)|!rotated || super::super::convergence::outside_deferred(e,deferred))
            .filter(|(_,e)|!obs.visible_enemy_invulnerable(e.entity_id))
            .filter_map(|(ty,e)| {
                let d=census.yard_cells.iter().chain(census.refinery_cells.iter())
                    .map(|at|cell_distance(*at,e.cell))
                    .chain(census.base_cell.into_iter().map(|at|cell_distance(at,e.cell)))
                    .min()?;
                let battery=super::super::siege_counter::dangerous_battery(rules,ty)
                    && super::super::siege_counter::battery_reach(rules,ty)>0;
                let strategic=ty.resource_destination || ty.factory_type().is_some()
                    || ty.build_const_eligible() || ty.power>0;
                let rank=perimeter_rank(d,battery,strategic)?;
                target_reachable(e,fighters,rules,obs)
                    .then_some((rank,cell_distance(anchor,e.cell),e.entity_id,*e))
            }).min_by_key(|(rank,d,id,_)|(*rank,*d,*id)).map(|(_,_,_,e)|e)
    } else {None};
    let focused = if local_raider.is_none() && !mopping_up && !rotated {
        let home = census.base_cell.unwrap_or(anchor);
        let mut owners: BTreeMap<InternedId, i32> = BTreeMap::new();
        for (_, enemy) in &structures {
            if let Some(owner) = obs.visible_enemy_house(enemy.entity_id) {
                owners.entry(owner)
                    .and_modify(|distance| *distance = (*distance).min(cell_distance(home, enemy.cell)))
                    .or_insert_with(|| cell_distance(home, enemy.cell));
            }
        }
        if owners.len() > 1 {
            let focus = preferred.filter(|id| owners.contains_key(id)).or_else(|| {
                owners.iter().min_by_key(|(owner, distance)| (**distance, **owner))
                    .map(|(owner, _)| *owner)
            });
            focus.and_then(|house| {
                let group: Vec<_> = targets.iter().copied()
                    .filter(|enemy| obs.visible_enemy_house(enemy.entity_id) == Some(house))
                    .collect();
                reachable_target(&group, anchor, fighters, rules, obs,territory)
            })
        } else { None }
    } else { None };
    let prize_cover=if !mopping_up {
        let mut prizes:Vec<_>=obs.capturable_buildings(rules).filter(|e|
            obs.is_cell_visible(e.cell.0,e.cell.1)
                && cell_distance(anchor,e.cell)<=30
                && !obs.visible_enemy_invulnerable(e.entity_id)
                && obs.object_type(rules,e.type_id).is_some_and(|ty|
                    super::super::orders::strategic_public_asset(ty)
                    || ty.build_const_eligible() || ty.factory_type().is_some()
                    || rules.build_tech_types.iter().any(|id|*id==ty.id))).collect();
        prizes.sort_by_key(|e|(cell_distance(anchor,e.cell),e.entity_id));
        prizes.truncate(12);
        structures.iter().filter(|(_,e)|!rotated
            || super::super::convergence::outside_deferred(e,deferred))
            .filter_map(|(ty,e)|{
                let reach=super::super::siege_counter::battery_reach(rules,ty);
                if reach<=0 || !super::super::siege_counter::dangerous_battery(rules,ty)
                    || !obs.visible_enemy_building_operational(rules,e.entity_id)
                    || obs.visible_enemy_invulnerable(e.entity_id)
                    || cell_distance(anchor,e.cell)>30
                    || territory.is_some_and(|home|
                        cell_distance(home,e.cell)>cell_distance(home,nearest.cell)+8)
                {return None;}
                let d=prizes.iter().filter(|p|p.entity_id!=e.entity_id
                    && cell_distance(p.cell,e.cell)<=reach+4)
                    .map(|p|cell_distance(anchor,p.cell)).min()?;
                target_reachable(e,fighters,rules,obs)
                    .then_some((d,cell_distance(anchor,e.cell),e.entity_id,*e))
            }).min_by_key(|(d,l,id,_)|(*d,*l,*id)).map(|(_,_,_,e)|e)
    }else{None};
    // Keep a real reachable regional objective while its operation makes
    // progress. A front-review deferral always wins over this preference.
    let established=committed.and_then(|id|targets.iter().copied().find(|e|
        e.entity_id==id&&!obs.visible_enemy_invulnerable(id)
        &&super::super::convergence::outside_deferred(e,deferred)
        &&target_reachable(e,fighters,rules,obs)));
    let nearest=established.or(local_raider).or(perimeter).or(prize_cover).or(focused).unwrap_or(nearest);
    // The enemy's defenses before its economy while they cover the target: a
    // tesla coil or a pillbox in range of the structure the fist walks at is
    // what kills the fist before it fires a shot, and a spy's blackout only
    // buys the army the window in which those guns are dark. `Primary=` is the
    // rules' own answer to "does this structure shoot", so a mod's defense is
    // covered without a name list here.
    // A structure standing on the way is the first thing to shoot: a wall and a
    // building are the same answer to a walk — closed ground — and an army that
    // stops at one and does nothing never arrives. Clearing the way costs one
    // target and unblocks the whole fist; the target behind it is what the army
    // comes back for.
    // A visible enemy nuclear/weather/psychic strike plot is not an ordinary
    // dispensable structure: if it is on this *same* assault lane, disable the
    // future superweapon before picking yet another nearby refinery. Do not
    // redirect the fist across the map: that would regress the proven v10
    // reachable/nearest target behaviour.
    // A visible power-dependent tower that has gone off-line is not the
    // objective to demolish first: doing so *reduces the enemy power drain*
    // and can bring the rest of its defenses back online. When its actual
    // owner and one of that owner's power producers are both in sight, attack
    // the reachable generator instead. A spy blackout or low-power condition
    // is an observation of this specific tower, never a read of hidden enemy
    // economy. Restrict this to the *same* nearby assault lane.
    let dark_tower = structures.iter()
        .filter(|(_,enemy)| !rotated || super::super::convergence::outside_deferred(enemy,deferred))
        .filter(|(ty, enemy)| {
        powered_defense_dark(ty, obs.visible_enemy_building_operational(rules, enemy.entity_id))
            && obs.is_cell_visible(enemy.cell.0, enemy.cell.1)
            && cell_distance(enemy.cell, nearest.cell) <= 12
    }).min_by_key(|(_, enemy)| (cell_distance(anchor, enemy.cell), enemy.entity_id));
    let power_pressure = dark_tower.and_then(|(_, tower)| {
        let owner = obs.visible_enemy_house(tower.entity_id)?;
        structures.iter().filter(|(ty, power)| {
            ty.power > 0
                && obs.visible_enemy_house(power.entity_id) == Some(owner)
                && cell_distance(power.cell, tower.cell) <= 28
                && cell_distance(power.cell, anchor) <= 36
                && territory.is_none_or(|home|
                    cell_distance(home,power.cell)<=cell_distance(home,nearest.cell)+12)
                && target_reachable(power,fighters,rules,obs)
        }).min_by_key(|(ty, power)| {
            (power_target_rank(cell_distance(anchor, power.cell), ty.power),
                power.entity_id)
        }).map(|(_, power)| *power)
    });
    let campaign_target = power_pressure.unwrap_or_else(|| structures.iter()
        .filter(|(_,enemy)| !rotated || super::super::convergence::outside_deferred(enemy,deferred))
        .filter(|(ty, enemy)| super::super::build::grants_a_strike(rules, ty)
            && obs.is_cell_visible(enemy.cell.0, enemy.cell.1)
            && strike_on_approach(anchor, nearest.cell, enemy.cell)
            && target_reachable(enemy,fighters,rules,obs))
        .min_by_key(|(_, enemy)| (cell_distance(enemy.cell, anchor), enemy.entity_id))
        .map_or(nearest, |(_, enemy)| *enemy));
    let blockage = blocking_structure(&structures, anchor, campaign_target)
        .filter(|blocker|target_reachable(blocker,fighters,rules,obs)).filter(|blocker| {
        // A disabled defensive tower is not a reason to cancel a power-plant
        // raid. Its now-silent cell can be skirted; an operational gun or a
        // solid wall along the route is still handled by normal cover rules.
        power_pressure.is_none() || !structures.iter().any(|(ty, enemy)| {
            enemy.entity_id == blocker.entity_id
                && powered_defense_dark(ty,
                    obs.visible_enemy_building_operational(rules, enemy.entity_id))
        })
    });
    let target = match blockage {
        Some(blocker) => covering_defense(&structures, blocker, rules, obs)
            .filter(|e|target_reachable(e,fighters,rules,obs)).unwrap_or(blocker),
        None => covering_defense(&structures, campaign_target, rules, obs)
            .filter(|e|target_reachable(e,fighters,rules,obs)).unwrap_or(campaign_target),
    };
    // A neutral building is nobody's, so it is in no census and no target list;
    // it is still closed ground the fist walks into and stops at. Sampling the
    // line for one turns "the whole army is jammed at a civilian block" into a
    // demolition order.
    let (entity_id, cell) = neutral_blocker(census, obs, rules, anchor, target.cell)
        .filter(|(id,cell)|obs.object_cell_and_type(*id).is_some_and(|(_,type_id)|
            target_reachable(&EnemyEntity{entity_id:*id,type_id,cell:*cell},fighters,rules,obs)))
        .unwrap_or((target.entity_id, target.cell));
    (
        Answer::Chosen(Chosen {
            entity_id,
            cell,
            nearest: (nearest.entity_id, nearest.cell),
            mopping_up,
            local_contact:false,
        }),
        progress,
    )
}
/// Clear guns threatening the operation's next construction/mining area,
/// then other nearby production. A distant battery is not by itself a
/// reason to divert across the map. Existing deferred-target rotation
/// remains authoritative when a lane proves unworkable.
fn perimeter_rank(distance:i32,battery:bool,strategic:bool)->Option<(u8,i32)> {
    if battery && distance<=36 {Some((0,distance))}
    else if strategic && distance<=28 {Some((1,distance))}
    else {None}
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v83_campaign_perimeter_has_a_bounded_priority() {
    assert!(perimeter_rank(24,true,false)<perimeter_rank(8,false,true));
    assert_eq!(perimeter_rank(37,true,true),None);
    assert_eq!(perimeter_rank(8,false,false),None);
}

/// In native power assessment only `Powered=yes` with positive power drain
/// loses its operation when power goes short. A zero-drain pillbox or an
/// unpowered mod building must not trigger a false "grid blackout" campaign.
fn powered_defense_dark(ty: &ObjectType, operational: bool) -> bool {
    ty.is_base_defense && ty.powered && ty.power < 0 && !operational
}

/// A high-output reactor is worth some extra travel, but never an unlimited
/// across-map redirect. The caller also enforces a local distance cap.
fn power_target_rank(distance: i32, output: i32) -> i32 {
    distance.saturating_sub((output.max(0) / 100).min(9))
}

#[cfg(all(test, tests_sim_p_s))]
mod power_suppression_tests {
    use super::{power_target_rank, powered_defense_dark};

    #[test]
    fn only_power_dependent_defenses_signal_a_real_loss_of_power() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let tesla = rules.object("TESLA").expect("retail Tesla coil");
        let pillbox = rules.object("GAPILL").expect("retail pillbox");
        assert!(powered_defense_dark(tesla, false));
        assert!(!powered_defense_dark(tesla, true));
        assert!(!powered_defense_dark(pillbox, false));
    }

    #[test]
    fn a_nearby_plant_beats_a_far_reactor_but_output_matters_locally() {
        assert!(power_target_rank(9, 200) < power_target_rank(30, 2_000));
        assert!(power_target_rank(12, 2_000) < power_target_rank(10, 200));
    }
}

/// A threat is urgent when it lies within the next local push, not merely
/// anywhere on the map. The narrow distance condition protects v10's wins.
fn strike_on_approach(anchor: (u16, u16), chosen: (u16, u16),
    strike: (u16, u16)) -> bool {
    cell_distance(strike, chosen) <= 12
        && cell_distance(strike, anchor) <= cell_distance(chosen, anchor) + 6
}

#[cfg(all(test, tests_sim_p_s))]
mod strategic_threat_tests {
    use super::*;

    #[test]
    fn a_remote_strike_does_not_hijack_a_winning_attack_route() {
        assert!(strike_on_approach((2, 2), (15, 2), (18, 2)));
        assert!(!strike_on_approach((2, 2), (15, 2), (40, 2)));
        assert!(!strike_on_approach((2, 2), (15, 2), (15, 30)));
    }
}

/// How near an enemy's own defense has to stand to the structure the fist is
/// walking at before the defense is the thing to kill first, in cells: far
/// enough to cover the approach, near enough that it is that structure's gun
/// and not another base's.
const DEFENSE_CLEAR_CELLS: i32 = 8;

/// The nearest enemy structure with a weapon that covers `target`, if any.
///
/// A defense is what the fist has to walk through, and the economy building
/// behind it is only reachable once the gun is gone. `Primary=` (or any other
/// weapon slot) is the rules' own answer to "does this structure shoot", which
/// is the data's statement of intent: `[GAPILL]` and `[ATESLA]` carry one, a
/// refinery and a lab do not. Aircraft and units are not in the list — this is
/// the structure the fist is going to, and a defending tank walks into the
/// fight on its own.
fn covering_defense(
    structures: &[(&ObjectType, EnemyEntity)],
    target: EnemyEntity, rules: &RuleSet, obs: &Observation<'_>,
) -> Option<EnemyEntity> {
    structures
        .iter()
        .filter(|(ty, enemy)| {
            enemy.entity_id != target.entity_id
                && obs.visible_enemy_building_operational(rules, enemy.entity_id)
                && (0..8).any(|slot| ty.weapon_at(slot).is_some())
        })
        .filter(|(ty, enemy)| {
            let reach=super::super::siege_counter::battery_reach(rules,ty);
            let dx=i32::from(enemy.cell.0)-i32::from(target.cell.0);
            let dy=i32::from(enemy.cell.1)-i32::from(target.cell.1);
            reach>0 && dx*dx+dy*dy<=reach.min(DEFENSE_CLEAR_CELLS).pow(2)
                && !obs.visible_enemy_invulnerable(enemy.entity_id)
        })
        .min_by_key(|(_, enemy)| {
            let dx = i32::from(enemy.cell.0) - i32::from(target.cell.0);
            let dy = i32::from(enemy.cell.1) - i32::from(target.cell.1);
            (dx * dx + dy * dy, enemy.entity_id)
        })
        .map(|(_, enemy)| *enemy)
}

/// How near a structure has to stand to the straight line from the fist to its
/// target to block it, in cells: one wall's thickness plus the gap a unit needs
/// to squeeze past.
const BLOCKING_CELLS: i32 = 2;

/// The enemy structure standing on the way to `target`, nearest the fist first.
///
/// Tested against the straight line rather than the pathfinder: the question is
/// "what is between us and it", and the answer only has to be good enough to
/// pick the one thing to shoot. A structure *behind* the target does not count —
/// `path_crosses` clamps the projection to the segment's ends.
pub(super) fn blocking_structure(
    structures: &[(&ObjectType, EnemyEntity)],
    from: (u16, u16),
    target: EnemyEntity,
) -> Option<EnemyEntity> {
    structures
        .iter()
        .filter(|(_, enemy)| enemy.entity_id != target.entity_id)
        .filter(|(_, enemy)| {
            super::super::orders::path_crosses(&[enemy.cell], from, target.cell, BLOCKING_CELLS)
        })
        .min_by_key(|(_, enemy)| (cell_distance(enemy.cell, from), enemy.entity_id))
        .map(|(_, enemy)| *enemy)
}

/// How far along the walk the neutral scan looks, in cells.
const NEUTRAL_SCAN_CELLS: i32 = 24;

/// The first building on the straight line from `from` to `to` that belongs to
/// nobody, nearest the army first — but only one the army may treat as a door.
///
/// A neutral structure is closed ground like any other, and the army that walks
/// into one and stops is the army that never arrives. It is not in
/// `census.enemies` — nobody owns it — so the ledger keeps it in
/// `census.neutrals` (`Observation::neutral_structures`) and the line is tested
/// against those, not against every cell of the map.
///
/// **A building an enemy can be inside is not a door.** `CanBeOccupied=yes` with
/// `CanOccupyFire=yes` and `MaxNumberOccupants=` above zero is a bunker: it
/// shoots back through whoever is standing in it, and the shooter is not the
/// building, so it never appears in `census.enemies` either. Demolishing one is
/// the worst trade on the map — the army walks into its guns, spends the
/// engagement on a structure worth nothing, and does not arrive.
///
/// Measured on Arena.mmx seed 0x5EED at 24000 ticks with the death ledger on:
/// **13 of the local house's 37 losses were to `CABUNK01`**, a neutral concrete
/// bunker (`CanBeOccupied=yes`, `MaxNumberOccupants=8`, `CanOccupyFire=yes`),
/// including all five of its machine-gun towers. That is 35% of the army spent
/// on map decoration, and the wish list reads it from the other side — its own
/// complaint is that auto play likes demolishing neutral buildings too much.
///
/// So an occupiable structure is left out of the demolition list and the walk
/// goes around it, which is what `avoidance` already does for anything it can
/// see shooting. A bunker nobody is inside shoots nothing, and the line passes
/// it as harmless ground.
pub(super) fn neutral_blocker(
    census: &Census,
    obs: &Observation<'_>,
    rules: &RuleSet,
    from: (u16, u16),
    to: (u16, u16),
) -> Option<(u64, (u16, u16))> {
    let span = i32::from(from.0)
        .abs_diff(i32::from(to.0))
        .max(i32::from(from.1).abs_diff(i32::from(to.1)));
    if i32::try_from(span).unwrap_or(i32::MAX) < 2 {
        return None;
    }
    // Never replace the enemy objective with a civilian prize or a distant
    // wall. The caller only needs help with a *nearby* physical blockage;
    // local enemy fire is handled by the per-unit combat micro first.
    if census.enemies.iter().any(|enemy| {
        obs.is_cell_visible(enemy.cell.0, enemy.cell.1)
            && cell_distance(enemy.cell, from) <= 8
    }) {
        return None;
    }
    census
        .neutrals
        .iter()
        .filter(|building| {
            cell_distance(building.cell, from) <= 4
                && super::super::orders::path_crosses(&[building.cell], from, to, BLOCKING_CELLS)
        })
        // A bunker is a fight, not a door. `can_be_occupied` alone is not
        // enough: a hospital an engineer may enter is still a wall to the
        // army. The pair that matters is the one that lets the enemy shoot
        // out of it.
        .filter(|building| {
            obs.object_type(rules, building.type_id).is_some_and(|ty| {
                // Oil derricks, hospitals and capturable tech structures are
                // objectives for engineers, NOT doors for tanks to destroy.
                // Non-wall decorations are navigated around by the pathfinder.
                ty.wall && !ty.capturable && !ty.can_be_occupied
            })
        })
        .min_by_key(|building| (cell_distance(building.cell, from), building.entity_id))
        .map(|building| (building.entity_id, building.cell))
}

/// How many candidate targets are asked whether anyone can walk to them.
///
/// The ordinary frame pays one zone-map lookup -- `reachable` short-circuits on
/// the first unit that can walk -- and the bounded scan is what keeps a frame
/// whose every candidate is cut off from that. Twelve is past the number of
/// structures a fist ever picks between: the nearest is nearly always reachable.
const REACHABLE_CANDIDATES: usize = 12;

/// Prefer a refinery within the current local engagement, never one on the
/// other side of the map. A four-cell discount is small beside a distant base
/// but meaningful when both targets are in the same block. Use cell-distance
/// (the same reach metric as the assault), not squared distance.
fn local_objective_rank(distance: i32, refinery: bool) -> i32 {
    distance.saturating_sub(if refinery { 4 } else { 0 })
}

#[cfg(all(test, tests_sim_p_s))]
mod local_objective_tests {
    use super::{local_objective_rank,regional_objective_rank};

    #[test]
    fn v93_a_moving_fist_does_not_make_a_deeper_base_shallower() {
        let home=Some((20,20));
        let fist=(60,20);
        let flank=(42,38);
        let deep=(68,20);
        assert!(regional_objective_rank(home,fist,flank,false)
            <regional_objective_rank(home,fist,deep,true));
        assert!(regional_objective_rank(None,fist,deep,true)
            <regional_objective_rank(None,fist,flank,false));
    }

    #[test]
    fn a_nearby_enemy_outpost_outranks_an_unrelated_distant_refinery() {
        assert!(local_objective_rank(7, false) < local_objective_rank(27, true));
        assert!(local_objective_rank(11, true) < local_objective_rank(9, false));
    }
}


/// The nearest candidate `can_reach` accepts, or the nearest one when it
/// accepts none.
///
/// Split out from [`reachable_target`] so the rule can be tested without a map:
/// the choice is "the first candidate somebody can walk to", and a fixture that
/// paints a zone map to prove it would be testing the zone map.
pub(super) fn pick_reachable(
    nearest_first: &[EnemyEntity],
    can_reach: impl Fn((u16, u16)) -> bool,
) -> Option<EnemyEntity> {
    nearest_first
        .iter()
        .find(|target| can_reach(target.cell))
        .copied()
}

/// The enemy structure nearest `from` that someone in the fist can walk to.
///
/// `orders::issue` refuses a walk the zone map cannot take, and it refuses it
/// per unit, so a fist aimed at an object across water stands at home while the
/// refusal repeats: measured on Death.mmx seed 24301, 187 refusals in one match,
/// every one of them the same `AttackMove`, and the army idle at the bell.
/// Nearest first, then the next, and the first candidate anybody can reach wins.
///
/// If nobody can harm and reach a candidate, review the remaining bounded
/// rotating window rather than repeatedly selecting an impossible target.
fn regional_objective_rank(home:Option<(u16,u16)>,from:(u16,u16),
    at:(u16,u16),refinery:bool)->(i32,i32,i32) {
    let depth=home.map_or(0,|home|cell_distance(home,at));
    (depth/12,local_objective_rank(cell_distance(at,from),refinery),depth)
}

fn reachable_target(
    targets: &[EnemyEntity],
    from: (u16, u16),
    fighters: &[&Unit],
    rules: &RuleSet,
    obs: &Observation<'_>,
    territory:Option<(u16,u16)>,
) -> Option<EnemyEntity> {
    let mut nearest_first: Vec<EnemyEntity> = targets.to_vec();
    nearest_first.sort_by_key(|target| {
        let income = obs.object_type(rules, target.type_id)
            .is_some_and(|ty| ty.resource_destination);
        (regional_objective_rank(territory,from,target.cell,income),target.entity_id)
    });
    let head = nearest_first.len().min(REACHABLE_CANDIDATES);
    let tail = &nearest_first[head..];
    nearest_first[..head].iter().chain(tail.iter().cycle()
        .skip((obs.tick()/120) as usize % tail.len().max(1))
        .take(tail.len().min(REACHABLE_CANDIDATES)))
        .find(|target| (target.entity_id==0 || !obs.visible_enemy_invulnerable(target.entity_id))
            && target_reachable(target,fighters,rules,obs)).copied()
}

/// Native damage admission plus reachable approach. The cell of a building
/// can itself be occupied; a ready gun or nearby reachable perimeter is a
/// legitimate attack opportunity even when the occupied centre is blocked.
pub(super) fn ground_fighter(unit:&Unit,rules:&RuleSet,obs:&Observation<'_>)->bool {
    matches!(unit.slot,super::super::census::Slot::Infantry|super::super::census::Slot::Vehicle)
        && !unit.traits.aircraft && obs.object_type(rules,unit.type_id).is_some_and(|ty|
            ty.movement_zone!=crate::rules::locomotor_type::MovementZone::Fly && !ty.jumpjet && !ty.balloon_hover)
}

pub(super) fn unit_target_reachable(target:&EnemyEntity,unit:&Unit,rules:&RuleSet,obs:&Observation<'_>)->bool {
    use crate::sim::control::observation::Engage;
    let id=unit.entity_id;
    let reachable=|cell| super::super::orders::reachable(rules,obs,id,cell);
    if target.entity_id==0 {return reachable(target.cell);}
    if !obs.can_hurt(rules,id,target.entity_id) {return false;}
    match obs.engage(rules,id,target.entity_id) {
        Engage::Cannot=>false,
        Engage::Ready=>true,
        Engage::OutOfRange=>{
            if obs.object_type(rules,target.type_id).is_some_and(|ty|ty.category==ObjectCategory::Building) {
                obs.object_type(rules,unit.type_id).is_some_and(|ty|
                    super::super::orders::building_perimeter_reachable(
                        rules,obs,ty.movement_zone,unit.cell,target.entity_id))
            } else {reachable(target.cell)}
        }
    }
}

fn target_reachable(target:&EnemyEntity,fighters:&[&Unit],rules:&RuleSet,obs:&Observation<'_>)->bool {
    fighters.iter().any(|unit|unit_target_reachable(target,unit,rules,obs))
}

/// The enemy structure nearest `from`, ties going to the earlier one in
/// storage order. Integer cells, so the choice is deterministic.
fn nearest_target(targets: &[EnemyEntity], from: (u16, u16)) -> Option<EnemyEntity> {
    let mut best: Option<(i32, EnemyEntity)> = None;
    for target in targets {
        let dx = i32::from(target.cell.0) - i32::from(from.0);
        let dy = i32::from(target.cell.1) - i32::from(from.1);
        let distance = dx * dx + dy * dy;
        if best.is_none_or(|(closest, _)| distance < closest) {
            best = Some((distance, *target));
        }
    }
    best.map(|(_, target)| target)
}

