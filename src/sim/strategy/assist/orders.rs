//! The army's direct orders, for the units no team has taken: an idle combat
//! unit goes on area guard, an engineer walks into the bridge hut whose span is
//! down or into a building it may capture, a spy walks into the building worth
//! most, an `Occupier=` rifleman garrisons a building near the base, and an
//! idle scout detours for a crate it can walk to.
//!
//! Each is a click the player already has, issued as the same command: the
//! Capture click (engineers, spies, bridge huts, garrisons) and the Enter click
//! (docking a vehicle into a depot). Nothing here decides what a click *does* —
//! `InfantryClass::PerCellProcess`, `BuildingClass::CanBeOccupiedBy` and the
//! entry queries own that.
//!
//! Native teams carry the attack. An `AITrigger` creates a team, its script
//! assigns missions, and `team_script_vm` writes them onto the members. Those
//! missions have no player equivalent, and a team's script already runs for a
//! brain-driven house, so this module only covers **the units no team has
//! taken**: an idle one goes on area guard where it stands, and the sim's own
//! Guard mission decides what it engages and where it returns to. That is the
//! native posture for a unit no team has taken — it sits, it does not charge,
//! and it is the sim, not this module, that picks its fight.
//!
//! Sending every idle unit at the nearest hostile instead is what a play test
//! loses with: the opening squad walks into the enemy's own pre-placed force
//! and dies, the plan loses the units it was going to recruit, and the base
//! keeps spending on replacements it cannot afford.
//!
//! That leaves the offensive half to the teams, which is where the retail AI
//! puts it: a hostile the enemy owns is what an `AITrigger` needs, and the
//! enemy search that sets it runs in the house's own Strategy tick
//! (`sim::house_strategy`), which the brain asks for.
//!
//! Every order here passes through [`super::tracked`], which remembers what
//! each unit has been told and refuses to say it again until the intent has
//! expired, has changed, or its target has moved. That is what keeps a toggle
//! from undoing itself and a walk-in from being restarted every frame — and
//! what keeps the whole per-frame budget from going on one army's standing
//! orders.
//!
//! Every order that names an object also passes through [`admits`], which asks
//! the simulation whether this unit can act on that object at all: the same
//! `GetFireError` / `What_Action_OnObject` answer the player's click gets. The
//! brain aims units at what the house can see, not at what the unit can do, so
//! without that door a dog is walked to a tank its jaw cannot touch and an
//! engineer to a building that answers Repair — both refused on arrival, both
//! read as a stuck unit.

use std::collections::{BTreeMap,BTreeSet};

use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::command::Command;
use crate::sim::control::brain::Outbox;
use crate::sim::control::intent::Intent;
use crate::sim::production::CanBuild;
use crate::sim::control::observation::{EnemyEntity, Observation};
use crate::sim::control::{Goal, MicroKind, MicroParams};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::strategy::assist::AssistBrain;

use super::advance::cell_distance;
use super::squared_distance;
use super::tracked::TrackedKind;
use super::tasks::JobKind;

mod common;
mod mining;

// Ordinary ore work has one owner in every game mode. Slave refinery
// deployment is a different native capability, not a mode-specific policy.
pub(in crate::sim::strategy::assist) use mining::{
    Director as MiningDirector, ore_truck, harvesters, harvester_safety,
    stand_miner_down, review_raid_districts,
};

/// The admission half, re-exported so every caller keeps the path it had.
pub(in crate::sim::strategy::assist) use common::{
    admits, already_attacking, committed_garrison_entry, issue, issue_tracked,
    on_map, ordered_this_frame, reachable,
};

/// Bound the work of a single task per frame, not the total units controlled.
/// The interactive host accepts 512 commands per frame; eight here was a
/// separate L3 choke point. With ten starting infantry near the MCV, two were
/// untouched until the next task refresh and could obstruct its foundation.
/// A moderate cap still avoids flooding a 20k-unit match with low-value orders.
const FORCE_ORDERS_PER_FRAME: usize = 24;

/// The intents that mean a unit is already on its way somewhere: the advance
/// step owns those, and a guard here would pull it back out of the push.
const PUSHING: &[TrackedKind] = &[
    TrackedKind::Attack,
    TrackedKind::AttackMove,
    TrackedKind::Move,
];

/// How near one of the house's own buildings a bridge or a garrison has to be
/// for the policy to spend a unit on it, in cells. A garrison is only worth
/// holding where the base is, and a bridge nobody crosses is an engineer spent
/// for nothing.
const HOME_REACH_CELLS: i32 = 12;

/// How many of the house's soldiers may be inside buildings at once.
///
/// This home reserve still leaves mobile guards outside. Front-line houses
/// add their actual open seats to the ceiling, up to a separate bounded cap.
/// A garrisoned rifleman is in limbo: `order_actor_admits` refuses it, and no
/// step here brings it back out, so every unit sent in leaves the army for
/// good. Measured on Death.mmx (America, seed 24301, 36000 ticks) the uncapped
/// rule put 28-40 riflemen into `Mission::Capture` and out of the playfield,
/// which is where the 56-unit gap between the old `fighters=99` and the 50
/// units the brain could actually move came from. Retail's own base-defence
/// teams hold a handful of structures; the rest of the army stays outside.

// Why there is no boarding step here. Wiring one — an idle rifleman climbing
// into his own empty carrier, a correct Enter click (`Goal::Enter` and
// `can_enter_transport` both answered as expected) — cost the reference match
// nine thousand ticks: `won at 25636` became `won at 34897`, and with the army's
// strength count corrected to skip units the gate would refuse, the match
// stopped winning inside its 36000-tick cap. Whether the carrier loses value
// once loaded or the boarded unit is simply not where the push needs it is not
// established, so the step stays out and recorded rather than guessed at.

/// Every unit that walks into an enemy building takes one it may: the Capture
/// click, which an engineer's capture and a spy's infiltration both are.
///
/// Natively the capture mission starts from the same order path the player's
/// click uses; a brain-driven house never receives that click, so the brain
/// issues the order. The two units differ only in what the building's own
/// per-cell handler does when they arrive — `InfantryClass::PerCellProcess`
/// captures it for an `Engineer=` and infiltrates it for an `Infiltrate=` — so
/// one order serves both, and neither unit would otherwise do anything: a spy
/// carries no weapon worth ranking and an engineer carries none at all.
///
/// What they walk at differs, because the click's own admission does: a spy
/// needs `Spyable=` (see [`Observation::spyable_buildings`]) while an engineer
/// needs `Capturable=`. And a spy's target is picked by what the building is
/// worth, not by what is nearest — walking the house's only spy into the
/// derrick next door is how the feature is wasted.
/// Reconcile previous observable prizes before procurement, clearance,
/// guard and yard decisions, even if the engineer was consumed by Capture.
/// Loss of sight alone does not erase the pending prize.
pub(super) fn observe_capture_receipts(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>) {
    let now=obs.tick();
    brain.captured_assets.retain(|id,_|obs.owns_object(*id)&&obs.health(*id).is_some_and(|hp|hp>0));
    // A durable delivery job may precede its first accepted Capture.
    // Admission and observed native Capture, not the job's mere existence,
    // establish an engineering claim for the ownership counter below.
    for u in brain.census.units.iter().filter(|u|u.traits.engineer) {
        if let Some(target)=super::safety::native_capture_target(obs,u)
            .filter(|id|brain.capturable_last.contains_key(id)) {
            brain.capture_claims.insert(target);
        }
    }
    let landed:Vec<_>=brain.capturable_last.keys().copied().filter(|id|
        obs.owns_object(*id)&&obs.health(*id).is_some_and(|hp|hp>0)
            && obs.entity_type(rules,*id).is_some_and(|ty|ty.category==ObjectCategory::Building)
    ).collect();
    for id in landed {
        let engineer=brain.capture_claims.remove(&id);
        if brain.captured_assets.insert(id,now).is_none() && engineer {
            brain.engineers.note_captured();
        }
        brain.capturable_last.remove(&id);
        log::info!("auto play: stable_u11_asset_owned tick={now} asset={id} engineering_claim={engineer}");
    }
    // Remove a disproved site only after its remembered cell is in sight.
    // Existing but temporarily non-capturable buildings keep their receipt.
    brain.capturable_last.retain(|id,cell|
        !obs.is_cell_visible(cell.0,cell.1)||obs.observed_object_cell(*id).is_some());
    brain.capture_claims.retain(|id|brain.capturable_last.contains_key(id));
}

pub(super) fn captures(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let tick = obs.tick();
    // A dog can discover a cash refinery long before we have a spy. Remember
    // the *observed cell* even if no engineer/spy exists yet; otherwise the
    // early return below loses the only reconnaissance that could later guide
    // a spy through shroud. A remembered cell is never authority to click a
    // hidden entity -- it can only be a Move/reconnaissance destination.
    // Store only real sightings. Full-map spyable_buildings is a native
    // entity query, not permission to learn a hidden building's position.
    // Close agent missions only on observable disappearance, not on the
    // assumption that a spy made it inside. The next spy may try the same
    // money target after a bounded cooldown; one raid is never a permanent
    // 'already infiltrated' flag for a Storage building.
    let alive: BTreeSet<u64> = brain.census.units.iter()
        .map(|unit| unit.entity_id).collect();
    let finished: Vec<(u64,u64)> = brain.spy_attempts.iter()
        .filter(|(agent,_)| !alive.contains(agent))
        .map(|(agent,(building,_,_))| (*agent,*building)).collect();
    for (agent, building) in finished {
        brain.spy_attempts.remove(&agent);
        brain.spy_target_retry.insert(building, tick.saturating_add(450));
        log::debug!("auto play: spy {agent} disappeared at target {building}; outcome unconfirmed, retry permitted later");
    }
    brain.spy_target_retry.retain(|_,until| *until > tick);
    brain.specialist_risk_after.retain(|_, until| *until > tick);
    brain.spy_kind_recent.retain(|_, when|
        tick.saturating_sub(*when) < 2_400);
    // TaskLedger already owns the no-progress window. Do not measure
    // a spy's stationary time since spawn as the age of a later mission.
    let ended:Vec<_>=brain.spy_attempts.iter().filter_map(|(&actor,&(site,_,at))|{
        let live=brain.tracked.tasks.get(actor).is_some_and(|job|
            job.kind==JobKind::Spy&&job.target==Some(site));
        let native=brain.census.unit(actor).is_some_and(|u|
            u.controllable()&&super::safety::native_capture_target(obs,u)==Some(site))
            &&brain.tracked.primary_goal(actor)==Some(Goal::Capture{target:site})
            &&!brain.safety.specialist_returning(actor);
        (tick.saturating_sub(at)>=75&&!live&&!native).then_some((actor,site))
    }).collect();
    for (actor,site) in ended{
        brain.spy_attempts.remove(&actor);
        brain.spy_errand.remove(&actor);
        brain.spy_target_retry.entry(site).or_insert(tick.saturating_add(180));
    }
    brain.spy_uniform_retry.retain(|agent,_| alive.contains(agent));
    brain.specialist_waypoints.retain(|actor,_|
        alive.contains(actor)&&!brain.safety.specialist_returning(*actor)
            &&!obs.owned_by_hand(*actor));
    brain.specialist_waypoint_scan_after.retain(|agent,end|alive.contains(agent) && tick<*end);
    let visible_spy_cells: BTreeSet<(u16, u16)> = obs.spyable_buildings(rules)
        .filter(|e|obs.is_cell_visible(e.cell.0,e.cell.1)
            &&obs.object_type(rules,e.type_id).is_some_and(|ty|useful_spy_site(rules,obs,ty)))
        .map(|e|e.cell).collect();
    for &cell in &visible_spy_cells { brain.spy_sites.insert(cell, tick); }
    brain.spy_sites.retain(|cell, since| {
        tick.saturating_sub(*since) < SPY_SITE_MEMORY_FRAMES
            && (!obs.is_cell_visible(cell.0, cell.1) || visible_spy_cells.contains(cell))
    });
    // Always reconcile observed ownership *before* checking for available
    // engineers. The successful engineer is consumed on entering the building;
    // there may be no engineer alive on the very frame its capture appears.
    // Neutral structures are public map objectives (v2 requirement). Enemy
    // buildings are not: an enemy-owned factory in unexplored fog cannot be
    // chosen for an engineer simply because the native list knows it exists.
    // Procurement and dispatch see the same candidate set. A known type
    // with Capturable=yes is not permission to click a shrouded building,
    // a native repair target or a building with an invalid lifecycle.
    let mut engineer_targets:Vec<_>=obs.engineering_sites(rules)
        .filter_map(|(site,repair)|(!repair).then_some(site)).collect();
    engineer_targets.sort_by_key(|site|site.entity_id);
    engineer_targets.dedup_by_key(|site|site.entity_id);
    // The early receipt pass owns completion; this pass refreshes current
    // legal candidate sightings for the next observation.
    for site in &engineer_targets {
        brain.capturable_last.insert(site.entity_id,site.cell);
    }
    if !brain.census.units.iter().any(|unit|
        walks_into_buildings_flags(&unit.traits)) { return; }
    // Which of those belong to an enemy, and where that enemy's units stand.
    // `capturable_buildings` is every `Capturable=` building the house can see —
    // the map's own oil derricks and hospitals included — and the nearest of
    // them was how an engineer walked straight into a base: the derrick inside
    // the enemy's yard is near, and the engineer that goes for it is a 500-credit
    // gift. Buildings do not guard anything, so only units count as pressure.
    let hostile: BTreeSet<u64> = obs
        .visible_enemy_entities()
        .map(|entity| entity.entity_id)
        .collect();
    let guards: Vec<(u16, u16)> = obs
        .visible_enemy_entities()
        .filter(|entity| {
            obs.object_type(rules, entity.type_id)
                .is_some_and(|ty| ty.category != ObjectCategory::Building)
        })
        .map(|entity| entity.cell)
        .collect();
    // Only real, currently operational gun emplacements obstruct a safe
    // engineer approach. A *defenceless* captured construction yard, factory
    // or tech lab must not count as a gun and forever exclude itself or the
    // abandoned factory standing behind it from all engineer missions.
    let site_threats: Vec<_> = obs.visible_enemy_entities().collect();
    // Destination survivability is independent of the claimant. Evaluate it
    // once per candidate instead of repeating the building/weapon scan for
    // every engineer. The final arbiter still checks the live assignment.
    // A submitted Stop is not a receipt. Until the native Capture has
    // actually lost its target, another engineer must not replace it.
    let live_prizes:BTreeSet<_>=brain.census.units.iter().filter(|u|u.traits.engineer)
        .filter_map(|u|super::safety::native_capture_target(obs,u)).collect();
    let eligible_engineer_targets: Vec<_> = engineer_targets.iter().copied()
        .filter(|target|!live_prizes.contains(&target.entity_id))
        .filter(|target|!brain.specialist_shuttles.values().any(|trip|
            trip.capture_prize(obs)==Some(target.entity_id)))
        .filter(|target| super::asset_ops::capture_opportunity(brain,rules,obs,target,&site_threats))
        .collect();
    let structures: Vec<(u16, u16)> = obs.visible_enemy_entities()
        .filter(|entity| obs.object_type(rules, entity.type_id).is_some_and(|ty| {
            ty.category == ObjectCategory::Building && ty.is_base_defense
                && obs.visible_enemy_building_operational(rules, entity.entity_id)
        }))
        .map(|entity| entity.cell).collect();
    // A scout role is NOT disguise detection. The native target scan reads
    // DetectDisguise; control and parasites are independent real hazards.
    // Spy route safety is actor-specific, not a shared square watcher list.
    // The *disguise* specimen is decided before the infiltration-route veto.
    // A dog beside a refinery makes the infiltration unsafe, but that must
    // not prevent a remote MakeupKit shot at a Conscript elsewhere on the map.
    let disguise_sites: Vec<(EnemyEntity, u8)> = obs
        .spyable_buildings(rules)
        .filter(|target| obs.is_cell_visible(target.cell.0, target.cell.1))
        .filter_map(|target| {
            let ty = obs.object_type(rules, target.type_id)?;
            // A class the house has already unlocked is not worth a second spy:
            // one barracks infiltration gives veteran infantry for the match,
            // one war factory gives veteran vehicles, one lab gives the tech.
            // The walk is spent on money, power, radar and the superweapon
            // instead, where the effect is per building.
            if !useful_spy_site(rules,obs,ty) {
                return None;
            }
            Some((target, infiltration_value(rules, ty, obs.credits())))
        })
        .collect();
    let spy_targets: Vec<(EnemyEntity, u8)> = disguise_sites.iter().copied()
        // Entrance and live uniform checks are performed for each spy.
        // An engineer already claiming this prize should take ownership,
        // rather than have a spy enter it at the same moment.
        .filter(|(target, _)| !engineer_claimed(
            rules, obs, &brain.census, &brain.tracked, *target))
        // A second spy should choose another live target briefly after the
        // first disappears, but never mark money/power as one-time effects.
        .filter(|(target, _)| !brain.spy_target_retry.contains_key(&target.entity_id))
        .collect();
    // A missing spy is no proof of success: dogs, turrets and capture can
    // all remove it before infiltration. Only permanent house effects confirm
    // the one-time veterancy and stolen-tech classes. Money and blackout are
    // temporary effects, so neither is falsely marked as a lasting unlock.
    if !brain.spy_errand.is_empty() {
        let alive: std::collections::BTreeSet<u64> = brain
            .census
            .units
            .iter()
            .map(|unit| unit.entity_id)
            .collect();
        let done: Vec<(u64, u8)> = brain
            .spy_errand
            .iter()
            .filter(|(unit, _)| !alive.contains(*unit))
            .map(|(unit, code)| (*unit, *code))
            .collect();
        for (unit, _) in &done {
            brain.spy_errand.remove(unit);
        }
        for (_, code) in done {
            // The spy may have been killed by a dog. Only the actual house
            // veterans/stolen-tech flags are a receipt, not disappearance.
            if obs.spy_class_effect_observed(code) {
                log::info!("auto play: stable_u16_spy_effect tick={tick} permanent_class={code}");
            }
        }
    }
    let mut issued = 0;
    for unit in &brain.census.units {
        if issued >= FORCE_ORDERS_PER_FRAME {
            break;
        }
        if !unit.controllable() || ordered_this_frame(out, unit.entity_id)
            || brain.specialist_shuttles.values().any(|task|
                task.has_passenger(unit.entity_id)) {
            continue;
        }
        let Some(ty) = obs.object_type(rules, unit.type_id) else {
            continue;
        };
        if !walks_into_buildings(rules, ty) {
            continue;
        }
        if ty.engineer
            && (brain.tracked.tasks.get(unit.entity_id).is_some_and(|j|
                matches!(j.kind,JobKind::Bridge|JobKind::Disarm))
                ||super::safety::native_capture_target(obs,unit).is_some()
                || brain.tracked.held(tick,unit.entity_id)
                || brain.campaign_repairs.values().any(|(actor,_,_)|*actor==unit.entity_id))
        {continue;}
        if (ty.agent||ty.engineer)&&brain.safety.specialist_returning(unit.entity_id){
            brain.specialist_waypoints.remove(&unit.entity_id);
            continue;
        }
        if ty.agent && brain.tracked.held(tick,unit.entity_id) {continue;}
        let spy_guns=if ty.agent {
            super::safety::envelopes(rules,obs,unit.entity_id,&site_threats,true)
        }else{Vec::new()};
        if ty.agent && super::safety::native_capture_target(obs,unit).is_some_and(|target|
            brain.tracked.tasks.get(unit.entity_id).is_some_and(|job|
                job.kind==JobKind::Spy && job.target==Some(target)
                && spy_capture_route_safe(rules,obs,unit.entity_id,unit.cell,target,job.cell,&spy_guns))) {
            continue;
        }
        let mut staged_target=None;
        if ty.agent||ty.engineer {
            if let Some((target,post,last,progress,end))=brain.specialist_waypoints.get(&unit.entity_id).copied() {
                let id=unit.entity_id;
                let improved=squared_distance(unit.cell,post)<squared_distance(last,post);
                let (last,progress,end)=if improved{(unit.cell,tick,tick.saturating_add(900))}
                    else{(last,progress,end)};
                let reached=squared_distance(unit.cell,post)<=2*2;
                let kind=if ty.agent{JobKind::Spy}else{JobKind::Engineer};
                let site_ok=if ty.agent{obs.spy_uniform_matches_visible_enemy(id,target)}
                    else{brain.asset_ops.permits_capture(id,target)
                        &&eligible_engineer_targets.iter().any(|e|e.entity_id==target)};
                let direct=site_ok&&if ty.agent{
                    spy_capture_route_safe(rules,obs,id,unit.cell,target,None,&spy_guns)
                }else{brain.safety.engineer_assignment(rules,obs,unit,target)};
                let current_leg=if ty.agent{spy_leg_safe(&spy_guns,unit.cell,post,false)}
                    else{super::safety::capture_leg_safe(rules,obs,id,unit.cell,post,&site_threats)};
                let valid=tick<end && tick.saturating_sub(progress)<300
                    && !brain.tracked.tasks.reserved(kind,target,id)
                    && obs.observed_object_cell(target).is_some()
                    && obs.can_take_building(rules,id,target)
                    && site_ok&&reachable(rules,obs,id,post)
                    && current_leg
                    && brain.safety.specialist_route(ty.agent,unit.cell,post);
                if valid && !direct && !reached {
                    brain.specialist_waypoints.insert(id,(target,post,last,progress,end));
                    if obs.destination(id)!=Some(post) && issue_tracked(&mut brain.tracked,
                        brain.trace,out,rules,obs,id,TrackedKind::Move,None,Some(post),Goal::Move{cell:post}) {
                        issued+=1;
                    }
                    continue;
                }
                brain.specialist_waypoints.remove(&id);
                if direct&&!brain.tracked.tasks.reserved(kind,target,id)
                    &&obs.observed_object_cell(target).is_some_and(|cell|
                        brain.safety.specialist_route(ty.agent,unit.cell,cell)){
                    staged_target=Some(target);
                } else if !valid || reached {
                    if !current_leg{
                        brain.tracked.cancel_for_safety(id);
                        brain.safety.abandon(id);
                    }
                    brain.specialist_risk_after.insert((id,target),tick.saturating_add(180));
                    if obs.destination(id)==Some(post) {
                        brain.tracked.cancel_for_safety(id);
                        let _=out.want(id,0,Goal::Stop);
                        continue;
                    }
                    if !current_leg{continue;}
                }
            }
        }
        // Retail [SPY]'s MakeupKit carries MakesDisguise: the same ordinary
        // Attack click the player uses makes the spy wear the *victim's* enemy
        // house uniform. Use the native fire/detonation path; never edit
        // Simulation disguise state. Only click an actually visible enemy
        // infantryman from the house whose building we intend to infiltrate.
        if ty.agent && has_disguise_weapon(rules, ty) {
            if brain.spy_uniform_retry.get(&unit.entity_id).is_some_and(|(id,end)|
                tick<*end && obs.attack_target(unit.entity_id)==Some(*id)
                    && obs.observed_object_cell(*id).is_some()) {continue;}
            // Retail MakeupKit has Range=-2: its native shot changes clothes
            // without walking to the specimen. The old 18-cell and straight
            // path safety checks excluded exactly the useful distant soldiers
            // before L2 ever saw Attack. Modded positive-range kits retain a
            // conservative approach check; no teleport or sim-state write.
            let remote = disguise_shot_is_remote(rules, ty);
            let already_suited=spy_targets.iter().any(|(site,_)|
                obs.spy_uniform_matches_visible_enemy(unit.entity_id,site.entity_id)
                    && obs.can_take_building(rules,unit.entity_id,site.entity_id)
                    && spy_capture_route_safe(rules,obs,unit.entity_id,unit.cell,site.entity_id,None,&spy_guns));
            let desired = disguise_sites.iter()
                .filter(|(site, _)| obs.can_take_building(
                    rules, unit.entity_id, site.entity_id))
                .filter(|(site,_)|!engineer_claimed(rules,obs,&brain.census,&brain.tracked,*site))
                .max_by_key(|(site, value)| (
                    obs.spy_uniform_matches_visible_enemy(unit.entity_id,site.entity_id),
                    spy_target_score(brain,rules,obs,site,*value,tick,unit.cell),
                    -squared_distance(unit.cell,site.cell)));
            // A spy can change uniform *before* the dog discovers a refinery.
            // Requiring a currently visible Spyable building to fire the
            // MakeupKit was a needless dependency: enemy infantry can be
            // visible long before their factory is. When a site is visible,
            // insist on that house's uniform; otherwise take any safe visible
            // hostile infantry specimen and save the long walk for later.
            let need_uniform=!already_suited && desired.is_none_or(|(site,_)|
                !obs.spy_uniform_matches_visible_enemy(unit.entity_id,site.entity_id));
            let uniform = obs.visible_enemy_entities()
                .filter(|_|need_uniform)
                .filter(|enemy| desired.map_or(true, |(site, _)|
                    obs.visible_enemy_same_owner(enemy.entity_id, site.entity_id)))
                .filter(|enemy| obs.entity_type(rules, enemy.entity_id)
                    .is_some_and(|inf| inf.category == ObjectCategory::Infantry
                        && !inf.agent && !mind_controls(rules, inf)
                        && !super::kite::carries_parasite(rules, inf)
                        && !inf.detect_disguise))
                .filter(|enemy| !obs.spy_uniform_matches_visible_enemy(
                    unit.entity_id, enemy.entity_id))
                .filter(|enemy| remote
                    || (squared_distance(unit.cell, enemy.cell) <= 18 * 18
                        && !spy_gun_crossfire_except(rules, obs,
                            unit.entity_id, unit.cell, enemy.cell, Some(enemy.entity_id))))
                // A legal fire error is necessary, but does not by itself
                // prove that the projectile hit or the uniform changed.
                .filter(|enemy| !brain.spy_uniform_retry.get(&unit.entity_id)
                    .is_some_and(|(id,end)|*id==enemy.entity_id && tick<*end))
                .filter(|enemy| admits(rules, obs, unit.entity_id,
                    &Goal::Attack { target: enemy.entity_id }))
                .min_by_key(|enemy| (squared_distance(unit.cell, enemy.cell), enemy.entity_id));
            if let Some(infantry) = uniform {
                if obs.attack_target(unit.entity_id) == Some(infantry.entity_id) {
                    continue;
                }
                if brain.spy_uniform_retry.get(&unit.entity_id)
                    .is_some_and(|(specimen, until)|
                        *specimen == infantry.entity_id && tick < *until)
                {
                    continue;
                }
                if issue_tracked(&mut brain.tracked, brain.trace, out,
                    rules, obs, unit.entity_id, TrackedKind::Engage,
                    Some(infantry.entity_id), Some(infantry.cell),
                    Goal::Attack { target: infantry.entity_id }) {
                    brain.spy_uniform_retry.insert(unit.entity_id,
                        (infantry.entity_id, tick.saturating_add(75)));
                    log::info!("auto play: spy {} issued disguise Attack on enemy infantry {} (remote={remote}) targeted site={:?}",
                        unit.entity_id, infantry.entity_id,
                        desired.map(|(site, _)| site.entity_id));
                    issued += 1;
                    continue;
                }
            } else if need_uniform && tick % 150 == 0 {
                log::info!("auto play: spy {} no legal uniform specimen (remote={remote}, site={:?}); awaiting visibility",
                    unit.entity_id, desired.map(|(site, _)| site.entity_id));
            }
        }
        // A spy takes what is worth most; anyone else takes what is nearest.
        let chosen = if ty.agent {
            let staged=staged_target.and_then(|id|spy_targets.iter().find(|(site,_)|
                site.entity_id==id && obs.can_take_building(rules,unit.entity_id,id))
                .map(|(site,_)|*site));
            let reserved = brain.tracked.tasks.get(unit.entity_id)
                .filter(|job| job.kind == JobKind::Spy).and_then(|job|
                    spy_targets.iter().find(|(target, _)| Some(target.entity_id) == job.target
                        && obs.can_take_building(rules, unit.entity_id, target.entity_id))
                    .map(|(target, _)| *target));
            staged.or(reserved).or_else(|| spy_targets
                .iter()
                .filter(|(target, _)| obs.can_take_building(
                    rules, unit.entity_id, target.entity_id))
                .filter(|(target, _)| !brain.tracked.claimed_by_other(
                    tick, TrackedKind::Capture, target.entity_id, unit.entity_id))
                .filter(|(target, _)| !brain.tracked.tasks.reserved(
                    JobKind::Spy, target.entity_id, unit.entity_id))
                .filter(|(target,_)|!brain.specialist_waypoints.iter().any(|(actor,(site,_,_,_,end))|
                    *actor!=unit.entity_id && *site==target.entity_id && tick<*end))
                .filter(|(target, _)| !brain.specialist_risk_after
                    .get(&(unit.entity_id, target.entity_id))
                    .is_some_and(|until| *until > tick))
                // Each actual observer is checked separately. A uniform
                // appropriate for one house does not fool all other houses.
                // Ordinary guns that really accept it are not hazards.
                .filter(|(target,_)|brain.safety.specialist_route(true,unit.cell,target.cell)
                    &&spy_capture_route_safe(rules,obs,unit.entity_id,
                        unit.cell,target.entity_id,None,&spy_guns))
                .max_by_key(|(target, value)| (spy_target_score(
                    brain, rules, obs, target, *value, tick, unit.cell),
                    -squared_distance(unit.cell, target.cell)))
                .map(|(target, _)| *target))
        } else {
            // One building takes one engineer. Without this both were sent at
            // the same derrick, the first took it, and the second arrived at a
            // building that was already ours and stood there.
            let free: Vec<EnemyEntity> = eligible_engineer_targets
                .iter()
                .copied()
                // Only the buildings this engineer's click takes: an ally's
                // plant answers Repair, and a `Capturable=` wall that is not
                // `Repairable=` answers nothing at all. The list itself is the
                // type-level candidate set; the click is per engineer.
                .filter(|target| obs.can_take_building(rules, unit.entity_id, target.entity_id))
                // Respect V37's recovery window even in the legacy fallback.
                // Only the original claimant may continue an active capture.
                .filter(|target| brain.asset_ops.permits_capture(
                    unit.entity_id, target.entity_id))
                .filter(|target|brain.safety.engineer_assignment(rules,obs,unit,target.entity_id))
                .filter(|target|!brain.specialist_waypoints.iter().any(|(actor,(site,_,_,_,end))|
                    *actor!=unit.entity_id&&*site==target.entity_id&&tick<*end))
                // A visible neutral factory across an impassable cliff is not
                // an engineer mission. Evaluate the building entrance, not
                // its blocked footprint cell.
                .filter(|target| engineer_building_approachable(
                    rules,obs,ty.movement_zone,unit.cell,target))
                .filter(|target| {
                    !brain.tracked.claimed_by_other(
                        tick,
                        TrackedKind::Capture,
                        target.entity_id,
                        unit.entity_id,
                    ) && !brain.tracked.tasks.reserved(
                        JobKind::Engineer, target.entity_id, unit.entity_id)
                        && !brain.specialist_risk_after
                            .get(&(unit.entity_id, target.entity_id))
                            .is_some_and(|until| *until > tick)
                })
                .collect();
            staged_target.and_then(|id|free.iter().find(|target|target.entity_id==id).copied())
                .or_else(||brain.tracked.tasks.get(unit.entity_id)
                    .filter(|job| job.kind == JobKind::Engineer)
                    .and_then(|job| free.iter().find(|target| Some(target.entity_id) == job.target)
                        .copied()))
                // V37: an operation retains its high-value objective across
                // frames and engineers. It still passes this exact same native
                // Capture, path/guard and TaskLedger admission pipeline.
                // Clearance and capture are one operation. Once Screen is
                // reached, prefer its eligible prize over unrelated new work.
                // All visibility, safety, ownership and entrance checks above
                // still apply, and an existing engineer job keeps precedence.
                .or_else(|| brain.joint_ops.screened_prize().and_then(|prize|
                    free.iter().find(|site|site.entity_id==prize).copied()))
                .or_else(|| free.iter().filter(|site|
                    brain.tracked.capture_purchase_live(tick,site.entity_id))
                    .max_by_key(|site|(super::asset_ops::capture_priority(rules,obs,site,
                        unit.cell,brain.census.refineries<2),std::cmp::Reverse(site.entity_id)))
                    .copied())
                .or_else(||free.iter().filter(|site|obs.is_hostile(site.entity_id)
                    &&obs.object_type(rules,site.type_id).is_some_and(|ty|
                        ty.construction_yard && ty.undeploys_into.is_some()))
                    .max_by_key(|site|(super::asset_ops::capture_priority(rules,obs,site,unit.cell,false),
                        std::cmp::Reverse(site.entity_id))).copied())
                .or_else(||free.iter().filter(|site|obs.is_hostile(site.entity_id)
                    &&cell_distance(unit.cell,site.cell)<=24
                    &&obs.object_type(rules,site.type_id).is_some_and(|ty|
                        super::asset_ops::strategic_enemy_capital(rules,ty)))
                    .max_by_key(|site|(super::asset_ops::capture_priority(rules,obs,site,unit.cell,false),
                        std::cmp::Reverse(site.entity_id))).copied())
                .or_else(|| brain.asset_ops.preferred_target(
                    rules, obs, unit.entity_id, unit.cell, &free, &guards, &structures,
                    brain.joint_ops.prize(), &brain.tracked,
                ))
                .or_else(|| free.iter().filter(|site|
                    obs.object_type(rules,site.type_id).is_some_and(|ty|
                        super::asset_ops::strategic_capture_value(rules,ty)
                        || public_capture_asset(ty)))
                    .max_by_key(|site|(super::asset_ops::capture_priority(rules,obs,site,
                        unit.cell,brain.census.refineries<2),std::cmp::Reverse(site.entity_id)))
                    .copied())
                .or_else(|| engineer_preference(
                    rules, obs, &free, &hostile, &guards, &structures,
                    unit.cell, brain.census.refineries < DERRICK_WORTH_REFINERIES,
                ))
        };
        let Some(target) = chosen else {
            // A spy may have been produced *after* the dog last saw the
            // refinery. Last sighting is not authority to click an invisible
            // building: walk towards that remembered site, then ask the native
            // Capture admission once it comes into real sight again.
            if ty.engineer&&!ty.agent&&!unit.in_service()
                &&!brain.specialist_waypoint_scan_after.contains_key(&unit.entity_id){
                let id=unit.entity_id;
                brain.specialist_waypoint_scan_after.insert(id,tick.saturating_add(90));
                let risk=super::safety::CaptureRisk::read(rules,obs,id,unit.cell,&site_threats);
                let mut sites:Vec<_>=eligible_engineer_targets.iter().filter(|site|
                    brain.asset_ops.permits_capture(id,site.entity_id)
                    &&obs.can_take_building(rules,id,site.entity_id)
                    &&!brain.tracked.tasks.reserved(JobKind::Engineer,site.entity_id,id)
                    &&!brain.tracked.claimed_by_other(tick,TrackedKind::Capture,site.entity_id,id)
                    &&!brain.specialist_waypoints.iter().any(|(other,(target,_,_,_,end))|
                        *other!=id&&*target==site.entity_id&&tick<*end)
                    &&brain.specialist_risk_after.get(&(id,site.entity_id)).is_none_or(|at|tick>=*at))
                    .collect();
                let screened=brain.joint_ops.screened_prize();
                sites.sort_by_key(|site|(screened!=Some(site.entity_id),
                    std::cmp::Reverse(super::asset_ops::capture_priority(
                        rules,obs,site,unit.cell,brain.census.refineries<2)),
                    squared_distance(unit.cell,site.cell),site.entity_id));
                if let Some((target,post))=sites.into_iter().take(4).find_map(|site|
                    specialist_detour(rules,obs,unit.cell,site.entity_id,ty.movement_zone,
                        |from,to|risk.route(from,to)&&brain.safety.specialist_route(false,from,to))
                        .map(|post|(site.entity_id,post))){
                    if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                        TrackedKind::Move,None,Some(post),Goal::Move{cell:post}){
                        brain.tracked.tasks.release(id);
                        brain.specialist_waypoints.insert(id,(target,post,unit.cell,tick,tick.saturating_add(900)));
                        issued+=1;
                        log::debug!("auto play: stable_u22_engineer_detour tick={tick} actor={id} target={target} post={post:?}");
                        continue;
                    }
                }
            }
            if ty.engineer && tick<=12_000 && tick%30==0
                && !unit.in_service() && obs.destination(unit.entity_id).is_none()
                && brain.tracked.tasks.get(unit.entity_id).is_none()
                && !brain.director.under_attack_now() {
                let guns=super::safety::envelopes(rules,obs,unit.entity_id,&site_threats,true);
                let occupied:Vec<_>=brain.census.units.iter()
                    .filter(|u|u.entity_id!=unit.entity_id && u.traits.engineer && u.controllable())
                    .filter_map(|u|obs.destination(u.entity_id))
                    .collect();
                if let Some((site,post))=super::asset_ops::initial_public_post(
                    rules,obs,unit.cell,ty.movement_zone,56,|site,post|
                        !occupied.iter().any(|at|squared_distance(*at,site.cell)<=8*8)
                        && brain.safety.specialist_route(false,unit.cell,post)
                        && super::safety::safe_leg(&guns,unit.cell,post,false))
                {
                    if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                        unit.entity_id,TrackedKind::Move,None,Some(post),Goal::Move{cell:post})
                    {
                        issued+=1;
                        log::info!("auto play: v89_prior_engineer_move tick={tick} actor={} site={:?} post={post:?}",
                            unit.entity_id,site.cell);
                    }
                }
            }
            if ty.agent {
                let id=unit.entity_id;
                if !brain.specialist_waypoint_scan_after.contains_key(&id) {
                    brain.specialist_waypoint_scan_after.insert(id,tick.saturating_add(90));
                    let mut sites:Vec<_>=spy_targets.iter().filter(|(site,_)|
                        obs.spy_uniform_matches_visible_enemy(id,site.entity_id)
                        && obs.can_take_building(rules,id,site.entity_id)
                        && !brain.tracked.claimed_by_other(tick,TrackedKind::Capture,site.entity_id,id)
                        && !brain.tracked.tasks.reserved(JobKind::Spy,site.entity_id,id)
                        && brain.specialist_risk_after.get(&(id,site.entity_id))
                            .is_none_or(|end|tick>=*end)).collect();
                    sites.sort_by_key(|(site,value)|(std::cmp::Reverse(spy_target_score(
                        brain,rules,obs,site,*value,tick,unit.cell)),squared_distance(unit.cell,site.cell),site.entity_id));
                    if let Some((target,post))=sites.into_iter().take(4).find_map(|(site,_)|
                        specialist_detour(rules,obs,unit.cell,site.entity_id,ty.movement_zone,
                            |from,to|spy_leg_safe(&spy_guns,from,to,false)
                                &&brain.safety.specialist_route(true,from,to))
                            .map(|post|(site.entity_id,post))) {
                        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                            TrackedKind::Move,None,Some(post),Goal::Move{cell:post}) {
                            brain.tracked.tasks.release(id);
                            brain.specialist_waypoints.insert(id,(target,post,unit.cell,tick,tick.saturating_add(900)));
                            issued+=1;
                            log::info!("auto play: v92_spy_detour tick={tick} actor={id} target={target} post={post:?}");
                            continue;
                        }
                    }
                }
                if let Some(post) = spy_recon_post(brain, rules, obs, unit.entity_id,
                    unit.cell, ty.movement_zone) {
                    let _ = issue_tracked(
                        &mut brain.tracked, brain.trace, out, rules, obs,
                        unit.entity_id, TrackedKind::Move, None, Some(post),
                        Goal::Move { cell: post },
                    );
                }
            }
            continue;
        };
        // Capture safety applies to *new* and continuing walks alike. After
        // a dangerous walk is aborted, the next frame must not immediately
        // send the same engineer into the same tank again.
        //
        // `TrackedKind::Capture`'s window is 300 frames — the length of a walk
        // across the map. An engineer that stepped out towards a clear derrick
        // and then met a tank halfway was locked in for five seconds with
        // nothing re-reading the ground: the wishlist's "工程师开始绕远路，最后
        // 还是送死，完全不会识别威胁单位". The window is right for "do not ask
        // again", and wrong for "do not look again", so the distance test runs
        // here every frame the walk is live.
        //
        // The route test, which walks a line, runs only every
        // [`CAPTURE_RECHECK_FRAMES`]. Gating the whole check on that modulus was
        // measured and fired zero times in four matches: it is one frame in
        // thirty, so the gate was reading the clock rather than the ground.
        // Ordinary riflemen do not reveal a disguised spy. Engineers must
        // avoid every hostile rifle; spies avoid the actual detector/psychic
        // watchers only. Applying the engineer's guard list here aborted every
        // cash theft as soon as a refinery came into a normal garrison's view.
        let guns_unsafe=if ty.engineer {
            !brain.safety.specialist_route(false,unit.cell,target.cell)
                ||!super::safety::specialist_approach_safe(rules,obs,unit.entity_id,target.entity_id)
        }else if ty.agent {
            !brain.safety.specialist_route(true,unit.cell,target.cell)
                ||!spy_capture_route_safe(rules,obs,unit.entity_id,unit.cell,target.entity_id,None,&spy_guns)
        }else{
            let close=guards.iter().any(|cell|
                squared_distance(*cell,unit.cell)<=CAPTURE_CLEAR_CELLS*CAPTURE_CLEAR_CELLS);
            let crossed=tick%CAPTURE_RECHECK_FRAMES==0
                && path_crosses(&guards,unit.cell,target.cell,PATH_CLEAR_CELLS);
            close || crossed || spy_gun_crossfire(rules,obs,unit.entity_id,unit.cell,target.cell)
        };
        if guns_unsafe {
            brain.tracked.tasks.release(unit.entity_id);
            brain.safety.abandon(unit.entity_id);
            brain.specialist_risk_after.insert((unit.entity_id, target.entity_id),
                tick.saturating_add(240));
            if ty.engineer {
                brain.asset_ops.aborted(tick,unit.entity_id,target.entity_id);
                brain.tracked.hold(unit.entity_id,tick.saturating_add(90));
            }
            brain.tracked.void(unit.entity_id, TrackedKind::Capture);
            // The walk is no longer safe: it is an abort, not a
            // temporary dodge that should later restore Capture. Clear
            // its strategic primary so a bodyguard also stands down.
            brain.tracked.forget_primary(unit.entity_id);
            // Cancel an already accepted native Capture: forgetting the L4
            // intent alone does not stop a specialist walking into gunfire.
            if !out.ordered_this_frame(unit.entity_id) {
                let _ = out.want(unit.entity_id, 0, Goal::Stop);
            }
            log::debug!(
                "auto play: specialist {} drops the walk, the ground turned bad",
                unit.entity_id
            );
            continue;
        }
        // Reserve this unit only if its capture click passed the map, actor
        // and frame arbiter. A failed click is not a successful spy errand.
        if !issue_tracked(
            &mut brain.tracked, brain.trace, out, rules, obs,
            unit.entity_id, TrackedKind::Capture,
            Some(target.entity_id), Some(target.cell),
            Goal::Capture { target: target.entity_id },
        ) {
            continue;
        }
        brain.tracked.tasks.claim_requested(tick,unit.entity_id,
            if ty.agent{JobKind::Spy}else{JobKind::Engineer},
            Some(target.entity_id),Some(target.cell),unit.cell,
            Goal::Capture{target:target.entity_id});
        if !ty.agent {
            // Submitted is not ownership; V37 waits for the actual owned
            // entity observation before celebrating or investing in its tech.
            brain.capturable_last.insert(target.entity_id,target.cell);
            // Capture credit is established by the L2 receipt (or by an
            // observed native Capture), not this provisional request.
            brain.asset_ops.submitted(tick, unit.entity_id, target.entity_id);
        }
        issued += 1;
    }
}

/// The distinct early spy supervisor handles actual disguise detectors.
/// Engineering and garrison entry are reviewed by the final safety owner,
/// which has the final proposal and the actual native capture target.
pub(super) fn supervise_specialists(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    let tick = obs.tick();
    let jobs: Vec<_> = brain.tracked.tasks.entries()
        .filter(|(_,job)|job.kind==JobKind::Spy).collect();
    for (actor, job) in jobs.into_iter().take(FORCE_ORDERS_PER_FRAME) {
        let Some(unit) = brain.census.units.iter()
            .find(|unit| unit.entity_id == actor && unit.controllable()) else { continue };
        let Some(to) = job.cell else { continue };
        // Same actor-specific predicate as new infiltration and final
        // safety. A fogged prize is not evidence that the disguise failed.
        let watched=!brain.safety.specialist_route(true,unit.cell,to)
            ||job.target.is_none_or(|target|
                !spy_capture_clear(rules,obs,actor,unit.cell,target,Some(to)));
        if !watched { continue; }
        brain.safety.abandon(actor);
        brain.tracked.tasks.release(actor);
        brain.tracked.void(actor, TrackedKind::Capture);
        brain.tracked.forget_primary(actor);
        if let Some(target) = job.target {
            brain.specialist_risk_after.insert((actor, target), tick.saturating_add(240));
            brain.spy_target_retry.insert(target,tick.saturating_add(180));
            brain.spy_attempts.remove(&actor);
        }
        // Prefer a reachable nearby cell outside current visible weapons.
        // An unactionable Stop is the fallback, never a blind walk through the
        // same defence to a distant home anchor.
        let zone = obs.entity_type(rules, actor).map(|ty| ty.movement_zone);
        let visible:Vec<_>=obs.visible_enemy_entities().collect();
        let guns=super::safety::envelopes(rules,obs,actor,&visible,true);
        if !spy_leg_safe(&guns,unit.cell,to,false){
            brain.safety.remember_veto(true,unit.cell,to,&guns,tick);
        }
        let exposed=!spy_leg_safe(&guns,unit.cell,unit.cell,false);
        // Do not manufacture an eight-cell retreat merely because the prize
        // vanished into fog or a garrison filled. Stop at the safe current
        // position and let scouting/new legal assignments take over.
        let safe = exposed.then(|| [(0, -8), (8, 0), (0, 8), (-8, 0),
            (-6, -6), (6, -6), (6, 6), (-6, 6),
            (0, -12), (12, 0), (0, 12), (-12, 0)]
            .into_iter().filter_map(|(dx, dy)| {
                let x = u16::try_from(i32::from(unit.cell.0) + dx).ok()?;
                let y = u16::try_from(i32::from(unit.cell.1) + dy).ok()?;
                let cell = (x, y);
                (obs.is_cell_in_playfield(x, y) && obs.is_ground_walkable(x, y)
                    && zone.is_some_and(|zone| obs.can_reach(zone, unit.cell, cell))
                    && spy_leg_safe(&guns,unit.cell,cell,true)
                    && spy_leg_safe(&guns,cell,cell,false))
                    .then_some(cell)
            }).min_by_key(|cell| (squared_distance(unit.cell, *cell), *cell))).flatten();
        let command = safe.map_or(Goal::Stop, |cell| Goal::Move { cell });
        if out.want(actor, 0, command) {
            log::info!("auto play: {:?} {actor} aborts unsafe capture {:?}, extracts to {:?}",
                job.kind, job.target, safe);
        }
    }
}

/// Bring a long-running job back after its native Move/Capture was interrupted.
/// The task survives the tactical interruption, but reissue is bounded and
/// requires a missing destination and an observable still-valid goal.
pub(super) fn resume_specialist_jobs(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    let tick = obs.tick();
    let jobs: Vec<_> = brain.tracked.tasks.entries().collect();
    let mut resumed = 0;
    for (actor, job) in jobs {
        if resumed >= FORCE_ORDERS_PER_FRAME { break; }
        if job.kind == JobKind::Yard||brain.specialist_waypoints.contains_key(&actor)
            || out.ordered_this_frame(actor)
            || !brain.tracked.tasks.needs_retry(tick, actor, obs.destination(actor))
            || brain.tracked.live_kind(tick, actor)
                .is_some_and(|kind| kind.temporary())
        { continue; }
        let Some(unit) = brain.census.units.iter().find(|unit|
            unit.entity_id == actor && unit.controllable()) else { continue };
        // Capture uses an object navigation target, not a cell. Its native
        // destination may therefore be None for the *entire valid mission*.
        // Do not reset a living Capture mission every 75 frames; if the unit
        // truly stops, reissue even when it has reached the building door.
        if unit.in_service() {continue;}
        if matches!(job.kind,JobKind::Engineer|JobKind::Bridge|JobKind::Spy)
            &&(brain.safety.specialist_returning(actor)
                ||job.cell.is_some_and(|p|!brain.safety.specialist_route(job.kind==JobKind::Spy,unit.cell,p))){
            brain.tracked.cancel_for_safety(actor);
            brain.safety.abandon(actor);
            continue;
        }
        // A stale object destination on an idle/Stop mission must not
        // suppress a bounded retry. Actual native Capture was excluded by
        // in_service above; the same safety, target and receipt gates below
        // still decide whether this old task may resume.
        let (kind, target, goal) = match job.kind {
            JobKind::Crate => {
                let Some(cell) = job.cell else { continue };
                if !brain.crate_claims.get(&actor).is_some_and(|(at,end)|
                    *at==cell && tick<*end)
                    || (obs.is_cell_visible(cell.0,cell.1) && !obs.visible_crate_at(rules,cell))
                {continue;}
                let visible:Vec<_>=obs.visible_enemy_entities().collect();
                if !super::safety::safe_leg(&super::safety::envelopes(rules,obs,actor,&visible,true),
                    unit.cell,cell,false) {continue;}
                (TrackedKind::Move, None, Goal::Move { cell })
            }
            JobKind::Engineer | JobKind::Bridge | JobKind::Spy | JobKind::Garrison => {
                let Some(target) = job.target else { continue };
                if obs.observed_object_cell(target).is_none()
                    || (obs.is_hostile(target) && !obs.visible_enemy_contains(target)) {continue;}
                let repairing=brain.campaign_repairs.get(&target)
                    .is_some_and(|(owner,_,_)|*owner==actor);
                if job.kind==JobKind::Engineer && ((!repairing && !brain.asset_ops.permits_capture(actor,target))
                    || !obs.can_take_building(rules,actor,target)
                    || !super::safety::specialist_approach_safe(rules,obs,actor,target)) {continue;}
                if job.kind==JobKind::Bridge
                    &&(obs.visible_bridge_needs_repair(rules,target)!=Some(true)
                        ||!obs.can_take_building(rules,actor,target)
                        ||!super::safety::specialist_approach_safe(rules,obs,actor,target)){continue;}
                if job.kind==JobKind::Garrison
                    && !super::safety::garrison_approach_safe(rules,obs,actor,target) {continue;}
                if job.kind==JobKind::Spy
                    && !spy_capture_clear(rules,obs,actor,unit.cell,target,None)
                {continue;}
                (TrackedKind::Capture, Some(target), Goal::Capture { target })
            }
            JobKind::Recycle => {
                let Some(target) = job.target else { continue };
                if !obs.controlled_by_own_controller(actor)
                    || !obs.can_enter_grinder(rules, actor, target)
                { continue; }
                (TrackedKind::Enter, Some(target), Goal::Grind { target })
            }
            JobKind::Yard|JobKind::Bunker|JobKind::Counter|JobKind::Disarm=>continue,
        };
        brain.tracked.void(actor, kind);
        if issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
            actor, kind, target, job.cell, goal)
        {
            brain.tracked.tasks.claim_requested(tick,actor,job.kind,job.target,
                job.cell,unit.cell,goal);
            resumed += 1;
        }
    }
}

/// The attack was accepted on an earlier frame, before an engineer booked
/// the objective. Filtering future target choices alone does not stop that
/// existing native Attack mission. Issue one urgent Stop; the normal target
/// selectors are already prevented from acquiring this engineer's prize.
/// Final capture-prize arbitration: ordinary combat proposals must not
/// undo an engineering reservation later in the same frame.
/// Passive tech structures are not demolition targets. A passive building
/// with a genuine live attack can still be answered in self-defence, except
/// during an active capture/repair appointment. Ordinary walls are unchanged.
/// Public map technology has capture value independently of its current
/// house. Do not confuse ordinary buildable factories with tech prizes.
/// Armed defensive structures and occupiable civilian cover retain their
/// existing combat/entry policy.
pub(super) fn public_map_technology(ty:&ObjectType)->bool {
    ty.category==ObjectCategory::Building && ty.tech_level<0
        && !ty.can_be_occupied && !ty.bridge_repair_hut && !ty.wall
        && !ty.is_base_defense && !ty.build_const_eligible() && !ty.construction_yard
        && ty.factory_type().is_none() && !ty.resource_destination && !ty.refinery
        && ((ty.capturable && ty.unsellable) || ty.produce_cash_amount>0 || ty.hospital || ty.unit_repair
            || ty.radar || ty.power>0 || ty.super_weapon.is_some() || ty.super_weapon2.is_some())
}

pub(super) fn public_capture_asset(ty:&ObjectType)->bool {
    ty.capturable && public_map_technology(ty)
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v91_public_technology_is_not_an_ordinary_enemy_factory() {
    let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules() else{return;};
    assert!(public_capture_asset(rules.object("CAOILD").expect("oil derrick")));
    assert!(public_capture_asset(rules.object("CATHOSP").expect("hospital")));
    assert!(public_map_technology(rules.object("CAAIRP").expect("airport")));
    assert!(!public_capture_asset(rules.object("GAWEAP").expect("war factory")));
    assert!(!public_capture_asset(rules.object("GACNST").expect("yard")));
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v92_public_oil_fire_veto_does_not_depend_on_house_flags() {
    let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=DERRICK\n\
         [TANK]\nStrength=100\nSpeed=5\nPrimary=Gun\nArmor=none\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [DERRICK]\nStrength=500\nFoundation=2x2\nTechLevel=-1\n\
         Capturable=yes\nUnsellable=yes\nProduceCashAmount=20\n\
         [Gun]\nDamage=20\nROF=20\nRange=4\nWarhead=SA\nProjectile=Bullet\n\
         [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
         [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )).expect("public technology fixture");
    let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA436);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner=sim.interner.intern("Americans");
    let tank=sim.spawn_object("TANK","Americans",10,20,255,&rules).unwrap();
    let oil=sim.spawn_object("DERRICK","Russians",20,20,255,&rules).unwrap();
    let obs=Observation::new(&sim,owner);
    assert!(obs.is_hostile(oil));
    assert!(protected_neutral(&rules,&obs,oil));
    let at=obs.observed_object_cell(oil).expect("visible derrick");
    let mut brain=AssistBrain::new(0xA436);
    brain.rebuild_census(&rules,&obs);
    for goal in [Goal::Attack{target:oil},Goal::AttackCell{cell:(at.0+1,at.1+1)}] {
        let mut out=Outbox::default();
        out.review_push_order(crate::sim::control::intent::Order{actor:tank,goal});
        review_capture_prizes(&mut brain,&rules,&obs,&mut out);
        assert!(!out.orders.iter().any(|o|o.actor==tank && o.goal==goal));
    }
}

pub(super) fn protected_neutral(rules:&RuleSet,obs:&Observation<'_>,id:u64)->bool {
    // Keep the existing neutral protection. Enemy-owned public technology
    // also remains a capture objective; a failed engineer purchase does not
    // convert an oil derrick or hospital into a demolition objective.
    obs.observed_object_cell(id).is_some_and(|at|obs.is_cell_visible(at.0,at.1))
        && obs.entity_type(rules,id).is_some_and(|ty|
            (public_map_technology(ty) && !obs.owns_object(id))
            || (obs.visible_passive_structure(id) && !obs.is_hostile(id)
                && (ty.capturable || ty.can_be_occupied || strategic_public_asset(ty))))
}

pub(super) fn review_capture_prizes(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut protected:BTreeMap<u64,(u16,u16)>=BTreeMap::new();
    let mut direct_only=BTreeSet::new();
    let mut public_footprints=BTreeSet::new();
    for e in obs.visible_map_structures().filter(|e|!obs.owns_object(e.entity_id)) {
        let Some(ty)=obs.object_type(rules,e.type_id).filter(|ty|public_map_technology(ty))
            else{continue;};
        protected.insert(e.entity_id,e.cell);
        // An explicit attack on any cell of the footprint is a direct
        // demolition, including a scenario's 2x2 neutral oil derrick.
        for (dx,dy) in ty.foundation.cell_offsets() {
            if let (Ok(x),Ok(y))=(u16::try_from(i32::from(e.cell.0)+i32::from(dx)),
                u16::try_from(i32::from(e.cell.1)+i32::from(dy))) {
                public_footprints.insert((x,y));
            }
        }
    }
    // The enemy iterator excludes passive neutrals. Include both sources;
    // also protect a just-captured building from an obsolete native attack.
    for e in obs.neutral_structures().filter(|e|obs.is_cell_visible(e.cell.0,e.cell.1)) {
        if protected_neutral(rules,obs,e.entity_id)
            || active_capture_prize(brain,rules,obs,e)
            || brain.cover_detail.contains_key(&e.entity_id) {
            protected.insert(e.entity_id,e.cell);
        }
    }
    for e in &visible {
        if active_capture_prize(brain,rules,obs,*e)
            || protected_neutral(rules,obs,e.entity_id) {
            protected.insert(e.entity_id,e.cell);
            if obs.object_type(rules,e.type_id).is_some_and(public_capture_asset)
                && !engineer_claimed(rules,obs,&brain.census,&brain.tracked,*e)
                && !brain.tracked.capture_purchase_live(obs.tick(),e.entity_id) {
                // Direct attacks remain forbidden, but ordinary fighting
                // against its defenders must not be frozen before an
                // engineer has a real operation. Active claims keep the
                // original full collateral protection.
                direct_only.insert(e.entity_id);
            }
        }
    }
    // Same-frame Capture orders may not yet be reflected in the ledger.
    for order in &out.orders {
        if let Goal::Capture{target}=order.goal {
            if obs.entity_type(rules,order.actor).is_some_and(|ty|ty.engineer||ty.agent)
                && obs.entity_type(rules,target).is_some_and(|ty|ty.category==ObjectCategory::Building)
            {
                if let Some(cell)=obs.observed_object_cell(target) {
                    protected.insert(target,cell);
                    direct_only.remove(&target);
                }
            }
        }
    }
    let active_specialist_targets:BTreeSet<_>=brain.census.units.iter()
        .filter(|u|(u.traits.engineer||u.traits.spy) && u.controllable()
            && u.mission.known()==Some(MissionType::Capture))
        .filter_map(|u|obs.own_destination_object(u.entity_id)).collect();
    let unsafe_attack=|actor:u64,goal:Goal| {
        let (target,at)=match goal {
            Goal::Attack{target}=>{
                if obs.can_disarm_own_bomb(rules,actor,target){return false;}
                if protected.contains_key(&target) || active_specialist_targets.contains(&target)
                    || protected_neutral(rules,obs,target) {
                    return true;
                }
                // Ownership may have changed while the native attack was
                // walking. Preserve actual native healing and neutral
                // vehicle-control, not an obsolete ordinary attack.
                if obs.owns_object(target) {
                    return !super::advanced::field_heal_compatible(rules,obs,actor,target);
                }
                (Some(target),obs.observed_object_cell(target))
            },
            Goal::AttackCell{cell}=>{
                if public_footprints.contains(&cell) {return true;}
                (None,Some(cell))
            },
            _=>return false,
        };
        let Some(at)=at else{return false;};
        if !protected.iter().any(|(id,cell)|Some(*id)!=target
            && (target.is_none() || !direct_only.contains(id))
            && cell_distance(at,*cell)<=16) {return false;}
        // Direct and area shots around an engineer's prize need a separate
        // collateral check. Use actual current weapon records; don't apply
        // an IFV's possible passenger modes to the empty chassis.
        let Some(ty)=obs.entity_type(rules,actor) else{return false;};
        let spread=(0..ty.weapon_record_count()).filter_map(|slot|
            obs.observed_actor_weapon(rules,actor,slot))
            .filter_map(|w|{
                if w.never_use {return None;}
                let head=if w.spawner {
                    let family=rules.missile_spawn.family_of(ty.spawns.as_deref()?)?;
                    let missile=rules.missile_spawn.params(family);
                    if missile.damage<=0 {return None;}
                    rules.warhead(&missile.warhead)?
                }else{
                    if w.damage<=0 {return None;}
                    rules.warhead(w.warhead.as_deref()?)?
                };
                Some(head.cell_spread_f64.ceil().clamp(0.0,16.0) as i32)
            }).max().unwrap_or(0);
        // Do not prevent all defence near a neutral. Only stop a proposed
        // splash whose estimated impact overlaps protected property.
        protected.iter().any(|(id,cell)|Some(*id)!=target
            && (target.is_none() || !direct_only.contains(id))
            && cell_distance(at,*cell)<=spread
            && (spread>0 || target.is_none()))
    };
    let mut blocked=BTreeSet::new();
    out.review_retain_orders(|order|{
        if obs.owned_by_hand(order.actor) || !unsafe_attack(order.actor,order.goal) {return true;}
        blocked.insert(order.actor);false
    });
    // V63 only revisited actors whose *new* order was vetoed. An old native
    // Attack can otherwise continue to destroy the building for minutes.
    let mut ordered:BTreeSet<_>=out.orders.iter().map(|o|o.actor).collect();
    for u in &brain.census.units {
        let id=u.entity_id;
        if !u.controllable() || u.in_service() || !u.traits.combat {continue;}
        if !ordered.contains(&id)
            && obs.attack_target(id).is_some_and(|target|unsafe_attack(id,Goal::Attack{target})) {
            blocked.insert(id);
            ordered.insert(id);
            out.review_push_order(crate::sim::control::intent::Order{actor:id,goal:Goal::Stop});
        }
    }
    if !blocked.is_empty() && obs.tick()%600==0 {
        log::info!("auto play: rc12_prize_coordination tick={} joint_prize={:?} protected={} vetoed_attackers={}",
            obs.tick(),brain.joint_ops.prize(),protected.len(),blocked.len());
    }
    for id in blocked {
        brain.tracked.void(id,TrackedKind::Attack);
        brain.tracked.void(id,TrackedKind::Engage);
        brain.tracked.forget_primary(id);
        log::debug!("auto play: v64_capture_fire_veto tick={} actor={id}",obs.tick());
    }
}

/// Native DetectDisguise, an actual parasite weapon, or live psychic
/// control. Do not equate "scout" or "mobile" with recognition.
pub(super) fn spy_watcher_reach(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->i32 {
    let Some(ty)=obs.entity_type(rules,actor) else{return 0;};
    if ty.category==ObjectCategory::Building
        && !obs.visible_enemy_building_operational(rules,actor) {return 0;}
    // NeverUse scanners and an ordinary gun's range do not enlarge a
    // fixed building's real disguise-detection field. Mobile dog/parasite
    // attacks are still immediate hazards even with DetectDisguiseRange=0.
    let detector=if ty.detect_disguise {i32::from(ty.detect_disguise_range)}else{0};
    let bite=(0..ty.weapon_record_count()).filter_map(|slot|
        obs.observed_actor_weapon(rules,actor,slot))
        .filter(|w|!w.never_use && w.range_leptons>=0)
        .filter(|w|w.warhead.as_deref().and_then(|name|rules.warhead(name))
            .is_some_and(|head|head.parasite))
        .map(super::siege_counter::max_range_cells).max().unwrap_or(0);
    let control=super::tactics::actor_control_reach(rules,obs,actor).unwrap_or(0);
    let reach=detector.max(bite).max(control);
    if reach>0 {reach+1}else{0}
}

fn spy_ordinary_reach(disguised:bool,aimed:bool,reach:i32)->i32 {
    if disguised && !aimed {0}else{reach.max(0)}
}

/// The native disguise query includes the observer's house and its current
/// detector fog. An actual locked target stays dangerous even if the
/// uniform has just changed. No other ordinary gun becomes a watcher.
pub(super) fn spy_threat_reach(rules:&RuleSet,obs:&Observation<'_>,spy:u64,
    enemy:u64)->i32 {
    let Some(ty)=obs.entity_type(rules,enemy) else{return 0;};
    if ty.category==ObjectCategory::Building && !obs.visible_enemy_building_operational(rules,enemy) {
        return 0;
    }
    let watcher=spy_watcher_reach(rules,obs,enemy);
    let ordinary=super::tactics::effective_reach_against(rules,obs,enemy,spy);
    let aimed=obs.attack_target(enemy)==Some(spy);
    let uniform=obs.spy_uniform_matches_visible_enemy(spy,enemy);
    // A native dog with DetectDisguise=yes and a genuine anti-infantry
    // weapon remains dangerous even though its authored detector radius=0.
    let hunter=if ty.detect_disguise && ty.category!=ObjectCategory::Building {
        if ordinary>0 {ordinary+1}else{0}
    }else{0};
    // If a sensor actually exposes the spy HERE, nearby ordinary fire is
    // real. Do not project that temporary exposure onto all distant guns.
    let exposed_here=uniform && ordinary>0
        && obs.observed_object_cell(spy).zip(obs.observed_object_cell(enemy))
            .is_some_and(|(from,at)|squared_distance(from,at)<=(ordinary+1).pow(2))
        && !obs.disguised_to_visible_enemy(spy,enemy);
    let ordinary=spy_ordinary_reach(uniform,aimed || exposed_here,ordinary);
    watcher.max(hunter).max(if ordinary>0 {ordinary+1}else{0})
}

/// Does the straight-line approach to an enemy spy target cross an active
/// hostile weapon's envelope? Used only when the real per-observer disguise
/// query is false; an actually masked spy can walk past ordinary guns but
/// still avoids the separate detector/parasite/psychic watcher set.
pub(super) fn spy_leg_safe(guns:&[super::safety::Envelope],from:(u16,u16),
    to:(u16,u16),escape:bool)->bool {
    guns.iter().all(|g|{
        if !super::safety::crosses_mobile_range(from,to,g.at,g.reach){return true;}
        let x=i64::from(from.0)-i64::from(g.at.0);
        let y=i64::from(from.1)-i64::from(g.at.1);
        let dx=i64::from(to.0)-i64::from(from.0);
        let dy=i64::from(to.1)-i64::from(from.1);
        let reach=i64::from(g.reach);
        escape && (dx!=0 || dy!=0) && x*x+y*y<=reach*reach
            && x*dx+y*dy>=0
            && (x+dx)*(x+dx)+(y+dy)*(y+dy)>x*x+y*y
    })
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn v92_spy_circle_does_not_make_square_corners_lethal() {
    let guns=[super::safety::Envelope{at:(20,20),reach:5}];
    assert!(spy_leg_safe(&guns,(24,24),(26,24),false));
    assert!(!spy_leg_safe(&guns,(15,20),(25,20),false));
    assert!(spy_leg_safe(&guns,(23,20),(28,20),true));
    assert!(!spy_leg_safe(&guns,(23,20),(16,20),true));
}

fn spy_gun_crossfire(
    rules: &RuleSet, obs: &Observation<'_>, spy: u64,
    from: (u16, u16), to: (u16, u16),
) -> bool {
    spy_gun_crossfire_except(rules, obs, spy, from, to, None)
}

/// The soldier used as a disguise specimen is an unavoidable close-range
/// encounter, not *by itself* proof that no specimen is approachable. Other
/// currently visible hostile fire still blocks the attempted disguise.
fn spy_gun_crossfire_except(
    rules: &RuleSet, obs: &Observation<'_>, spy: u64,
    from: (u16, u16), to: (u16, u16), spared: Option<u64>,
) -> bool {
    let visible:Vec<_>=obs.visible_enemy_entities()
        .filter(|e|Some(e.entity_id)!=spared).collect();
    let guns=super::safety::envelopes(rules,obs,spy,&visible,true);
    !spy_leg_safe(&guns,from,to,false)
}

/// A fogged spy target is an old sighting, *not* an entity we may click.
/// Stage a spy several cells short of its last seen building, so the ordinary
/// visibility-gated Capture logic gets another chance. The fog may still be
/// stale: never issue an object-target command here.
pub(super) fn spy_capture_route_safe(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    from:(u16,u16),target:u64,remembered:Option<(u16,u16)>,
    guns:&[super::safety::Envelope])->bool {
    let Some(ty)=obs.entity_type(rules,actor) else{return false;};
    if obs.observed_object_cell(target).is_none() {
        // Only a continuing native Capture may use its own remembered
        // coordinate. Never click a hidden building as a new target.
        return remembered.is_some_and(|at|!obs.is_cell_visible(at.0,at.1)
            && spy_leg_safe(guns,from,at,false));
    }
    if !obs.is_hostile(target) || !obs.can_take_building(rules,actor,target) {return false;}
    building_perimeter(rules,obs,target).into_iter().any(|at|
        obs.can_reach(ty.movement_zone,from,at) && spy_leg_safe(guns,from,at,false))
}

fn spy_capture_clear(rules:&RuleSet,obs:&Observation<'_>,actor:u64,from:(u16,u16),
    target:u64,remembered:Option<(u16,u16)>)->bool {
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let guns=super::safety::envelopes(rules,obs,actor,&visible,true);
    spy_capture_route_safe(rules,obs,actor,from,target,remembered,&guns)
}

fn specialist_detour(rules:&RuleSet,obs:&Observation<'_>,from:(u16,u16),
    target:u64,zone:MovementZone,leg:impl Fn((u16,u16),(u16,u16))->bool)->Option<(u16,u16)> {
    let entrances=building_perimeter(rules,obs,target);
    let target_cell=obs.observed_object_cell(target)?;
    if entrances.is_empty()||!leg(from,from){return None;}
    let mut best=None;
    for ring in [6i32,10,14,18] {
        for (dx,dy) in [(ring,0),(-ring,0),(0,ring),(0,-ring),
            (ring,ring),(ring,-ring),(-ring,ring),(-ring,-ring)] {
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(from.0)+dx),
                u16::try_from(i32::from(from.1)+dy)) else{continue;};
            let post=(x,y);
            if !obs.is_cell_in_playfield(x,y) || !obs.is_cell_revealed(x,y)
                || !obs.is_ground_walkable(x,y) || !obs.can_reach(zone,from,post)
                ||!leg(from,post)||!leg(post,target_cell){continue;}
            for &entry in &entrances {
                if !obs.can_reach(zone,post,entry)||!leg(post,entry){continue;}
                let distance=cell_distance(from,post)+cell_distance(post,entry);
                let direct=cell_distance(from,entry);
                if distance>direct.saturating_add(28) {continue;}
                let score=(distance,cell_distance(post,entry),post);
                if best.is_none_or(|old|score<old){best=Some(score);}
            }
        }
    }
    best.map(|(_,_,post)|post)
}

fn spy_recon_post(
    brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,actor:u64,
    from: (u16, u16), zone: MovementZone,
) -> Option<(u16, u16)> {
    let sites: Vec<(u16, u16)> = brain.spy_sites.keys().copied()
        .filter(|cell| !obs.is_cell_visible(cell.0, cell.1)).collect();
    sites.into_iter().flat_map(|site| {
        // A nearby approach avoids blindly walking to the building's centre.
        [(5,0), (-5,0), (0,5), (0,-5)].into_iter().filter_map(move |(dx,dy)| {
            let x = u16::try_from(i32::from(site.0) + dx).ok()?;
            let y = u16::try_from(i32::from(site.1) + dy).ok()?;
            Some((x,y))
        })
    })
    .filter(|cell| obs.is_cell_in_playfield(cell.0, cell.1)
        && obs.is_ground_walkable(cell.0, cell.1)
        && (!obs.has_zone_grid() || obs.can_reach(zone, from, *cell)))
    .filter(|cell|brain.safety.specialist_route(true,from,*cell))
    .filter(|cell|!spy_gun_crossfire(rules,obs,actor,from,*cell))
    .min_by_key(|cell| (squared_distance(from, *cell), *cell))
}

/// A valid explosive order can become unsafe while its carrier walks: our
/// own infantry may move into the blast ring, the target may change owners,
/// or the building may be destroyed before the bomb arrives. Cancel that
/// *existing* native Attack rather than merely refusing to issue a new one.
/// A Stop is safety supervision, not evidence that detonation was avoided.
pub(super) fn supervise_hazardous_attacks(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let visible: std::collections::BTreeSet<u64> = obs.visible_enemy_entities()
        .map(|enemy| enemy.entity_id).collect();
    let mut cancelled = 0usize;
    for unit in &brain.census.units {
        if cancelled >= 4 { break; }
        if !unit.controllable() || ordered_this_frame(out,unit.entity_id) { continue; }
        if !matches!(super::doctrine::actor_duty(rules,obs,unit.entity_id),
            Some(super::doctrine::Duty::Disposable | super::doctrine::Duty::BombPlanter))
        { continue; }
        let Some(target) = obs.attack_target(unit.entity_id) else { continue; };
        if visible.contains(&target) && obs.is_hostile(target)
            && super::doctrine::target_ok(rules,obs,unit.entity_id,target)
        { continue; }
        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            unit.entity_id,TrackedKind::Avoid,None,None,Goal::Stop)
        { cancelled += 1; }
    }
}

/// Spend a unit whose weapon spends it on something worth more than it costs.
///
/// The wishlist's "恐怖分子，自爆卡车，疯狂伊万，辐射工兵…有特殊攻击能力且存在
/// 误伤". A `Suicide=yes` primary is not a rifle with a shorter range: firing it
/// removes the unit, so the ordinary rules are all wrong for it — it does not
/// advance with the fist, it does not trade at a third of a health bar, and it
/// does not kite out of a shell, because there is nothing left to save.
///
/// Two things make the errand worth running at all:
///
/// * **Worth.** The blast has to be aimed at something dearer than the body.
///   Measured against `points`, the same currency the census weighs both sides
///   in, so a bomb truck sent at a construction yard is a trade and one sent at
///   a wall is not.
/// * **Splash.** `DemobombWH CellSpread=8` does not read the owner list. A
///   target with the house's own units inside the blast radius is not a target:
///   the wishlist's "误伤", and the reason the second half of this step looks at
///   where the blast would land rather than only at what it would hit.
pub(super) fn suicide_errand(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let mut issued = 0;
    for unit in &brain.census.units {
        if issued >= 3 { break; }
        if !unit.traits.suicide || !unit.controllable() || unit.in_service()
            || ordered_this_frame(out,unit.entity_id) { continue; }
        if obs.attack_target(unit.entity_id).is_some_and(|target|
            obs.visible_enemy_contains(target)&&super::doctrine::target_ok(rules,obs,unit.entity_id,target)
            &&obs.can_engage(rules,unit.entity_id,target)){continue;}
        let targets=obs.visible_enemies_in_box(unit.cell,30);
        let chosen = targets.iter().filter(|enemy|
            super::doctrine::target_ok(rules,obs,unit.entity_id,enemy.entity_id)
                && obs.can_engage(rules,unit.entity_id,enemy.entity_id)
                && super::advance::cell_distance(unit.cell,enemy.cell) <= 30)
            .min_by_key(|enemy| (
                squared_distance(unit.cell,enemy.cell),
                std::cmp::Reverse(obs.entity_type(rules,enemy.entity_id)
                    .map_or(0,|ty|ty.cost)),enemy.entity_id));
        let Some(target) = chosen else { continue; };
        // Native Attack retains one explicit victim while walking into firing
        // range. AttackMove would autonomously select an unsafe target on the
        // way, and its blast may take our own squad with it.
        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            unit.entity_id,TrackedKind::Attack,Some(target.entity_id),Some(target.cell),
            Goal::Attack { target: target.entity_id }) { issued += 1; }
    }
}

/// A Crazy-Ivan-type weapon attaches a delayed bomb, rather than performing a
/// normal rifle attack. Never let general-purpose micro or guard march this
/// specialist into friendly troops. Require a currently visible, valuable
/// target with a safety margin around the eventual bomb site; move only via
/// the engine's explicit targeted Attack, not an autonomous AttackMove.
pub(super) fn bomb_errand(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let mut issued = 0;
    for unit in &brain.census.units {
        if issued >= 2 { break; }
        if !unit.controllable() || unit.in_service()
            || ordered_this_frame(out,unit.entity_id)
            || super::doctrine::actor_duty(rules,obs,unit.entity_id)
                != Some(super::doctrine::Duty::BombPlanter)
        { continue; }
        if obs.attack_target(unit.entity_id).is_some_and(|target|
            obs.visible_enemy_contains(target)&&super::doctrine::target_ok(rules,obs,unit.entity_id,target)
            &&obs.can_engage(rules,unit.entity_id,target)){continue;}
        let targets=obs.visible_enemies_in_box(unit.cell,12);
        let chosen = targets.iter().filter(|enemy|
            super::advance::cell_distance(unit.cell,enemy.cell) <= 12
                && super::doctrine::target_ok(rules,obs,unit.entity_id,enemy.entity_id)
                && obs.can_engage(rules,unit.entity_id,enemy.entity_id)
                && !super::tactics::unsafe_post(rules,obs,unit.entity_id,enemy.cell))
            .min_by_key(|enemy| (squared_distance(unit.cell,enemy.cell),enemy.entity_id));
        if let Some(target) = chosen
            && issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                unit.entity_id,TrackedKind::Attack,Some(target.entity_id),Some(target.cell),
                Goal::Attack { target: target.entity_id })
        { issued += 1; }
    }
}

/// Pack a captured yard and drive it home.
///
/// The wishlist's "占领敌方建造场以后，若敌方建造场可以打包回MCV并安全撤离，应当
/// 打包撤离到己方基地". A captured yard stands where the enemy built it, which is
/// by definition not where this house's base is: it is a second yard the enemy
/// can shell at leisure, and it cannot be sold (its type is `BuildConst=`
/// eligible, so [`sell_hard_to_hold`] refuses it by name).
///
/// Three things have to hold before the pack is worth the trip:
///
/// * **The house keeps a yard.** Packing the last one is how a base packs itself
///   up under fire — the wishlist's "主基地车会收缩".
/// * **The receiver allows it.** `can_repack_yard` is the deploy-facing gate, not
///   a rule restated here; it is what refuses a mind-controlled yard and an
///   option that turns the deploy button off.
/// * **It is not already home.** A yard inside the base's own ring is a second
///   yard doing its job; packing it to move it a few cells is a churn.
pub(super) fn pack_captured_yard(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    super::asset_recovery::pack(brain,rules,obs,out);
}

/// Packing is an emergency salvage action, not ordinary exploration.
/// A single passing scout is not a reason to uproot a forward base; we
/// require both material damage and more than one visible attacker.
pub(super) fn should_pack_captured_yard(health_permille: u16, attackers: usize) -> bool {
    (health_permille <= 750 && attackers >= 2)
        || (health_permille <= 400 && attackers >= 1)
}

/// A damaged bridge is a repair objective, not a capturable asset. Shared
/// demand for production/dispatch. Prioritize a local operation over a remote
/// speculative bridge; the native hut query is the only repair authority.
pub(super) fn bridge_objectives(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)
    ->Vec<(u64,(u16,u16),i32)> {
    let fronts=super::advance::ordinary::front_targets(brain,obs);
    let mut result:Vec<_>=obs.visible_damaged_bridges(rules).filter_map(|site|{
        let id=site.building_id;
        if brain.tracked.tasks.pending_at(JobKind::Bridge,id)>0
            ||brain.census.units.iter().any(|u|u.traits.engineer
                &&super::safety::native_capture_target(obs,u)==Some(id)){return None;}
        let front=fronts.iter()
            .map(|(_,at)|super::advance::cell_distance(*at,site.cell)).min();
        let near=brain.census.near_controllable_combat(site.cell,24);
        let home=within(home_cells(brain),site.cell,36);
        let score=if front.is_some_and(|d|d<=24){3}
            else if near{2}else if home{1}else{return None;};
        Some((id,site.cell,score))
    }).collect();
    result.sort_by_key(|(id,_,score)|(std::cmp::Reverse(*score),*id));
    result
}

/// Native disarm click with one engineer reservation per observed bomb.
/// An engineer in a native repair/capture/transport mission is not stolen.
pub(super) fn disarm_bombs(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox){
    let now=obs.tick();
    if now%5!=0{return;}
    let bombs:Vec<_>=obs.own_visible_bomb_carriers().collect();
    if bombs.is_empty(){return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut issued=0;
    for target in bombs{
        let Some(cell)=obs.observed_object_cell(target)else{continue;};
        let claimed=brain.tracked.tasks.entries().find(|(_,j)|
            j.kind==JobKind::Disarm&&j.target==Some(target)).map(|(actor,_)|actor);
        if claimed.is_some_and(|actor|obs.attack_target(actor)==Some(target)
            &&obs.can_disarm_own_bomb(rules,actor,target)){continue;}
        let candidate=brain.census.units.iter().filter(|u|
            u.traits.engineer&&u.controllable()&&!u.in_service()
            &&!out.ordered_this_frame(u.entity_id)
            &&!brain.safety.reserved(rules,obs,u)&&!brain.tracked.held(now,u.entity_id)
            &&!brain.specialist_shuttles.values().any(|t|t.has_passenger(u.entity_id))
            &&brain.tracked.tasks.get(u.entity_id).is_none_or(|j|
                j.kind==JobKind::Disarm&&j.target==Some(target))
            &&claimed.is_none_or(|id|id==u.entity_id)
            &&super::safety::native_capture_target(obs,u).is_none()
            &&brain.specialist_risk_after.get(&(u.entity_id,target)).is_none_or(|end|now>=*end)
            &&obs.can_disarm_own_bomb(rules,u.entity_id,target)
            &&(obs.engage(rules,u.entity_id,target)==crate::sim::control::observation::Engage::Ready
                ||obs.entity_type(rules,u.entity_id).is_some_and(|ty|
                    if obs.entity_type(rules,target).is_some_and(|t|t.category==ObjectCategory::Building){
                        building_perimeter_reachable(rules,obs,ty.movement_zone,u.cell,target)
                    }else{reachable(rules,obs,u.entity_id,cell)}))
            &&super::safety::capture_leg_safe(rules,obs,u.entity_id,u.cell,cell,&visible))
            .min_by_key(|u|(obs.engage(rules,u.entity_id,target)!=crate::sim::control::observation::Engage::Ready,
                squared_distance(u.cell,cell),u.entity_id)).copied();
        let Some(u)=candidate else{continue;};
        let id=u.entity_id;
        if obs.attack_target(id)==Some(target){
            if claimed.is_none(){brain.tracked.tasks.claim(now,id,JobKind::Disarm,Some(target),Some(cell),u.cell);}
            continue;
        }
        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
            TrackedKind::Attack,Some(target),Some(cell),Goal::Attack{target}){
            if claimed.is_none(){
                brain.tracked.tasks.claim_requested(now,id,JobKind::Disarm,Some(target),
                    Some(cell),u.cell,Goal::Attack{target});
                log::info!("auto play: stable_u16_disarm_claim tick={now} actor={id} target={target}");
            }
            issued+=1;
            if issued>=3{break;}
        }
    }
}

pub(super) fn bridges(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    let tick=obs.tick();
    if tick%15!=0||!brain.census.units.iter().any(|u|u.traits.engineer){return;}
    let huts=bridge_objectives(brain,rules,obs);
    if huts.is_empty(){return;}
    let mut candidates:Vec<_>=brain.census.units.iter().copied().filter(|u|
        u.traits.engineer&&u.controllable()&&!u.in_service()
        &&!out.ordered_this_frame(u.entity_id)&&!brain.tracked.held(tick,u.entity_id)
        &&brain.tracked.tasks.get(u.entity_id).is_none()
        &&!brain.safety.reserved(rules,obs,u)
        &&!brain.specialist_waypoints.contains_key(&u.entity_id)
        &&super::safety::native_capture_target(obs,u).is_none()
        &&!brain.specialist_shuttles.values().any(|t|t.has_passenger(u.entity_id))
        &&!brain.campaign_repairs.values().any(|(id,_,_)|*id==u.entity_id)).collect();
    for (target,cell,priority) in huts {
        candidates.sort_by_key(|u|(squared_distance(u.cell,cell),u.entity_id));
        for u in &candidates {
            let id=u.entity_id;
            if out.ordered_this_frame(id)||brain.tracked.tasks.get(id).is_some()
                ||brain.specialist_risk_after.get(&(id,target)).is_some_and(|end|tick<*end)
                ||!brain.safety.engineer_assignment(rules,obs,u,target){continue;}
            if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Capture,Some(target),Some(cell),Goal::Capture{target}){
                brain.tracked.tasks.claim_requested(tick,id,JobKind::Bridge,Some(target),
                    Some(cell),u.cell,Goal::Capture{target});
                log::info!("auto play: stable_u16_bridge_claim tick={tick} actor={id} hut={target} priority={priority}");
                // Preserve the ordinary per-frame budget; next review
                // can assign another distinct repair, not another engineer.
                return;
            }
        }
    }
}

/// Dense, *previously discovered* mineral fields are worth a forward
/// foothold even when no soldier has marched beside their central buildings.
/// Count ore once into 8-cell buckets, then evaluate each garrison with only
/// nine lookups: a giant procedural map cannot afford to scan every ore cell
/// for every building on every brain tick.
fn ore_garrison_buckets(
    known: &std::collections::BTreeMap<(u16, u16), u8>,
) -> std::collections::BTreeMap<(u16, u16), usize> {
    let mut buckets = std::collections::BTreeMap::new();
    for &(x, y) in known.keys() {
        *buckets.entry((x / 8, y / 8)).or_insert(0) += 1;
    }
    buckets
}

fn ore_garrison_score(
    buckets: &std::collections::BTreeMap<(u16, u16), usize>,
    cell: (u16, u16),
) -> usize {
    let (cx, cy) = (i32::from(cell.0 / 8), i32::from(cell.1 / 8));
    (-1..=1).flat_map(|dx| (-1..=1).filter_map(move |dy| {
        let (Ok(x), Ok(y)) = (u16::try_from(cx + dx), u16::try_from(cy + dy))
            else { return None; };
        buckets.get(&(x, y)).copied()
    })).sum()
}

/// At least a meaningful ore cluster, not a single isolated tile.
const ORE_GARRISON_MIN_CELLS: usize = 10;
const ORE_GARRISON_REACH_CELLS: i32 = 40;
/// Front-line cover is a deliberate objective, not merely a house a soldier
/// happened to walk past on a Move mission.
const FRONT_GARRISON_REACH_CELLS: i32 = 32;
/// Surplus occupiers can establish map-wide outposts without stripping the
/// mobile home screen. Only currently observed, reachable buildings qualify.
const MAP_GARRISON_REACH_CELLS: i32 = 28;
/// Reserve the opening's occupiers for forward mineral chokes and discovered
/// enemy approaches. Filling ten home buildings before scouting a rich seam
/// permanently strands the only riflemen that could contest it.
const HOME_GARRISON_OPENING_CAP: usize = 3;

/// A base needs mobile defenders during the opening, not permanent
/// infantry sunk into harmless adjacent houses. A peaceful home exclusion
/// is an admission rule: no ore/asset score can override it.

/// Count actual known mineral cells that the occupying gun can cover.
/// The cached raw ore ledger is visibility-filtered when it is updated.
/// Count density as a secondary value; no query of hidden ore or owner.
fn ore_fire_cover(known:&BTreeMap<(u16,u16),u8>,cell:(u16,u16),reach:i32)->(usize,usize) {
    let reach=reach.clamp(0,16);
    if reach==0 {return (0,0);}
    let r=reach as u16;
    known.range((cell.0.saturating_sub(r),0)..=(cell.0.saturating_add(r),u16::MAX))
        .filter(|(at,_)|squared_distance(**at,cell)<=reach*reach)
        .fold((0usize,0usize),|(count,stock),(_,stage)|
            (count+1,stock.saturating_add(usize::from(*stage)+1)))
}

pub(super) fn occupier_range(rules:&RuleSet,ty:&ObjectType)->i32 {
    ty.occupy_weapon.as_deref().and_then(|name|rules.weapon(name))
        .filter(|w|!w.never_use && w.damage>0
            && rules.weapon_projectile(w).is_some_and(|p|p.ag))
        .map_or(0,|w|super::siege_counter::max_range_cells(w).clamp(0,16))
}

pub(super) fn occupier_covers(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,
    cell:(u16,u16),visible:&[EnemyEntity])->bool {
    occupier_covers_with_margin(rules,obs,ty,cell,visible,0)
}

fn occupier_covers_with_margin(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,
    cell:(u16,u16),visible:&[EnemyEntity],margin:i32)->bool {
    occupier_contacts(rules,obs,ty,cell,visible,margin)>0
}

fn occupier_contacts(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,
    cell:(u16,u16),visible:&[EnemyEntity],margin:i32)->usize {
    let Some(w)=ty.occupy_weapon.as_deref().and_then(|name|rules.weapon(name))
        else{return 0;};
    let reach=occupier_range(rules,ty);
    if reach<=0 {return 0;}
    let reach=reach.saturating_add(margin.clamp(0,3));
    visible.iter().filter(|e|squared_distance(e.cell,cell)<=reach*reach
        && !obs.visible_enemy_invulnerable(e.entity_id)
        && obs.naval_contact_visible(e.entity_id)
        && obs.object_type(rules,e.type_id).is_some_and(|target|
            target.category!=ObjectCategory::Aircraft && !target.jumpjet
                && !target.balloon_hover
                && super::siege_counter::effective_ground_warhead(rules,ty,w,target))).count()
}

/// Preserve mobile responses and actors already committed to an ordinary
/// operation. This is an allocation floor, not a limit on installed seats.
pub(super) fn defence_mobile_reserve(brain:&AssistBrain,mobile:usize,contacts:usize)->usize {
    let committed=brain.census.units.iter().filter(|u|
        matches!(u.slot,super::census::Slot::Infantry|super::census::Slot::Vehicle)
        && brain.census.available(u)
        && super::advance::ordinary::assigned_target(brain,u.entity_id).is_some()).count();
    let response=if brain.director.under_attack_now(){contacts.div_ceil(2).max(2)}
        else{2};
    mobile.min(committed.div_ceil(2).max(response).max(mobile.div_ceil(4)))
}

/// A local fight may benefit from stationary fire even when the global
/// mobile reserve has not been met. This is additional *local* seat demand,
/// not a second global population quota.
fn garrison_mobile_budget(mobile:usize,reserve:usize,contacts:usize)->usize{
    mobile.saturating_sub(reserve).max(mobile.min(contacts.saturating_mul(2)))
}

fn local_cover_trade(mobile:usize,reserve:usize,contacts:usize,nearby:bool,
    occupied_reach:i32,mobile_reach:i32)->bool{
    mobile>reserve||(mobile>0&&nearby&&contacts>0
        &&occupied_reach>0&&occupied_reach>=mobile_reach)
}

/// Actual local role demand, native seats and current mobile strength.
/// One protected asset / mineral lane establishes a post; compatible
/// enemies raise demand instead of a fixed 2/4/6/8-person ceiling.
fn regional_seat_demand(contacts:usize,ore_cells:usize,asset:bool,
    approach:bool,mobile:usize,capacity:usize)->usize {
    let screen=usize::from(asset)+usize::from(ore_cells>=4)+usize::from(approach);
    let ore=if ore_cells>=4{ore_cells.div_ceil(8)}else{0};
    let demand=contacts.saturating_mul(2).saturating_add(screen).saturating_add(ore);
    demand.min(capacity).min(mobile)
}

fn quiet_billet_rank(asset:bool,assigned:usize,distance:i32)->(bool,i32,usize){
    // Preserve actual combat/ore ranking outside this quiet-home tier.
    // Prefer a post which covers real infrastructure, then a shorter walk;
    // avoid over-filling otherwise equivalent quiet posts.
    (!asset,distance,assigned)
}

fn garrison_priority(enemy_front: bool, ore: usize, forward: bool) -> u8 {
    if enemy_front { 0 }
    else if ore >= ORE_GARRISON_MIN_CELLS { 1 }
    else if forward { 2 }
    else { 3 }
}

/// A Capture click targets the building's *occupied* cell. Zone connectivity
/// at that coordinate often reports false even when an infantryman can reach
/// the entrance. Require reachable, walkable ground adjacent to the footprint
/// instead, including larger MOD foundations. This only rejects impossible
/// walks; the native Capture action still decides final admission.
pub(super) fn building_approachable(
    obs: &Observation<'_>, zone: MovementZone,
    from: (u16, u16), building: (u16, u16),
) -> bool {
    if !obs.has_zone_grid() { return true; }
    (1..=4).any(|ring: i32| {
        (-ring..=ring).any(|dy| (-ring..=ring).any(|dx| {
            if dx.abs().max(dy.abs()) != ring { return false; }
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(building.0) + dx),
                u16::try_from(i32::from(building.1) + dy),
            ) else { return false; };
            obs.is_cell_in_playfield(x, y) && obs.is_ground_walkable(x, y)
                && obs.can_reach(zone, from, (x, y))
        }))
    })
}

/// Native footprint perimeter, rather than an arbitrary radius across a
/// river. If the zone map is missing, do not invent a remote route.
pub(super) fn building_perimeter_reachable(rules:&RuleSet,obs:&Observation<'_>,
    zone:MovementZone,from:(u16,u16),target:u64)->bool {
    if zone==MovementZone::Fly {return true;}
    if !obs.has_zone_grid() {return false;}
    obs.building_perimeter_rows(rules,target).as_slice().iter().copied()
        .any(|cell|obs.can_reach(zone,from,cell))
}

pub(super) fn building_perimeter(rules:&RuleSet,obs:&Observation<'_>,
    target:u64)->Vec<(u16,u16)> {
    obs.building_perimeter_rows(rules,target).into_vec()
}

pub(super) fn engineer_building_approachable(rules:&RuleSet,obs:&Observation<'_>,
    zone:MovementZone,from:(u16,u16),site:&EnemyEntity)->bool {
    // Use the actual building footprint in both modes. Do not mistake
    // a cell on the opposite side of a cliff for a legal entrance.
    building_perimeter_reachable(rules,obs,zone,from,site.entity_id)
}

/// Preparing one engineer is distinct from authorizing its Capture walk.
/// Require a safe producer-side exit and a connected visible objective.
/// The subsequent capture must still pass the actual specialist risk gate.
/// This grants no target reservation, no ceasefire and no movement order.
pub(super) fn engineer_preparation_route(rules:&RuleSet,obs:&Observation<'_>,
    engineer:&ObjectType,site:&EnemyEntity,visible:&[EnemyEntity])->bool {
    if !obs.is_cell_visible(site.cell.0,site.cell.1) {return false;}
    let Some(producer)=obs.current_producer(rules,engineer) else {return false;};
    building_perimeter(rules,obs,producer).into_iter().any(|from|
        building_perimeter_reachable(rules,obs,engineer.movement_zone,from,site.entity_id)
        && super::site_risk::prospective_ground_leg(rules,obs,engineer,visible,from,from))
}

/// An engineer purchase for immediate capture requires a safe reachable
/// producer-side approach all the way to the actual objective.
pub(super) fn engineer_recruitment_route(rules:&RuleSet,obs:&Observation<'_>,
    engineer:&ObjectType,site:&EnemyEntity,visible:&[EnemyEntity])->bool {
    if !obs.is_cell_visible(site.cell.0,site.cell.1) {return false;}
    let Some(producer)=obs.current_producer(rules,engineer) else {return false;};
    building_perimeter(rules,obs,producer).into_iter().any(|from|
        building_perimeter_reachable(rules,obs,engineer.movement_zone,from,site.entity_id)
        && super::site_risk::prospective_ground_leg(rules,obs,engineer,visible,from,site.cell))
}

fn valuable_cover(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    cell:(u16,u16),visible:&[EnemyEntity])->bool {
    within(home_cells(brain),cell,12)
        || ore_garrison_score(&ore_garrison_buckets(&brain.ore_known),cell)>=ORE_GARRISON_MIN_CELLS
        || obs.own_entities().any(|e|squared_distance(e.cell,cell)<=10*10
            && obs.object_type(rules,e.type_id).is_some_and(strategic_public_asset))
        || obs.neutral_structures().any(|e|obs.is_cell_visible(e.cell.0,e.cell.1)
            && squared_distance(e.cell,cell)<=10*10
            && obs.object_type(rules,e.type_id).is_some_and(strategic_public_asset))
        || visible.iter().any(|e|squared_distance(e.cell,cell)<=14*14)
}

/// The repair soldier must be able to stand at the actual foundation
/// entrance safely BEFORE the engineer is consumed. Future admission to
/// red cover is not asserted: CanBeOccupiedBy is checked after restoration.
fn cover_partner(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    site:&EnemyEntity,visible:&[EnemyEntity])->Option<(u64,(u16,u16))> {
    if !valuable_cover(brain,rules,obs,site.cell,visible)
        || brain.census.available_ground_fighters(rules,obs)<4
    {return None;}
    let posts=building_perimeter(rules,obs,site.entity_id);
    brain.census.units.iter().filter(|u|u.traits.occupier && !u.traits.engineer
        && brain.census.available(u) && u.health_permille>=700
        && !obs.own_elite(u.entity_id) && !obs.controlled_by_own_controller(u.entity_id)
        && brain.tracked.tasks.get(u.entity_id).is_none()
        && !brain.tracked.held(obs.tick(),u.entity_id)
        && !brain.joint_ops.reserves(u.entity_id)
        && !brain.cover_detail.values().any(|(id,_,_)|*id==u.entity_id)
        && obs.attack_target(u.entity_id).is_none()
        && squared_distance(u.cell,site.cell)<=28*28)
        .filter_map(|u|{
            let ty=obs.object_type(rules,u.type_id)?;
            let guns=super::safety::envelopes(rules,obs,u.entity_id,visible,true);
            let post=posts.iter().copied().filter(|p|obs.can_reach(ty.movement_zone,u.cell,*p)
                && super::safety::safe_leg(&guns,u.cell,*p,false)
                && super::safety::safe_leg(&guns,*p,site.cell,false))
                .min_by_key(|p|(squared_distance(u.cell,*p),*p))?;
            Some((squared_distance(u.cell,post),u.entity_id,post))
        }).min().map(|(_,id,post)|(id,post))
}

pub(super) fn campaign_repair_needed(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,site:&EnemyEntity,visible:&[EnemyEntity])->bool {
    if brain.engineer_repair_after.get(&site.entity_id).is_some_and(|end|obs.tick()<*end)
        || brain.campaign_repairs.contains_key(&site.entity_id)
        || !super::site_risk::capture_site_safe(&brain.census,rules,obs,site.entity_id,visible)
    {return false;}
    // A valuable, unclaimed and currently safe strategic capture takes
    // priority over consuming an engineer on a house.
    if obs.capturable_buildings(rules).any(|target|
        obs.is_cell_visible(target.cell.0,target.cell.1)
        && obs.object_type(rules,target.type_id).is_some_and(strategic_public_asset)
        && brain.asset_ops.purchase_ready(target.entity_id)
        && brain.tracked.tasks.pending_at(JobKind::Engineer,target.entity_id)==0
        && super::asset_ops::capture_opportunity(brain,rules,obs,&target,visible)
        && brain.census.units.iter().any(|u|u.traits.engineer && u.controllable()
            && !u.in_service() && obs.can_take_building(rules,u.entity_id,target.entity_id)
            && super::safety::specialist_approach_safe(rules,obs,u.entity_id,target.entity_id)))
    {return false;}
    brain.cover_detail.contains_key(&site.entity_id)
        || cover_partner(brain,rules,obs,site,visible).is_some()
}

/// A bounded purchase opportunity, not permission to enter a hidden or
/// occupied building. Check only known ore/our captured strategic assets,
/// actual open neutral/owned seats, and a plausible reachable barracks exit.
/// The new soldier still goes through native CanBeOccupiedBy and final review.
pub(super) fn garrison_recruitment_site(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,soldier:&ObjectType)->Option<u64> {
    let own:Vec<_>=obs.own_entities().filter(|o|o.orderable).collect();
    let neutral:BTreeSet<_>=obs.neutral_structures()
        .filter(|o|obs.is_cell_visible(o.cell.0,o.cell.1))
        .map(|o|o.entity_id).collect();
    let assets:Vec<_>=own.iter().filter(|o|brain.captured_assets.contains_key(&o.entity_id)
        ||obs.object_type(rules,o.type_id).is_some_and(|ty|
            strategic_public_asset(ty)||ty.construction_yard||ty.resource_destination))
        .map(|o|o.cell).collect();
    let ore=ore_garrison_buckets(&brain.ore_known);
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let producer=obs.current_producer(rules,soldier)?;
    let home=obs.observed_object_cell(producer)?;
    let regional=brain.census.yards>0;
    let reach=occupier_range(rules,soldier);
    let contacts=|cell|occupier_contacts(rules,obs,soldier,cell,&visible,0);
    let tactical=|cell|contacts(cell)>0;
    let field=|cell|ore_fire_cover(&brain.ore_known,cell,reach);
    let mobile=brain.census.available_ground_fighters(rules,obs);
    let reserve=defence_mobile_reserve(brain,mobile,visible.len());
    let mut candidates:Vec<_>=obs.occupiable_buildings(rules).filter(|b|
        obs.is_cell_visible(b.cell.0,b.cell.1)
            && (obs.owns_object(b.building_id) || neutral.contains(&b.building_id))
            && obs.entity_type(rules,b.building_id).is_some_and(|ty|
                obs.health(b.building_id).is_some_and(|hp|
                    f64::from(hp)>f64::from(ty.strength)*f64::from(rules.general.condition_red)))
            && squared_distance(home,b.cell)<=40*40
            && (!regional || (reach>0 && (field(b.cell).0>=4 || tactical(b.cell)
                || within(assets.iter().copied(),b.cell,reach))))
            && obs.passengers(b.building_id)
                +brain.tracked.tasks.pending_at(JobKind::Garrison,b.building_id)
                    <regional_seat_demand(contacts(b.cell),field(b.cell).0,
                        within(assets.iter().copied(),b.cell,reach),false,
                        garrison_mobile_budget(mobile,reserve,contacts(b.cell))
                            .saturating_add(obs.passengers(b.building_id)).saturating_add(1),
                        b.room as usize+obs.passengers(b.building_id))
            && b.room as usize>brain.tracked.tasks.pending_at(JobKind::Garrison,b.building_id)
            && brain.garrison_release_after.get(&b.building_id).is_none_or(|until|obs.tick()>=*until)
            && (within(assets.iter().copied(),b.cell,10)
                || valuable_cover(brain,rules,obs,b.cell,&visible)
                || ore_garrison_score(&ore,b.cell)>=ORE_GARRISON_MIN_CELLS)
    ).collect();
    candidates.sort_unstable_by_key(|b| {
        let (cells,stock)=if regional {field(b.cell)} else {(0,0)};
        (std::cmp::Reverse(contacts(b.cell)),cells<4,std::cmp::Reverse(stock),
            !within(assets.iter().copied(),b.cell,reach),
            obs.passengers(b.building_id),squared_distance(home,b.cell),b.building_id)
    });
    candidates.truncate(12);
    for billet in candidates {
        for producer in own.iter().filter(|o|o.entity_id==producer)
        {
            for ring in [2i32,4] {
                for (dx,dy) in [(ring,0),(-ring,0),(0,ring),(0,-ring),(ring,ring),(-ring,ring),(ring,-ring),(-ring,-ring)] {
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(producer.cell.0)+dx),
                        u16::try_from(i32::from(producer.cell.1)+dy)) else {continue;};
                    let from=(x,y);
                    if obs.is_cell_in_playfield(x,y) && (!obs.has_ground_grid() || obs.is_ground_walkable(x,y))
                        && squared_distance(from,billet.cell)<=40*40
                        && building_approachable(obs,soldier.movement_zone,from,billet.cell)
                        && super::site_risk::prospective_ground_leg(rules,obs,soldier,&visible,from,billet.cell)
                    {return Some(billet.building_id);}
                }
            }
        }
    }
    None
}

/// Idle `Occupier=` infantry garrison a building near the house's own base.
///
/// `BuildingClass::CanBeOccupiedBy` decides whether this infantryman may walk
/// in, so a full building, a red one and a stranger's are all refused by the
/// owner rather than by a second rule here.
///
/// The order is the Capture click, not Enter. A player's right click on a
/// building that answers action 9 is `FootClass::ClickedAction`'s `Capture8`
/// (`0x004D7716..0x004D773A`) — the same command an engineer's capture and a
/// spy's infiltration are, and the one `InfantryClass::PerCellProcess` admits
/// for an `Occupier=` (`0x00519CB1..0x00519D4E`). Enter is the *dock* mission:
/// its receiver asks the building for `DOCK_NOW`, and a `CanBeOccupied=`
/// structure answers that request nowhere (`radio::receive`'s
/// `building_dock_now`), so a rifleman sent with it walks to the wall and
/// stands there — the garrison that never garrisons.
pub(super) fn garrison(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let tick=obs.tick();
    // Building entry planning is strategic; the accepted native Capture
    // advances between scans, and final safety still reviews every frame.
    if tick%15!=0 {return;}
    if !brain.census.units.iter().any(|unit| unit.traits.occupier && unit.controllable()) {
        return;
    }
    let regional=brain.census.yards>0;
    // House repair and emergency home defence remain legal; an empty
    // house near a friendly oil derrick is not an opening objective.
    let home_threat=brain.director.under_attack_now();
    // Where the army stands counts as home for this. A soldier walking into a
    // building on the way is how a push holds the ground it takes, and a
    // garrison that only ever answers inside the base is a garrison that never
    // leaves it — the base fills up and the army walks past every building it
    // could have held the street from.
    // Defensive structures around the enemy's observed base are strategic
    // garrison objectives even if no friendly soldier has reached them yet.
    let enemy_buildings: Vec<(u16, u16)> = obs.visible_enemy_entities()
        .filter(|enemy| obs.object_type(rules, enemy.type_id)
            .is_some_and(|ty| ty.category == ObjectCategory::Building))
        .map(|enemy| enemy.cell).collect();
    let occupier_cells: Vec<(u16, u16)> = brain.census.units.iter()
        .filter(|unit| unit.traits.occupier && unit.controllable()
            && obs.inside_transport(unit.entity_id).is_none())
        .map(|unit| unit.cell).collect();
    let anchors:Vec<_>=home_cells(brain).collect();
    let enemy_cells:Vec<_>=obs.visible_enemy_entities().map(|e|e.cell).collect();
    let preparing=!home_threat && regional;
    let near_home_enemies:Vec<_>=enemy_cells.iter().copied().filter(|enemy|
        preparing&&brain.census.base_cell.is_some_and(|home|
            squared_distance(home,*enemy)<=36*36)).collect();
    let prep_cover=|cell|preparing
        &&brain.census.base_cell.is_some_and(|home|
        squared_distance(home,cell)<=24*24 && squared_distance(home,cell)>=4*4)
        &&near_home_enemies.iter().all(|enemy|squared_distance(*enemy,cell)>12*12)
        && (within(anchors.iter().copied(),cell,14)
            || occupier_cells.iter().any(|from|squared_distance(*from,cell)<=10*10));
    let ore_buckets = ore_garrison_buckets(&brain.ore_known);
    let asset_cells:Vec<_>=obs.own_entities().filter(|own|
        obs.object_type(rules,own.type_id).is_some_and(|ty|
            strategic_public_asset(ty)||ty.construction_yard||ty.resource_destination
            ||brain.captured_assets.contains_key(&own.entity_id)))
        .map(|own|own.cell).chain(obs.neutral_structures()
            .filter(|e|obs.is_cell_visible(e.cell.0,e.cell.1)
                && obs.object_type(rules,e.type_id).is_some_and(strategic_public_asset))
            .map(|e|e.cell)).chain(obs.visible_enemy_entities()
            .filter(|e|obs.object_type(rules,e.type_id).is_some_and(strategic_public_asset))
            .map(|e|e.cell)).collect();
    let billets: Vec<_> = obs
        .occupiable_buildings(rules)
        // Occupancy and ownership can change inside fog. A remembered house
        // is not permission to query today's private seat count; once a
        // Capture order is running, the task ledger can finish the trip.
        .filter(|billet|obs.is_cell_visible(billet.cell.0,billet.cell.1))
        .filter(|billet| brain.garrison_release_after.get(&billet.building_id)
            .is_none_or(|until|tick>=*until))
        .filter(|billet| prep_cover(billet.cell)
            || within(asset_cells.iter().copied(),billet.cell,8)
            || within(anchors.iter().copied(), billet.cell, HOME_REACH_CELLS)
            || ore_garrison_score(&ore_buckets, billet.cell) >= ORE_GARRISON_MIN_CELLS
            || enemy_buildings.iter().any(|enemy|
                squared_distance(*enemy, billet.cell) <= 18 * 18)
            || enemy_cells.iter().any(|enemy|
                squared_distance(*enemy,billet.cell)<=12*12))
        .collect();
    if billets.is_empty() {
        return;
    }
    let quiet_prep_sites:BTreeSet<_>=billets.iter().filter(|billet|
        prep_cover(billet.cell)).map(|billet|billet.building_id).collect();
    // Do not give up a central ore chokepoint just because the initial
    // riflemen spawned on the map's edge. This value is independent of the
    // order in which occupiable buildings were enumerated.
    // Cache one actual weapon/target test per building and occupier
    // type. No per-soldier × building × enemy query.
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let occupier_types:BTreeSet<_>=brain.census.units.iter()
        .filter(|u|u.traits.occupier && u.controllable()).map(|u|u.type_id).collect();
    let reaches:BTreeSet<_>=occupier_types.iter().filter_map(|id|obs.object_type(rules,*id))
        .map(|ty|occupier_range(rules,ty)).filter(|reach|*reach>0).collect();
    let mut tactical_cover=BTreeSet::new();
    let mut contact_counts=BTreeMap::new();
    let mut approach_cover=BTreeSet::new();
    for billet in &billets {
        for &id in &occupier_types {
            let contacts=obs.object_type(rules,id).map_or(0,|ty|
                occupier_contacts(rules,obs,ty,billet.cell,&visible,0));
            if contacts>0 {
                tactical_cover.insert((billet.building_id,id));
                contact_counts.insert((billet.building_id,id),contacts);
            } else if obs.object_type(rules,id).is_some_and(|ty|
                occupier_covers_with_margin(rules,obs,ty,billet.cell,&visible,3)) {
                approach_cover.insert((billet.building_id,id));
            }
        }
    }
    let max_occupy_range=reaches.last().copied().unwrap_or(0);
    let mut ore_cover_cache=BTreeMap::new();
    for billet in &billets {
        for &reach in &reaches {
            ore_cover_cache.insert((billet.building_id,reach),
                ore_fire_cover(&brain.ore_known,billet.cell,reach));
        }
    }
    let ore_sites:BTreeMap<u64,usize>=billets.iter().filter_map(|billet|{
        if regional {
            let (cells,stock)=ore_cover_cache.get(&(billet.building_id,max_occupy_range))
                .copied().unwrap_or_default();
            (cells>=4).then_some((billet.building_id,stock.max(ORE_GARRISON_MIN_CELLS)))
        } else {
            let score=ore_garrison_score(&ore_buckets,billet.cell);
            (score>=ORE_GARRISON_MIN_CELLS).then_some((billet.building_id,score))
        }
    }).collect();
    // Ordinary home garrisons must not occupy the entire budget that a
    // paradrop needs for the houses immediately outside the enemy perimeter.
    // This is calculated once. Re-scanning every visible enemy for every
    // soldier × building combination becomes quadratic in large games.
    let enemy_front_ids:BTreeSet<u64>=tactical_cover.iter()
        .map(|(site,_)|*site).collect();
    let front_ids: BTreeSet<u64> = billets.iter().filter(|billet| {
        // Explicitly value houses screening a *visible* enemy production line
        // even before the main army reaches it. Do not require a friendly
        // occupier already standing by the building.
        (enemy_front_ids.contains(&billet.building_id)
            && brain.census.base_cell.is_some_and(|home|
                squared_distance(home, billet.cell) >= 8 * 8))
        || (brain.census.base_cell.is_some_and(|home|
            squared_distance(home, billet.cell) >= 18 * 18)
            && (enemy_cells.iter().any(|enemy|
                squared_distance(*enemy, billet.cell) <= 20 * 20)
                || ore_sites.contains_key(&billet.building_id)
                || (!regional && occupier_cells.iter().any(|cell|
                    squared_distance(*cell,billet.cell)<=7*7))))
    }).map(|billet| billet.building_id).collect();
    let mut front_ids=front_ids;
    front_ids.extend(billets.iter().filter(|b|within(asset_cells.iter().copied(),b.cell,8))
        .map(|b|b.building_id));
    let restored_cover:BTreeSet<_>=billets.iter().filter(|b|
        brain.campaign_restored_cover.get(&b.building_id).is_some_and(|end|tick<*end))
        .map(|b|b.building_id).collect();
    front_ids.extend(restored_cover.iter().copied());
    front_ids.extend(billets.iter().filter(|b|prep_cover(b.cell)).map(|b|b.building_id));
    // Garrison capacity belongs to *buildings*, not a global population cap.
    // Count active Capture missions against the empty seats before arrival.
    let mut pending_by_site:std::collections::BTreeMap<u64,BTreeSet<u64>>=
        std::collections::BTreeMap::new();
    for unit in brain.census.units.iter().filter(|u|u.traits.occupier
        && obs.inside_transport(u.entity_id).is_none()) {
        let id=unit.entity_id;
        // Union the durable reservation and actual native entry. Counting
        // max of two different sets can oversubscribe a building's seats.
        let job=brain.tracked.tasks.get(id).filter(|j|j.kind==JobKind::Garrison)
            .and_then(|j|j.target);
        let native=super::safety::native_capture_target(obs,unit);
        for site in [job,native].into_iter().flatten() {
            pending_by_site.entry(site).or_default().insert(id);
        }
    }
    let pending_actors:BTreeSet<u64>=pending_by_site.values().flatten().copied().collect();
    let mobile=brain.census.available_ground_fighters(rules,obs);
    let mobile_floor=defence_mobile_reserve(brain,mobile,visible.len());
    let mut room_left: std::collections::BTreeMap<u64, usize> = billets.iter()
        .map(|billet| {
            let pending=pending_by_site.get(&billet.building_id).map_or(0,BTreeSet::len);
            let legal_room=(billet.room as usize).saturating_sub(pending);
            let covered=ore_cover_cache.get(&(billet.building_id,max_occupy_range))
                .map_or(0,|(count,_)|*count);
            let contacts=occupier_types.iter().filter_map(|id|
                contact_counts.get(&(billet.building_id,*id))).copied().max().unwrap_or(0);
            let installed=obs.passengers(billet.building_id);
            let asset=within(asset_cells.iter().copied(),billet.cell,max_occupy_range);
            let useful_approach=quiet_prep_sites.contains(&billet.building_id)
                ||occupier_types.iter().any(|id|approach_cover.contains(&(billet.building_id,*id)));
            let cap=regional_seat_demand(contacts,covered,asset,useful_approach,
                garrison_mobile_budget(mobile,mobile_floor,contacts).saturating_add(installed+pending),
                billet.room as usize+installed);
            let policy_room=if restored_cover.contains(&billet.building_id) {legal_room}
                else{cap.saturating_sub(installed+pending)};
            (billet.building_id,legal_room.min(policy_room))
        }).collect();
    // The policy cap is not a native occupant. Only seats consumed by
    // accepted proposals during this pass increment the assignment count.
    let room_at_start=room_left.clone();
    let spare_occupiers=occupier_cells.len();
    let solvent=obs.credits()>=4500 || (obs.credits()>=2000
        && brain.income.per_minute().is_some_and(|rate|rate>=900));
    let mut issued = 0;
    let mut available_mobiles = brain.census.units.iter()
        .filter(|unit| brain.census.available(unit)
            && super::census::ground_combatant(rules,obs,unit)
            && brain.tracked.tasks.get(unit.entity_id).is_none()
            && !pending_actors.contains(&unit.entity_id)
            && !ordered_this_frame(out,unit.entity_id)
            && obs.inside_transport(unit.entity_id).is_none()).count();
    // Count existing home occupants and already accepted home Capture tasks.
    // A global population limit alone is insufficient: the first three home
    // buildings used to consume every available rifleman before a mineral
    // choke entered vision, and a later front-room bonus could not un-garrison
    // those soldiers.
    let home = brain.census.base_cell;
    let is_home = |cell: (u16, u16)| home.is_some_and(|base|
        squared_distance(cell, base) <= HOME_REACH_CELLS * HOME_REACH_CELLS);
    // Choose *which soldiers get a turn* by strategic objective, not entity
    // storage order. The nearest home soldier no longer takes the frame's
    // order budget before the soldier beside the contested ore field.
    let mut personnel: Vec<_> = brain.census.units.iter().filter(|unit|
        unit.traits.occupier && unit.controllable()).collect();
    // This key walks every billet. Compute it once per soldier, not on
    // every sort comparison; the final actor id already resolves ties.
    personnel.sort_by_cached_key(|unit| billets.iter().filter_map(|billet| {
        let ore = ore_sites.get(&billet.building_id).copied().unwrap_or(0);
        let front = front_ids.contains(&billet.building_id);
        let reach = if ore >= ORE_GARRISON_MIN_CELLS { ORE_GARRISON_REACH_CELLS }
            else if front { FRONT_GARRISON_REACH_CELLS }
            else { HOME_REACH_CELLS };
        let distance = squared_distance(unit.cell, billet.cell);
        (distance <= reach * reach).then_some((
            garrison_priority(enemy_front_ids.contains(&billet.building_id),ore,front),
            distance, unit.entity_id))
    }).min().unwrap_or((4, i32::MAX, unit.entity_id)));
    for unit in personnel {
        if issued>=FORCE_ORDERS_PER_FRAME||available_mobiles==0 {
            break;
        }
        let near_front = billets.iter().any(|billet| {
            front_ids.contains(&billet.building_id)
                && squared_distance(unit.cell, billet.cell) <=
                    (if ore_sites.contains_key(&billet.building_id) {
                        ORE_GARRISON_REACH_CELLS * ORE_GARRISON_REACH_CELLS
                    } else { FRONT_GARRISON_REACH_CELLS * FRONT_GARRISON_REACH_CELLS })
        });
        // An infantryman walking past empty cover is not committed to a live
        // firefight; use the nearby building without stealing an actively firing unit.
        let cover_nearby = billets.iter().any(|billet| {
            squared_distance(unit.cell, billet.cell) <= 6 * 6
                && room_left.get(&billet.building_id).copied().unwrap_or(0) > 0
        });
        let near_preparation=billets.iter().any(|billet|quiet_prep_sites.contains(&billet.building_id)
            &&squared_distance(unit.cell,billet.cell)<=10*10);
        if !unit.traits.occupier
            || !brain.census.available(unit)
            || (regional && !home_threat && !near_preparation && brain.squads.squad(super::squads::Role::Defend)
                .is_some_and(|team|team.members.contains(&unit.entity_id)))
            || brain.crate_claims.contains_key(&unit.entity_id)
            || brain.crate_returns.contains_key(&unit.entity_id)
            || brain.cover_detail.values().any(|(id,_,_)|*id==unit.entity_id)
            || (obs.own_elite(unit.entity_id) && !near_front)
            || unit.health_permille<700
            || brain.tracked.tasks.get(unit.entity_id).is_some()
            || pending_actors.contains(&unit.entity_id)
            || brain.joint_ops.reserves(unit.entity_id)
            || brain.asset_guards.contains_key(&unit.entity_id)
            || (holds_or_fights(unit.mission)
                && !may_garrison_from_mission(
                    unit.mission, near_front || cover_nearby,
                    super::micro::firing(obs, unit.mission, unit.entity_id),
                ))
            || ordered_this_frame(out, unit.entity_id)
        {
            continue;
        }
        let approach=super::safety::CaptureRisk::read(rules,obs,unit.entity_id,unit.cell,&visible);
        let reach=obs.object_type(rules,unit.type_id).map_or(0,|ty|occupier_range(rules,ty));
        let mobile_reach=super::tactics::actor_reach(rules,obs,unit.entity_id);
        let Some(billet) = billets
            .iter()
            .filter(|billet| brain.specialist_risk_after.get(&(unit.entity_id,billet.building_id))
                .is_none_or(|until|tick>=*until))
            .filter(|billet| squared_distance(unit.cell, billet.cell) <=
                (if ore_sites.contains_key(&billet.building_id)
                    || (solvent && within(asset_cells.iter().copied(),billet.cell,8)) {
                    ORE_GARRISON_REACH_CELLS * ORE_GARRISON_REACH_CELLS
                } else if front_ids.contains(&billet.building_id) {
                    FRONT_GARRISON_REACH_CELLS * FRONT_GARRISON_REACH_CELLS
                } else if spare_occupiers > 8 {
                    MAP_GARRISON_REACH_CELLS * MAP_GARRISON_REACH_CELLS
                } else { HOME_REACH_CELLS.pow(2) }))
            .filter(|billet|room_left.get(&billet.building_id).copied().unwrap_or(0)>0)
            .filter(|billet|!regional || (reach>0
                && (ore_cover_cache.get(&(billet.building_id,reach)).is_some_and(|(count,_)|*count>=4)
                    || tactical_cover.contains(&(billet.building_id,unit.type_id))
                    || (squared_distance(unit.cell,billet.cell)<=6*6
                        && approach_cover.contains(&(billet.building_id,unit.type_id)))
                    || within(asset_cells.iter().copied(),billet.cell,reach)
                    || quiet_prep_sites.contains(&billet.building_id)
                    || restored_cover.contains(&billet.building_id))))
            .filter(|billet| !brain.cover_detail.contains_key(&billet.building_id))
            .filter(|billet| !brain.director.under_attack_now()
                || (squared_distance(unit.cell,billet.cell)<=8*8
                    && (is_home(billet.cell) || front_ids.contains(&billet.building_id))))
            // Never borrow a committed actor for a different region. A
            // useful local cover position may still take a non-firing unit.
            .filter(|billet| !super::advance::ordinary::committed_elsewhere(
                brain,unit.entity_id,billet.cell))
            .filter(|billet|local_cover_trade(available_mobiles,mobile_floor,
                contact_counts.get(&(billet.building_id,unit.type_id)).copied().unwrap_or(0),
                squared_distance(unit.cell,billet.cell)<=6*6,reach,mobile_reach))
            .filter(|billet| approach.route(unit.cell,billet.cell))
            .filter(|billet| obs.can_garrison(rules, unit.entity_id, billet.building_id)
                && obs.entity_type(rules, unit.entity_id).is_some_and(|ty|
                    building_perimeter_reachable(rules,obs,ty.movement_zone,unit.cell,billet.building_id)))
            .min_by_key(|billet| {
                // Rich central cover first, then other defended approach
                // lanes, then ordinary home houses. The final distance is a
                // tie-break, not the whole strategy for a mineral chokepoint.
                let ore = ore_sites.get(&billet.building_id).copied().unwrap_or(0);
                let priority = garrison_priority(
                    enemy_front_ids.contains(&billet.building_id), ore,
                    front_ids.contains(&billet.building_id));
                let assigned=obs.passengers(billet.building_id) as usize
                    + pending_by_site.get(&billet.building_id).map_or(0,BTreeSet::len)
                    + room_at_start.get(&billet.building_id).copied().unwrap_or(0)
                        .saturating_sub(room_left.get(&billet.building_id).copied().unwrap_or(0));
                let (covered,stock)=ore_cover_cache.get(&(billet.building_id,reach))
                    .copied().unwrap_or_default();
                let tactical=tactical_cover.contains(&(billet.building_id,unit.type_id));
                let nearby=squared_distance(unit.cell,billet.cell)<=6*6;
                let approach=nearby && approach_cover.contains(&(billet.building_id,unit.type_id));
                let rank=if (tactical && nearby) || restored_cover.contains(&billet.building_id) {0}
                    else if tactical {1}
                    else if approach {2}
                    else if covered>=4 {3}
                    else if quiet_prep_sites.contains(&billet.building_id) {4}else{5};
                // Once a useful position has occupants, build up a firing
                // group rather than treating every empty house as equal.
                let refill=if rank<=2 {
                    if assigned>0&&room_left.get(&billet.building_id).copied().unwrap_or(0)>0{0}
                    else if assigned==0{1}else{2}
                } else {assigned.min(2)};
                // A healthy nearby house is also protection for the rifles.
                // Do not choose a distant house solely for a small ore score.
                let hp=obs.health(billet.building_id).unwrap_or(0);
                let quiet=if rank==4{
                    quiet_billet_rank(within(asset_cells.iter().copied(),billet.cell,reach),
                        assigned,squared_distance(unit.cell,billet.cell))
                }else{(false,0,0)};
                (rank,std::cmp::Reverse(contact_counts.get(&(billet.building_id,unit.type_id))
                    .copied().unwrap_or(0)),if rank<=2{refill}else{0},quiet,std::cmp::Reverse(stock),
                    priority,std::cmp::Reverse(hp),usize::MAX-ore,
                    squared_distance(unit.cell,billet.cell),billet.building_id)
            })
        else {
            continue;
        };
        // The garrison is the one that had no memory at all: it was told to
        // walk into the same building every frame, and a unit being told to
        // enter what it is already entering is a unit that never arrives.
        if issue_tracked(
            &mut brain.tracked, brain.trace, out, rules, obs,
            unit.entity_id, TrackedKind::Capture,
            Some(billet.building_id), Some(billet.cell),
            Goal::Capture { target: billet.building_id },
        ) {
            brain.tracked.tasks.claim_requested(tick,unit.entity_id,JobKind::Garrison,
                Some(billet.building_id),Some(billet.cell),unit.cell,
                Goal::Capture{target:billet.building_id});
            if super::trace_enabled("AUTOPLAY_V56_TRACE") || tick%150==0 {
                log::info!("auto play: v56_garrison_proposal tick={tick} actor={} target={} asset_cover={}",
                    unit.entity_id,billet.building_id,within(asset_cells.iter().copied(),billet.cell,8));
            }
            issued += 1;
            available_mobiles=available_mobiles.saturating_sub(1);
            if let Some(room) = room_left.get_mut(&billet.building_id) {
                *room = room.saturating_sub(1);
            }
        }
    }
}

/// A paradropped occupier may still have its initial Attack mission while
/// running toward a front line. Borrow it for a nearby building only before
/// it is actually firing; never pull it out of an active exchange.
fn may_garrison_from_mission(mission: MissionId, near_front: bool, firing: bool) -> bool {
    near_front && (mission == MissionId::from_known(MissionType::Move)
        || (mission == MissionId::from_known(MissionType::Attack) && !firing))
}

/// What a spy gets out of a building, in retail's own categories.
///
/// The order follows `AIMD.INI`'s own spy teams — `General Spy vs Soviet
/// Power` / `vs Allied Power` before `vs Allied War` / `vs Soviet War`, and
/// `vs Sov Tech` after them (`ini/aimd.ini:1058-1158`) — and the categories are
/// the rules' `BuildCat=` lists, so a mod that moves a building keeps its
/// weight. A power plant blacks the enemy out, a refinery hands over its ore
/// and a radar its map; a barracks or a war factory makes its army veteran; a
/// lab is worth the walk and little more.
/// Match the *native* cash arm in `sim::spy_infiltration`: Radar, positive
/// Power, BuildTech and SuperWeapon take precedence over Storage. A refinery
/// icon alone does not prove that spying it will steal anything.
/// The native stock infiltration dispatch order. Custom Ares effects are
/// not claimed as stock one-time unlocks; keep them available for existing
/// exploration/dispatch instead of falsely recording a permanent benefit.
#[derive(Debug,Clone,Copy)]
pub(super) struct SpyProposal{
    pub(super) target:u64,
    cell:(u16,u16),
    pub(super) at:u64,
    purpose:u8,
    permanent:Option<u8>,
}

fn take_spy_proposal(pending:&mut BTreeMap<u64,SpyProposal>,
    now:u64,actor:u64,target:u64)->Option<SpyProposal>{
    if !pending.get(&actor).is_some_and(|p|p.at==now&&p.target==target){
        return None;
    }
    pending.remove(&actor)
}

/// Record all surviving spy Capture requests, including resumed jobs and
/// late reviewed proposals. No strategic history changes before L2 replies.
pub(super) fn journal_spy_output(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&Outbox){
    brain.spy_pending.clear();
    for order in &out.orders{
        let Goal::Capture{target}=order.goal else{continue;};
        if !brain.census.unit(order.actor).is_some_and(|u|
            u.traits.spy&&u.controllable())
            ||!obs.visible_enemy_contains(target)||!obs.is_hostile(target){continue;}
        let Some(cell)=obs.observed_object_cell(target)else{continue;};
        let Some(ty)=obs.entity_type(rules,target)else{continue;};
        if !obs.can_take_building(rules,order.actor,target){continue;}
        brain.spy_pending.insert(order.actor,SpyProposal{target,cell,at:obs.tick(),
            purpose:spy_purpose(rules,ty),permanent:spy_class_code(rules,ty)});
    }
}

pub(super) fn settle_spy_proposal(brain:&mut AssistBrain,now:u64,actor:u64,
    target:u64,accepted:bool){
    let Some(p)=take_spy_proposal(&mut brain.spy_pending,now,actor,target)else{return;};
    if !accepted{return;}
    if brain.spy_attempts.get(&actor).is_some_and(|(old,_,_)|*old==target){return;}
    brain.spy_attempts.insert(actor,(target,p.cell,now));
    brain.spy_kind_recent.insert(p.purpose,now);
    if let Some(code)=p.permanent{brain.spy_errand.insert(actor,code);}
    else{brain.spy_errand.remove(&actor);}
    log::debug!("auto play: ap009_spy_admitted tick={now} actor={actor} target={target} purpose={}",p.purpose);
}

fn power_spy_mission_live(native:bool,in_service:bool,age:u64)->bool{
    // Capture itself is an in-service mission. Do not require it to be
    // absent in order to recognize a genuine native infiltration.
    native||(!in_service&&age<75)
}

/// Only a current, admitted infiltration of the same visible hostile
/// house can justify staging for this particular defense. No hidden
/// power/treasury query and no claimed success from agent disappearance.
pub(super) fn live_power_spy(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,battery:u64)->bool{
    let Some(owner)=obs.visible_enemy_house(battery)else{return false;};
    brain.spy_attempts.iter().any(|(&actor,&(plant,_,at))|
        brain.census.unit(actor).is_some_and(|u|
            u.traits.spy&&u.controllable()
                &&!brain.safety.specialist_returning(actor)
                &&brain.tracked.tasks.get(actor).is_some_and(|job|
                    job.kind==JobKind::Spy&&job.target==Some(plant))
                &&power_spy_mission_live(super::safety::native_capture_target(obs,u)==Some(plant),
                    u.in_service(),obs.tick().saturating_sub(at)))
        &&obs.can_take_building(rules,actor,plant)
        &&obs.visible_enemy_house(plant)==Some(owner)
        &&obs.entity_type(rules,plant).is_some_and(|ty|spy_purpose(rules,ty)==21))
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap010_native_capture_is_a_live_infiltration_even_in_service(){
    assert!(power_spy_mission_live(true,true,900));
    assert!(power_spy_mission_live(false,false,74));
    assert!(!power_spy_mission_live(false,false,75));
    assert!(!power_spy_mission_live(false,true,0));
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap009_spy_journal_matches_actor_target_and_tick(){
    let mut pending=BTreeMap::from([(7,SpyProposal{
        target:42,cell:(20,20),at:10,purpose:21,permanent:None})]);
    assert!(take_spy_proposal(&mut pending,10,8,42).is_none());
    assert!(take_spy_proposal(&mut pending,10,7,43).is_none());
    assert!(take_spy_proposal(&mut pending,11,7,42).is_none());
    assert_eq!(take_spy_proposal(&mut pending,10,7,42).unwrap().purpose,21);
    assert!(take_spy_proposal(&mut pending,10,7,42).is_none());
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap009_observed_delivery_job_survives_unqueued_first_click(){
    let mut tasks=super::tasks::TaskLedger::new();
    let goal=Goal::Capture{target:42};
    tasks.claim(10,7,JobKind::Engineer,Some(42),Some((20,20)),(14,20));
    tasks.claim_requested(10,7,JobKind::Engineer,Some(42),Some((20,20)),(14,20),goal);
    assert!(tasks.settle_request(10,7,goal,false));
    assert_eq!(tasks.get(7).unwrap().target,Some(42));
    assert!(tasks.permits(7,Some(TrackedKind::Capture),goal));
    assert!(!tasks.permits(7,Some(TrackedKind::Capture),Goal::Capture{target:43}));
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap009_quiet_billet_prefers_real_coverage_then_nearby(){
    assert!(quiet_billet_rank(true,0,20)<quiet_billet_rank(false,0,4));
    assert!(quiet_billet_rank(true,0,20)<quiet_billet_rank(true,0,80));
    assert!(quiet_billet_rank(true,0,20)<quiet_billet_rank(true,2,20));
}

fn spy_purpose(rules:&RuleSet,ty:&ObjectType)->u8{
    if rules.ares_form()&&ty.infiltration_rules().custom{return 24;}
    if ty.radar{20}
    else if ty.power>0{21}
    else if rules.is_build_tech(&ty.id){
        match ty.ai_base_planning_side{0=>3,1=>4,_=>5}
    }else if ty.super_weapon.as_deref().is_some_and(|name|rules.super_weapon(name).is_some()){22}
    else if ty.storage>0{23}
    else{match ty.factory_type(){
        Some(crate::rules::object_type::FactoryType::InfantryType)=>1,
        Some(crate::rules::object_type::FactoryType::UnitType)=>2,
        _=>0,
    }}
}

#[cfg(all(test,tests_sim_p_s))]
fn cash_spy_target(rules:&RuleSet,ty:&ObjectType)->bool{spy_purpose(rules,ty)==23}

fn infiltration_value(rules:&RuleSet,ty:&ObjectType,free:i32)->u8{
    match spy_purpose(rules,ty){
        1|2=>8,3..=5=>10,20=>3,21=>6,22=>5,
        23=>if free<3000{9}else{8},
        24=>1,_=>0,
    }
}

/// The same native observed permanent benefits gate reconnaissance,
/// purchase and dispatch, even after save/load or manual infiltration.
pub(super) fn useful_spy_site(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType)->bool{
    let purpose=spy_purpose(rules,ty);
    purpose!=0&&(!(1..=5).contains(&purpose)||!obs.spy_class_effect_observed(purpose))
}

/// Give a real, defenseless breach a purpose: steal useful tech/production
/// experience while engineers take buildings. On a dangerous, powered defense
/// line blackout remains the decisive supporting action. An *attempt* only
/// adds a short diversity cost, never marks a benefit as acquired.
fn spy_context_value(
    base: u8, purpose: u8, recent: Option<u64>, tick: u64,
    open_breach: bool, needed_blackout: bool,
) -> i32 {
    let mut score = i32::from(base);
    if open_breach && (1..=5).contains(&purpose) {
        score += 4;
    }
    if needed_blackout && purpose == 21 {
        score += 9;
    }
    if recent.is_some_and(|when| tick.saturating_sub(when) < 1_800)
        && !needed_blackout
    {
        score -= 5;
    }
    score
}

fn spy_open_breach(
    brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    at: (u16, u16),
) -> bool {
    // This is not a claim that fog-hidden defenders have vanished: the cell
    // must be visible and an actual nearby escort must hold the approach.
    obs.is_cell_visible(at.0, at.1)
        && brain.census.units.iter().filter(|unit| {
            unit.traits.combat && unit.controllable()
                && squared_distance(unit.cell, at) <= 14 * 14
        }).count() >= 3
        && !obs.visible_enemy_entities().any(|enemy| {
            squared_distance(enemy.cell, at) <= 12 * 12
                && obs.entity_type(rules, enemy.entity_id).is_some_and(|ty| {
                    if ty.category == ObjectCategory::Building {
                        ty.is_base_defense && obs.visible_enemy_building_operational(
                            rules, enemy.entity_id)
                    } else {
                        (0..ty.weapon_record_count()).any(|slot| {
                            ty.weapon_at(slot).and_then(|name| rules.weapon(name))
                                .is_some_and(|weapon| !weapon.never_use
                                    && weapon.damage > 0)
                        })
                    }
                })
        })
}

/// An effect worth a longer walk can win, but its value must not erase
/// actual travel cost.  This is a deterministic *ranking*, not a probability
/// or a machine-learned win estimate.
fn spy_opportunity_rank(effect:i32,distance:i32)->i32 {
    effect.saturating_mul(100)
        .saturating_sub(distance.max(0).min(160).saturating_mul(3))
}

fn spy_liquidity_bonus(purpose:u8,credits:i32,recovering:bool,
    recent:Option<u64>,now:u64)->i32 {
    if purpose==23 && (credits<1500||recovering)
        &&recent.is_none_or(|at|now.saturating_sub(at)>=1800){4}else{0}
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap005_cash_infiltration_bonus_requires_our_own_liquidity_pressure(){
    assert_eq!(spy_liquidity_bonus(23,1499,false,None,100),4);
    assert_eq!(spy_liquidity_bonus(23,4000,true,None,100),4);
    assert_eq!(spy_liquidity_bonus(23,1500,false,None,100),0);
    assert_eq!(spy_liquidity_bonus(23,1000,true,Some(90),100),0);
    assert_eq!(spy_liquidity_bonus(21,1000,true,None,100),0);
    assert_eq!(spy_liquidity_bonus(2,1000,true,None,100),0);
}

fn spy_target_score(
    brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    target: &EnemyEntity, base: u8, tick: u64, from:(u16,u16),
) -> i32 {
    let distance=super::advance::cell_distance(from,target.cell);
    let Some(ty) = obs.object_type(rules, target.type_id) else {
        return spy_opportunity_rank(i32::from(base),distance);
    };
    let purpose = spy_purpose(rules, ty);
    // The power plant is valuable during an actual battery siege, not just
    // because there was a stalled push long ago. A vanished or unpowered
    // defensive grid is no reason to repeat a blackout instead of stealing
    // factory experience or a lab unlock.
    let needed_blackout=purpose==21&&obs.visible_enemy_entities().any(|enemy|{
        if !obs.visible_enemy_same_owner(enemy.entity_id,target.entity_id){return false;}
        let Some(gun)=obs.entity_type(rules,enemy.entity_id)else{return false;};
        if !gun.powered||!super::siege_counter::dangerous_battery(rules,gun)
            ||!obs.visible_enemy_building_operational(rules,enemy.entity_id){return false;}
        let reach=super::siege_counter::battery_reach(rules,gun);
        brain.asset_ops.clearance_gun(enemy.entity_id)
            ||brain.census.near_controllable_combat(enemy.cell,
                reach.saturating_add(10).clamp(14,64) as u16)
            ||(brain.siege_wait.is_some()
                &&obs.visible_enemy_house(target.entity_id)==brain.campaign_house
                &&brain.campaign_house.is_some())
    });
    let open_breach = (1..=5).contains(&purpose)
        && spy_open_breach(brain, rules, obs, target.cell);
    let recent=brain.spy_kind_recent.get(&purpose).copied();
    // In a real income shortage, a safe cash mission buys the next
    // production cycle. Never read the target house's hidden treasury or
    // claim a successful theft merely from Capture admission.
    let liquidity=spy_liquidity_bonus(purpose,obs.credits(),
        brain.director.recovering_income(),recent,tick);
    spy_opportunity_rank(spy_context_value(base,purpose,recent,tick,
        open_breach,needed_blackout).saturating_add(liquidity),distance)
}

/// The cells of the house's own buildings: the yard, the plants, the factories,
/// the defenses. A bridge or a garrison is only worth a unit near one of them.
fn home_cells(brain: &AssistBrain) -> impl Iterator<Item = (u16, u16)> + '_ {
    brain.census.home_cells.iter().copied()
}

/// Whether a unit's type is one the Capture click reaches: an engineer's by
/// `Engineer=` and a spy's by `Infiltrate=`.
fn walks_into_buildings_flags(traits: &super::census::Traits) -> bool {
    traits.engineer || traits.infiltrator
}

/// Whether any of `cells` is within `reach` cells (Chebyshev-independent, all
/// orders in this file use squared Euclidean distance) of `cell`.
fn within(cells: impl Iterator<Item = (u16, u16)>, cell: (u16, u16), reach: i32) -> bool {
    cells
        .into_iter()
        .any(|other| squared_distance(cell, other) <= reach * reach)
}

/// How many frames an engineer's walk goes before the ground under it is read
/// again, in frames: one second.
///
/// The `Capture` intent's own term is the whole walk (300 frames), which is the
/// right window for "do not issue the same order again" and the wrong one for
/// "do not look again". A tank that arrived halfway through a five-second walk
/// had nothing to interrupt it. One second is short enough to turn around and
/// long enough not to re-plan every frame.
const CAPTURE_RECHECK_FRAMES: u64 = 30;

/// How near an enemy unit has to stand to a capture target for the walk to look
/// like a gift rather than a job, in cells: the range of the weapons that shoot
/// infantry, near enough.
const CAPTURE_CLEAR_CELLS: i32 = 6;

/// How many bays the house has to hold before the oil derrick stops being the
/// capture that pays for the army.
///
/// A derrick is a refinery the house did not build. Two bays is where the
/// harvesters stop queueing at the one there is, and from there the enemy's
/// tech is worth more than another trickle.
const DERRICK_WORTH_REFINERIES: usize = 2;

/// How near an enemy unit has to stand to the engineer's walk for the walk to
/// look like a gift rather than a job, in cells: the range of the weapons that
/// shoot infantry, near enough.
const PATH_CLEAR_CELLS: i32 = 3;

/// How near an enemy building has to stand to the engineer's walk for the walk
/// to cross the base that owns it, in cells: one wall's thickness plus the gun
/// behind it — a building is not just itself, it is the ground its neighbours
/// cover.
const BASE_SKIRT_CELLS: i32 = 4;

/// Whether one of `cells` stands on the line from `from` to `to`, within
/// `radius` cells of it.
///
/// The target's own clearance is not the question the walk asks: an engineer
/// killed half-way there never arrives, and the building it was going to take
/// was never guarded at all.
pub(super) fn path_crosses(
    cells: &[(u16, u16)],
    from: (u16, u16),
    to: (u16, u16),
    radius: i32,
) -> bool {
    let clear = i64::from(radius * radius);
    let (x0, y0) = (i64::from(from.0), i64::from(from.1));
    let (x1, y1) = (i64::from(to.0), i64::from(to.1));
    let (dx, dy) = (x1 - x0, y1 - y0);
    let length = dx * dx + dy * dy;
    cells.iter().any(|(gx, gy)| {
        // The destination is where the walk ends, not something it crosses: the
        // building being taken is not cover it has to get past. A guard posted
        // *on* it is the target-clearance question, asked separately.
        if (*gx, *gy) == to {
            return false;
        }
        let (px, py) = (i64::from(*gx), i64::from(*gy));
        // The guard projected onto the walk, clamped to its two ends: a guard
        // behind the engineer or past the building is not on the way.
        let t = if length == 0 {
            0
        } else {
            (((px - x0) * dx + (py - y0) * dy) * 1024 / length).clamp(0, 1024)
        };
        let (cx, cy) = (x0 + dx * t / 1024, y0 + dy * t / 1024);
        let (ox, oy) = (px - cx, py - cy);
        ox * ox + oy * oy <= clear
    })
}

/// Which building an engineer should walk into.
///
/// In the order a player weighs it: the map's own building before the enemy's
/// (an oil derrick is income with no defence and no owner to answer), a
/// walk no gun covers before one that crosses fire, then what the building is
/// worth, and the nearer before the further. Ties by id, so the answer does
/// not depend on the order the entity store yields.
fn engineer_preference(
    rules: &RuleSet,
    obs: &Observation<'_>,
    targets: &[EnemyEntity],
    hostile: &BTreeSet<u64>,
    guards: &[(u16, u16)],
    structures: &[(u16, u16)],
    from: (u16, u16),
    short_of_income: bool,
) -> Option<EnemyEntity> {
    let clear = CAPTURE_CLEAR_CELLS * CAPTURE_CLEAR_CELLS;
    targets
        .iter()
        .filter_map(|target| {
            let ty = obs.object_type(rules, target.type_id)?;
            let owned = u8::from(hostile.contains(&target.entity_id));
            // A target inside a guard's reach, or one whose walk crosses a
            // guard's, is not a job but a gift: the engineer is worth more than
            // the walk, and a capture that never happens still costs the unit.
            // It is ranked, not refused — with nothing clear on offer, the walk
            // with the least fire on it is still the walk to take.
            let guarded = u8::from(
                guards
                    .iter()
                    .any(|cell| squared_distance(*cell, target.cell) <= clear)
                    || path_crosses(guards, from, target.cell, PATH_CLEAR_CELLS)
                    // A neutral derrick behind the enemy's yard is not closer
                    // than the same derrick in front of it: walking through a
                    // base is walking through its guns, and the base's guns are
                    // its buildings as much as the units standing among them.
                    || path_crosses(structures, from, target.cell, BASE_SKIRT_CELLS),
            );
            // Civilian economic objectives are not a suicide mission. If a
            // visible guard covers the route or prize, wait until the army or
            // escort clears it. Ordinary hostile captures retain their
            // existing risk ranking (and its measured tactical trade-offs).
            if guarded != 0 && owned != 0 {
                // A hostile lab/yard is valuable, but not valuable enough to
                // throw an unarmed engineer through a defended base. Wait for
                // the main army or escort to clear the route first.
                return None;
            }
            // **Clear ground first, then what it is worth, then the walk.**
            //
            // The risk is the first key because an engineer that walks into a
            // guard is both a wasted 500 credits and a capture that never
            // happens: a guarded target is only taken when nothing else is on
            // offer. That is also what makes the opening right — early on the
            // enemy's own buildings sit inside a base with its tanks in it,
            // and the derrick beside the base does not, so the engineer takes
            // the derrick and the economy it is, which is the capture that
            // pays for the next three.
            //
            // Then the worth: a captured Battle Lab or Construction Yard is
            // the enemy's tech — `HouseClass::Can_Build @ 0x004F7870` reads
            // the buildings the house holds, so a lab that is ours opens its
            // tree to us and a yard hands over the side. Nearness is last:
            // the nearest `Capturable=` building used to win every time, and
            // the nearest one is whatever the sweep of the map saw first.
            Some((
                (
                    // Clear ground first: an engineer that walks into a guard
                    // is a 500-credit gift and a wasted cycle, and no capture
                    // is worth that. The worth decides between two targets
                    // equally safe, and the walk between two equally good.
                    if owned==0 {0} else {guarded},
                    std::cmp::Reverse(capture_value(rules, ty, short_of_income)),
                    // An enemy-occupied oil well, hospital or civilian tech
                    // asset is still an economic/strategic map objective.
                    // Ownership must not turn it into a low-value target.
                    u8::from(!strategic_public_asset(ty)),
                    owned,
                    squared_distance(from, target.cell),
                    target.entity_id,
                ),
                *target,
            ))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, target)| target)
}

/// Public infrastructure remains strategically useful after another house
/// captures it. Use rules data rather than remembered neutral ownership: an
/// oil derrick still has ProduceCashAmount after the enemy takes it.
pub(super) fn strategic_public_asset(ty: &ObjectType) -> bool {
    public_capture_asset(ty) || ty.capturable && (ty.produce_cash_amount > 0 || ty.hospital
        || ty.unit_repair || ty.refinery || ty.radar
        || ty.super_weapon.is_some() || ty.super_weapon2.is_some()
        || (ty.category==ObjectCategory::Building && ty.tech_level<0
            && ty.power>0 && ty.factory_type().is_none()
            && !(0..ty.weapon_record_count()).any(|slot|ty.weapon_at(slot).is_some())))
}

/// Preserve a visible strategic public building from our own army's fire
/// when an engineer can actually take it in the near future. The native
/// action can be Damage for a healthy hostile building; it is still a legal
/// engineering operation and must not turn into a tank-demolition order.
///
/// Do not protect indefinitely a distant asset with no available engineer:
/// the ordinary push must remain able to finish an enemy base.
/// An engineer with a live primary Capture owns this building even when a
/// momentary dodge has replaced its latest tactical intent. This is the same
/// claim that the production/capture layers use, now visible to *all* guns.
/// A claimant must still exist and be legally able to capture the target;
/// an expired, killed or manually controlled engineer cannot freeze a match.
pub(super) fn engineer_claimed(
    rules: &RuleSet, obs: &Observation<'_>, census: &super::census::Census,
    tracked: &super::tracked::Tracker, target: EnemyEntity,
) -> bool {
    if !obs.is_cell_visible(target.cell.0, target.cell.1)
        || obs.object_type(rules, target.type_id).is_none_or(|ty| !ty.capturable)
    { return false; }
    census.ferry_capture_prizes.contains(&target.entity_id)
        || census.units.iter().any(|unit| {
        unit.traits.engineer && unit.controllable()
            && (super::safety::native_capture_target(obs,unit)==Some(target.entity_id)
                || (tracked.tasks.get(unit.entity_id).is_some_and(|job|
                    job.kind==JobKind::Engineer && job.target==Some(target.entity_id))
                    && obs.can_take_building(rules, unit.entity_id, target.entity_id)
                    && super::safety::specialist_approach_safe(rules,obs,unit.entity_id,target.entity_id)))
    })
}

/// A spy's *actual* infiltration is also a preserve-whole objective. It
/// is not an engineer ownership claim: a spy receives an infiltration effect
/// without transferring the building to our house. Only an alive, controllable
/// spy with an observed native Capture or a live specialist job has a claim.
/// A promising spyable building by itself cannot freeze the attack army.
fn spy_claim_matches(job:Option<u64>,native:Option<u64>,
    primary:Option<u64>,target:u64,can_take:bool)->bool {
    (job==Some(target)&&can_take)
        || (native==Some(target)&&primary==Some(target))
}

fn spy_infiltration_reserved(rules:&RuleSet,obs:&Observation<'_>,
    census:&super::census::Census,tracked:&super::tracked::Tracker,
    target:EnemyEntity)->bool {
    if !obs.is_cell_visible(target.cell.0,target.cell.1)
        || !obs.object_type(rules,target.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Building && !obs.owns_object(target.entity_id))
    {return false;}
    census.units.iter().filter(|unit|unit.traits.spy&&unit.controllable())
        .any(|unit|{
            let job=tracked.tasks.get(unit.entity_id)
                .filter(|job|job.kind==JobKind::Spy)
                .and_then(|job|job.target);
            let native=(unit.mission.known()==Some(MissionType::Capture))
                .then(||obs.own_destination_object(unit.entity_id)).flatten();
            let primary=match tracked.primary_goal(unit.entity_id){
                Some(Goal::Capture{target})=>Some(target),_=>None,
            };
            // The bare native mission may persist after a stalled agent's
            // tracker job was explicitly released. Only a matching live
            // job or matching tracked primary can hold the prize intact.
            spy_claim_matches(job,native,primary,target.entity_id,
                obs.can_take_building(rules,unit.entity_id,target.entity_id))
        })
}

/// A *live* joint clearance/breach/screen keeps its selected prize intact
/// until the operation succeeds or releases its members. The joint director
/// owns its deadline; this is a read-only veto for unrelated attack issuers.
/// Once it withdraws, normal offensive selectors can use the same target.
fn specialist_detour_live(now:u64,progress:u64,deadline:u64)->bool {
    now<deadline&&now.saturating_sub(progress)<300
}

fn joint_prize_matches(prize:Option<u64>,target:u64,visible:bool,
    capturable:bool,owned:bool)->bool {
    prize==Some(target)&&visible&&capturable&&!owned
}

pub(super) fn active_capture_prize(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,target:EnemyEntity)->bool {
    if reclamation_reserved(rules,obs,&brain.census,&brain.tracked,target) {
        return true;
    }
    // A bounded detour is already a real specialist approach, even before
    // the native Capture mission becomes available. It must not be blown up
    // by our other guns while the engineer/spy walks around visible danger.
    // One unmoving or invalid specialist cannot create an eternal ceasefire.
    let ferry=obs.object_type(rules,target.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Building&&ty.capturable)
        &&obs.is_cell_visible(target.cell.0,target.cell.1)
        &&!obs.owns_object(target.entity_id)
        &&brain.specialist_shuttles.values().any(|trip|
            trip.capture_prize(obs)==Some(target.entity_id));
    let approaching=obs.is_cell_visible(target.cell.0,target.cell.1)
        &&brain.specialist_waypoints.iter().any(|(&actor,&(site,_,_,progress,end))|
            site==target.entity_id &&specialist_detour_live(obs.tick(),progress,end)
                &&brain.census.unit(actor).is_some_and(|u|
                    u.controllable()&&(u.traits.engineer||u.traits.spy))
                &&obs.can_take_building(rules,actor,target.entity_id));
    ferry || approaching || joint_prize_matches(brain.joint_ops.prize(),target.entity_id,
        obs.is_cell_visible(target.cell.0,target.cell.1),
        obs.object_type(rules,target.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Building&&ty.capturable),
        obs.owns_object(target.entity_id))
}


#[cfg(all(test, tests_sim_p_s))]
#[test]
fn rc12_r4_joint_prize_hold_requires_live_visible_unowned_capture_site() {
    assert!(joint_prize_matches(Some(42),42,true,true,false));
    assert!(!joint_prize_matches(None,42,true,true,false));
    assert!(!joint_prize_matches(Some(42),43,true,true,false));
    assert!(!joint_prize_matches(Some(42),42,false,true,false));
    assert!(!joint_prize_matches(Some(42),42,true,false,false));
    assert!(!joint_prize_matches(Some(42),42,true,true,true));
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn rc12_r4_spy_infiltration_reservation_requires_a_real_current_claim() {
    assert!(spy_claim_matches(Some(10),None,None,10,true));
    assert!(spy_claim_matches(None,Some(10),Some(10),10,false));
    assert!(!spy_claim_matches(Some(11),None,None,10,true));
    assert!(!spy_claim_matches(Some(10),None,None,10,false));
    assert!(!spy_claim_matches(None,Some(10),None,10,true));
    assert!(!spy_claim_matches(None,None,None,10,true));
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn rc12_r4_specialist_waypoint_cannot_hold_building_after_stall_or_expiry() {
    assert!(specialist_detour_live(299,0,900));
    assert!(!specialist_detour_live(300,0,900));
    assert!(specialist_detour_live(1199,1000,1200));
    assert!(!specialist_detour_live(1200,1000,1200));
    // Only actual movement progress can advance this timestamp.
    assert!(specialist_detour_live(1000,950,1350));
}

pub(super) fn reclamation_reserved(
    rules: &RuleSet, obs: &Observation<'_>,
    census: &super::census::Census, tracked: &super::tracked::Tracker,
    target: EnemyEntity,
) -> bool {
    // Protect *every* rule-capturable enemy building with an active engineer
    // mission: enemy-owned civilian tech, factories and captured laboratories
    // included. The previous public-only filter allowed friendly tanks to
    // destroy a lab while its engineer was already inside the last approach.
    if engineer_claimed(rules, obs, census, tracked, target)
        || spy_infiltration_reserved(rules,obs,census,tracked,target) { return true; }
    let Some(ty) = obs.object_type(rules, target.type_id) else { return false; };
    if !obs.is_cell_visible(target.cell.0, target.cell.1) {return false;}
    // Public map identity is independent of ownership and temporary
    // scenario capture settings. Military factories still require a claim.
    if public_map_technology(ty) {return true;}
    if !ty.capturable {return false;}
    // A defenceless foreign yard, barracks, factory or battle lab is a new
    // production tree, not disposable rubble. Protect strategic capturable
    // buildings BEFORE an engineer happens to acquire a Capture intent.
    // This also protects harmless enemy-owned former neutral tech structures.
    if !tracked.capture_purchase_live(obs.tick(),target.entity_id) {
        return false;
    }
    // A hypothetical future capture is not an indefinite ceasefire. The old
    // fallback protected this prize whenever *any* other enemy existed, even
    // if nobody could buy/reach an engineer. Preserve a real active claim
    // above, or a nearby free engineer with a currently safe legal approach.
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    if !super::site_risk::capture_site_safe(census,rules,obs,target.entity_id,&visible) {
        return false;
    }
    if tracked.capture_purchase_live(obs.tick(),target.entity_id) {
        return super::build::all_class_types(rules,obs,ObjectCategory::Infantry)
            .any(|(engineer,_)|engineer.engineer
                && obs.can_build(rules,engineer,false)!=CanBuild::No
                && obs.has_producer(rules,engineer)
                && engineer_recruitment_route(rules,obs,engineer,&target,&visible));
    }
    // A free engineer is not yet a reservation. Orders::captures executes
    // before the normal attack planner, so a legal live assignment will
    // already have claimed its actual target. No indefinite global ceasefire.
    false

}

/// What a building is worth to the house that captures it, in the same
/// categories the rules write down. [`infiltration_value`] is the spy's answer
/// to the same question through `Infiltrate=`; this is the engineer's through
/// `Engineer=`, and the two differ because the prizes differ: a spy walks out
/// with an effect, an engineer walks out owning the building.
///
/// The ranking is what `HouseClass::Can_Build` reads, not a list of names: a
/// captured building is a building the house holds, so a lab unlocks what a lab
/// unlocks and a yard unlocks a side. The map's own buildings unlock nothing
/// but they pay. Abandoned capturable yards and factories outrank another
/// derrick when engineers can reach them safely, because they unlock tech.
fn capture_value(rules: &RuleSet, ty: &ObjectType, short_of_income: bool) -> u8 {
    // A captured yard or production building is an entire additional tech
    // branch, especially when it belongs to another side. A rich player
    // should not send every available engineer to yet another oil derrick
    // while an abandoned, undefended Construction Yard stands beside it.
    if ty.build_const_eligible() { return 10; }
    if ty.factory_type().is_some() { return 9; }
    if rules.build_tech_types.iter().any(|name| *name == ty.id) { return 8; }
    if strategic_public_asset(ty) { return if short_of_income { 8 } else { 7 }; }
    let built = built_capture_value(rules, ty);
    if built > 0 {
        return built;
    }
    if short_of_income {
        // A building in none of the lists, so one this house could never have
        // built itself — the oil derrick above all — for as long as the house
        // still has fewer bays than the derrick stands in for.
        //
        // while the house still has fewer bays than the derrick stands in for.
        //
        // A derrick is a refinery the house did not build: `[GAOREP]
        // Prerequisite=GATECH,PROC,GACNST` in the retail data, so the credits
        // it pays are credits that did not have to pass the tech tree, and
        // the opening is exactly when the house cannot afford to pass it. So
        // for those few minutes it outranks what the enemy built, including
        // the bays and the plants of the base holding it: two credits a second
        // at home is what pays for the army that takes the lab afterwards.
        // Once the bays stand, the enemy's tech is the prize again. The six
        // is the point: while the bays are missing the derrick is placed
        // above the tech, not beside it, because it is the credits that pay
        // for the army that walks into the lab afterwards.
        6
    } else {
        // Income the house never built a bay for, and — because nobody
        // defends it — the capture an engineer is most likely to walk home
        // from.
        3
    }
}

/// What a building this house could have built itself is worth: zero for one
/// in none of the build lists, which is what makes it the map's own.
///
/// The ranking is what `HouseClass::Can_Build @ 0x004F7870` reads, not a list
/// of names: a captured building is a building the house holds, so a lab
/// unlocks what a lab unlocks and a yard hands over a side. Zero is the
/// derrick's answer, and the derrick is an income the tree never offered.
fn built_capture_value(rules: &RuleSet, ty: &ObjectType) -> u8 {
    if ty.build_const_eligible()
        || rules.build_tech_types.iter().any(|name| *name == ty.id)
        || ty.super_weapon.is_some()
        || ty.super_weapon2.is_some()
    {
        5
    } else if rules.build_weapons_types.iter().any(|name| *name == ty.id) || ty.resource_destination
    {
        4
    } else if rules.build_barracks_types.iter().any(|name| *name == ty.id) || ty.radar {
        3
    } else if rules.build_power_types.iter().any(|name| *name == ty.id) {
        2
    } else {
        0
    }
}

/// Put every idle combat unit no team has taken on area guard where it stands.
pub(super) fn forces(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let tick = obs.tick();
    if tick%15!=0 {return;}
    // Forget the units the house no longer has, so the memory stays bounded by
    // the army and a recycled id cannot inherit an old order.
    if tick%60==0 {
        let ids:BTreeSet<_>=brain.census.units.iter().map(|u|u.entity_id).collect();
        brain.tracked.retain(&ids);
    }
    if !brain.census.units.iter().any(|unit| unit.traits.combat) {
        return;
    }
    // The army's holding list: one definition of "who guards the base", from
    // the same object that answers "who attacks". It is wider than the fist,
    // and that width is the lesson from wiring it to the fist's members: the
    // guards went with the spawned units and the match stopped finishing.
    // When the base is under attack the guards converge on the attack instead of
    // holding the cell they were built beside.
    //
    // The user's report: "基地挨打的时候有很多士兵还是在发呆，因为基地会越来越大，
    // 所以发呆的越来越多". A base grows past the guard's reach, so a soldier on the
    // far side of it never sees the fight at the gate and `Guard` keeps him where
    // he stands for the whole match. `base_under_threat` is already the house's
    // answer for "the enemy is close enough that the army belongs at home", so
    // the same answer aims them.
    let threatened = super::advance::threatened_cell(&brain.census);
    let guards = super::army::Army::guards(&brain.census);
    let mut issued = 0;
    for unit in &guards {
        if issued >= FORCE_ORDERS_PER_FRAME {
            break;
        }
        // A unit already given this frame's order — a step out of a shell — is
        // not told to guard where it was standing.
        if ordered_this_frame(out, unit.entity_id)
            || !brain.census.available(unit)
            || brain.census.detached.contains(&unit.entity_id)
            || brain.tracked.tasks.get(unit.entity_id).is_some()
            || brain.tracked.held(tick,unit.entity_id)
            || brain.tracked.paused_override(unit.entity_id).is_some()
            || super::advance::siege_member(brain,tick,unit.entity_id)
            || (brain.blackout.is_some() && brain.squads.squad(super::squads::Role::Attack)
                .is_some_and(|s|s.members.contains(&unit.entity_id)))
            || super::advance::ordinary::member(brain, unit.entity_id)
            || brain.specialist_shuttles.contains_key(&unit.entity_id)
            || brain.maritime.tasks.contains_key(&unit.entity_id)
            || super::siege_counter::fixed_wing_actor(rules,obs,unit.entity_id)
            || unit.traits.suicide
            || super::doctrine::actor_duty(rules,obs,unit.entity_id)
                == Some(super::doctrine::Duty::BombPlanter)
            || brain.joint_ops.reserves(unit.entity_id)
            || brain.crate_claims.contains_key(&unit.entity_id)
            || brain.crate_returns.contains_key(&unit.entity_id)
        {
            continue;
        }
        if brain.recon.sweeping(unit.entity_id) {continue;}
        // A unit that is already holding or fighting is doing exactly this, and
        // its mission owns it: a second Guard would cancel the fight.
        if holds_or_fights(unit.mission)
            || obs.destination(unit.entity_id).is_some()
            || obs.own_destination_object(unit.entity_id).is_some()
            || obs.attack_target(unit.entity_id).is_some()
            || matches!(unit.mission.known(),Some(MissionType::AttackMove|MissionType::Enter
                |MissionType::Unload|MissionType::Capture|MissionType::Sleep|MissionType::Repair))
        {continue;}
        // The advance step owns a unit it is pushing: a guard here would pull
        // it back out of the push.
        if brain.tracked.stands(tick, unit.entity_id, PUSHING) {
            continue;
        }
        let local_threat=threatened.filter(|cell|
            squared_distance(unit.cell,*cell)<=24*24);
        if local_threat.is_none() && matches!(unit.mission.known(),
            Some(MissionType::Guard|MissionType::AreaGuard)) {continue;}
        let goal=match local_threat {
            Some(cell)=>Goal::GuardAt{cell},
            None=>Goal::Guard,
        };
        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            unit.entity_id,TrackedKind::Guard,None,None,goal) {
            brain.tracked.forget_primary(unit.entity_id);
            issued += 1;
        }
    }
}

/// How near a hostile has to be before a soldier takes its deployed position,
/// and how far it has to be before it gives the position up, in cells.
///
/// Deploying is a weapon change and a movement stop — `DeployFire=` swaps the
/// primary for the deployed one — so it is worth taking when the fight has
/// arrived, not when it is a rumour across the map.
///
/// The two numbers are deliberately different. One radius for both made the
/// soldier sit and stand at almost the same distance, and `6` sat right on top
/// of the reach the deployed gun covers, so a hostile pacing between five and
/// seven cells had it kneeling and rising forever — and a soldier mid-animation
/// is a soldier with its gun silent, which is why a dug-in position sometimes
/// shot and sometimes did not. The gap is the dead band: nothing inside
/// [`DEPLOY_RANGE_CELLS`] changes the pose until it is outside
/// [`UNDEPLOY_RANGE_CELLS`].
const DEPLOY_RANGE_CELLS: i32 = 6;
const UNDEPLOY_RANGE_CELLS: i32 = 10;

/// How many toggles one frame carries. The D key is a click like any other,
/// and a frame that spends its budget on soldiers standing up has none left
/// for the orders that move them.
const DEPLOYS_PER_FRAME: usize = 4;

/// How long a soldier is left alone after the D key is [`TrackedKind::term`]'s
/// answer now: the deploy animation, and the command's round trip.

/// The D key on the soldiers that fight better deployed: `DeployFire=yes`.
///
/// `[E1]` and `[GGI]` carry it with `Deployer=yes`, and what it buys is the
/// deployed weapon — a GI's sandbag posture, a Guardian GI's missiles — at the
/// price of not moving. A player presses D when the enemy is in front of the
/// soldier, which is what the range above is.
///
/// The command toggles (`None → Deploying`, `Deployed → Undeploying`, and a
/// no-op mid-transition), so it is only issued on the edge: a soldier that is
/// already down stays down, and one that is standing stays up. Issuing it
/// every frame would walk them in and out of the pose, and a deployed soldier
/// that never stands up is a soldier that never takes ground.
pub(super) fn deploy(brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox) {
    let tick = obs.tick();
    // Forget the soldiers the house no longer has, so a recycled id cannot
    // inherit another soldier's pose.
    let live: BTreeSet<u64> = brain
        .census
        .units
        .iter()
        .map(|unit| unit.entity_id)
        .collect();
    // What each lost unit was last told to do. A unit the house no longer has is
    // a death, and this is the only honest "what was it doing when it died" —
    // the wishlist's "送死", counted by the order it was carrying rather than
    // reconstructed from a per-type diff.
    let lost = brain.tracked.retain(&live);
    for (id, kind) in &lost {
        let what = kind.map_or("none".to_owned(), |kind| format!("{kind:?}"));
        log::info!("auto play: lost {id} while carrying {what}");
    }
    // Collected before anything is written: the toggle has to be recorded
    // against the soldier, and the ledger is borrowed while it is read.
    // An old sighting cannot justify activating a permanent area hazard.
    // Only truly visible enemy positions may trigger an infantry deploy.
    let raw_actors: BTreeSet<_> = out.commands.iter()
        .filter_map(super::factory_handoff::command_actor)
        .chain(out.attachments.iter().map(|request| request.actor)).collect();
    let wanted: Vec<(u64, i32)> = brain
        .census
        .units
        .iter()
        .filter(|unit| autonomous_pose_available(brain, unit, out, &raw_actors)
            && !brain.safety.reserved(rules, obs, unit)
            && !super::advance::decisive_member(brain,tick,unit.entity_id))
        .map(|unit| {
            // Only distances through the outer edge of the hysteresis matter.
            // Search local visible buckets, not the first 256 storage rows.
            let distance = obs.nearest_visible_enemy_sq(unit.cell, UNDEPLOY_RANGE_CELLS as u16)
                .map_or(i32::MAX, |d| d as i32);
            (unit.entity_id, distance)
        })
        .collect();
    let mut issued = 0;
    for (entity_id, distance) in wanted {
        if issued >= DEPLOYS_PER_FRAME {
            break;
        }
        // The filter above applies to every actor, not just ordinary fronts.
        // Recovery and specialist execution own their own native transitions.
        let deployed = obs.is_deployed(entity_id);
        let radiation = obs.entity_type(rules,entity_id)
            .is_some_and(|ty| super::doctrine::radiation_deploy_radius(rules,ty) > 0);
        let unsafe_radiation = radiation
            && obs.object_cell_and_type(entity_id).is_some_and(|(cell,_)|
                !super::doctrine::radiation_deploy_safe(rules,obs,entity_id,cell));
        // Undeploy immediately when allies enter the affected area; refuse to
        // turn a safe infantry screen into an irradiated friendly formation.
        // Residual radiation can linger: prevent exposure before deployment.
        let down = if unsafe_radiation {
            if deployed { Some(false) } else { None }
        } else { pose_to_take(deployed, distance) };
        let Some(down) = down else { continue; };
        log::debug!(
            "auto play: deploy {} -> {} nearest={}",
            entity_id,
            if down { "dug in" } else { "standing" },
            distance
        );
        // The toggle's own term is the deploy animation, and `Is_Deployed`
        // only follows it — so until then the soldier still reads as standing
        // and would be toggled straight back up. L4 refuses the second press.
        if !brain
            .tracked
            .admits(tick, entity_id, TrackedKind::Deploy, None, None)
        {
            continue;
        }
        out.command(Command::ToggleInfantryDeploy { entity_id });
        brain
            .tracked
            .record(tick, entity_id, TrackedKind::Deploy, None, None);
        issued += 1;
    }
}

/// The pose the soldier should take, or `None` for "leave it as it is".
///
/// Down when the fight is here, up only once it is clearly gone, and nothing in
/// between changes anything: that gap is the dead band. One radius for both
/// made a hostile pacing between the two kneel and rise the soldier forever, and
/// a soldier mid-animation is a soldier whose gun is silent.
fn pose_to_take(deployed: bool, distance: i32) -> Option<bool> {
    let down = distance <= DEPLOY_RANGE_CELLS * DEPLOY_RANGE_CELLS;
    let up = distance > UNDEPLOY_RANGE_CELLS * UNDEPLOY_RANGE_CELLS;
    match (deployed, down, up) {
        (false, true, _) => Some(true),
        (true, _, true) => Some(false),
        _ => None,
    }
}

/// A direct D-key command cannot be a second issuer for a specialist or
/// native service mission. This protects entry even before the native mission
/// has started, and protects native entry even if its ledger has expired.
fn autonomous_pose_available(
    brain: &AssistBrain, unit: &super::census::Unit, out: &Outbox,
    raw_actors: &BTreeSet<u64>,
) -> bool {
    unit.traits.deployer && unit.controllable()
        && !unit.in_service()
        && brain.tracked.tasks.get(unit.entity_id).is_none()
        && !out.ordered_this_frame(unit.entity_id)
        && !raw_actors.contains(&unit.entity_id)
}

/// Whether the object is already walking or fighting, so re-tasking it would
/// cancel something.
///
/// `Move` is here because a unit the house is still walking somewhere is not
/// idle, and replacing that move with a guard would stop it half-way. `Attack`
/// is here because a second order would cancel the fight.
///
/// `AreaGuard` is deliberately **not** here, and used to be. Every unit a
/// scenario spawns for the player starts on area guard, and treating that as
/// "busy" left the whole opening force standing in the yard for the whole
/// match: the brain never gave it a job because the mission it was born with
/// said it had one. A guard is the posture to *replace*, not a reason to leave
/// a unit alone — the intent table ([`super::tracked`]) is what stops it being
/// re-issued every frame.
fn holds_or_fights(mission: MissionId) -> bool {
    [MissionType::Attack, MissionType::Move]
        .into_iter()
        .any(|kind| mission == MissionId::from_known(kind))
}

/// A harvester is part of the economy, not a disposable scout. Only a real,
/// *currently visible* enemy able to damage the miner permits interrupting
/// the native Harvest/Return/Unload cycle. This reads the same fog-filtered
/// enemy census as every other tactical decision.
const MINER_DANGER_CELLS: i32 = 8;
const MINER_FIELD_SAFETY_CELLS: i32 = 10;
const MINER_ESCAPE_FRAMES: u64 = 210;
const MINER_ESCAPE_PER_FRAME: usize = 2;

fn miner_in_danger(
    rules: &RuleSet, obs: &Observation<'_>,
    enemy_id: u64, enemy_cell: (u16,u16), miner_id: u64,
    miner_cell: (u16,u16),
) -> bool {
    obs.is_cell_visible(enemy_cell.0, enemy_cell.1)
        && squared_distance(enemy_cell, miner_cell) <= MINER_DANGER_CELLS * MINER_DANGER_CELLS
        && obs.can_hurt(rules, enemy_id, miner_id)
}

/// Find a safe *walkable* staging cell beside a refinery. The refinery's
/// footprint itself is an invalid Move destination; clicking it to evade an
/// enemy causes a miner to collide with its own bay forever.
fn safe_miner_post(
    obs: &Observation<'_>, zone: MovementZone,
    miner: (u16,u16), home: &[(u16,u16)],
    visible_threats: &[(u16,u16)],
) -> Option<(u16,u16)> {
    let mut posts = Vec::new();
    for &anchor in home {
        for ring in 3i32..=6 {
            for dy in -ring..=ring {
                for dx in -ring..=ring {
                    if dx.abs().max(dy.abs()) != ring { continue; }
                    let (Ok(x),Ok(y)) = (
                        u16::try_from(i32::from(anchor.0)+dx),
                        u16::try_from(i32::from(anchor.1)+dy),
                    ) else { continue; };
                    let cell = (x,y);
                    if obs.is_ground_walkable(x,y)
                        && obs.can_reach(zone, miner, cell)
                        && visible_threats.iter().all(|&enemy| {
                            squared_distance(enemy,cell) > MINER_DANGER_CELLS * MINER_DANGER_CELLS
                        })
                    {
                        posts.push(cell);
                    }
                }
            }
        }
    }
    posts.into_iter().min_by_key(|&cell| (squared_distance(cell,miner), cell))
}

/// Store sightings rather than following hidden enemy IDs. When the old
/// position is observed clear, that evidence immediately removes the site.
pub(super) fn observe_mining_territory(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>) {
    let now=obs.tick();
    if now%30!=0 {return;}
    let mut current=BTreeSet::new();
    for e in obs.visible_enemy_entities() {
        let Some(ty)=obs.object_type(rules,e.type_id) else {continue;};
        if ty.category!=ObjectCategory::Building {continue;}
        let infrastructure=ty.build_const_eligible() || ty.factory_type().is_some()
            || ty.resource_destination || ty.power>0;
        let armed=super::advance::weapon_range_cells(rules,ty,false);
        if !infrastructure && armed==0 {continue;}
        let radius=if infrastructure {14}else{armed.clamp(6,18)+2};
        current.insert(e.entity_id);
        brain.mining_hostile_sites.insert(e.entity_id,(e.cell,radius,now));
    }
    brain.mining_hostile_sites.retain(|id,(cell,_,seen)|
        current.contains(id) || (!obs.is_cell_visible(cell.0,cell.1)
            && now.saturating_sub(*seen)<9000));
}

pub(super) fn hostile_mining_ground(brain:&AssistBrain,cell:(u16,u16))->bool {
    brain.mining_hostile_sites.values().any(|(at,radius,_)|
        cell_distance(*at,cell)<=*radius)
        || brain.mine_incidents.values().any(|(at,_)|cell_distance(*at,cell)<=8)
}

/// Keep the economic survey, mobile refineries and expansion on the same
/// quarantine as ordinary ore trucks, without changing unrelated ferry posts.
pub(super) fn economic_ground_blocked(brain:&AssistBrain,cell:(u16,u16))->bool {
    hostile_mining_ground(brain,cell)
        ||(super::p3_economy_enabled()&&brain.mining.raid_at(cell))
}

fn mining_leg_safe(brain:&AssistBrain,obs:&Observation<'_>,zone:MovementZone,
    from:(u16,u16),to:(u16,u16),guns:&[super::safety::Envelope])->bool {
    obs.is_cell_in_playfield(to.0,to.1) && obs.can_reach(zone,from,to)
        && !hostile_mining_ground(brain,to)
        && !brain.mining.raid_at(to)
        && brain.mining.raid_leg(from,to)
        && super::safety::safe_leg(guns,from,to,true)
        && brain.mining_hostile_sites.values().all(|(at,radius,_)|
            if cell_distance(from,*at)<=*radius {
                cell_distance(to,*at)>cell_distance(from,*at)
            } else {!super::tactics::path_enters_control_box(from,to,*at,*radius)})
}

/// An Enslaves= mobile producer is a refinery that must be placed *beside*
/// ore, not a normal harvester. This is the rule-driven version of the Yuri
/// Slave Miner: the deployed type has ResourceDestination= and spawns the
/// actual worker infantry. The original UnitClass::Mission_Harvest (0x73E5E9)
/// only services its slave manager; it does not walk the chassis to ore.
fn mobile_slave_refinery<'r>(rules: &'r RuleSet, ty: &ObjectType) -> Option<&'r ObjectType> {
    if ty.category != ObjectCategory::Vehicle || !ty.resource_gatherer
        || ty.enslaves.is_none() { return None; }
    let building = rules.object(ty.deploys_into.as_deref()?)?;
    (building.resource_destination && building.enslaves.is_some()).then_some(building)
}

/// A depleted deployed slave refinery may move; do not pack a productive one
/// to chase a slightly richer patch. `distance` is to another known seam.
fn slave_relocation_worthwhile(local: u32, remote: u32, distance: i32, scan: i32) -> bool {
    local < 6 && remote >= 20 && remote > local.saturating_mul(3)
        && distance > scan
}

/// Find a truly deployable and reachable post near an *observed* ore cluster.
/// The slave scan is read from the active rules, allowing mods to change the
/// radius. A rich ore patch's centre may itself be covered by ore and unable
/// to accept the mine's building footprint; search its fringe instead.
fn slave_work_site(
    brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    miner: u64, from: (u16,u16), ty: &ObjectType,
) -> Option<(u16,u16)> {
    let building = mobile_slave_refinery(rules, ty)?;
    let scan = (rules.general.slave_miner_slave_scan / 256).clamp(4, 20);
    let space = super::terrain::Space::read(
        obs, rules, &brain.census.home_cells, brain.census.base_cell);
    let patches = brain.ore_scan.as_ref()?.patches.as_slice();
    // Prefer substantial, reachable deposits, but do not send a miner across
    // the map for an exhausted two-tile vein. A candidate's eventual footprint
    // and the whole route are checked against native movement/admission.
    let mut prospects: Vec<_> = patches.iter().copied()
        .filter(|p| p.stock >= 6
            && super::advance::cell_distance(from, p.cell) <= super::ore::REMOTE_WORK_CELLS
            && space.ground_at(p.cell).buildable()
            && !economic_ground_blocked(brain,p.cell))
        .collect();
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let guns=super::safety::envelopes(rules,obs,miner,&visible,true);
    prospects.sort_by_key(|p| (super::advance::cell_distance(from,p.cell)/12,
        std::cmp::Reverse(p.stock),super::advance::cell_distance(from,p.cell),p.cell));
    for patch in prospects.into_iter().take(20) {
        // Do not stack several worker factories on a small seam that already
        // has a working Enslaves= refinery. Large fields may support more.
        let serviced = brain.census.units.iter().any(|unit| {
            obs.object_type(rules, unit.type_id).is_some_and(|t|
                t.category == ObjectCategory::Building && t.resource_destination
                    && t.enslaves.is_some()
                    && super::advance::cell_distance(unit.cell, patch.cell) <= scan)
        });
        if serviced && patch.stock < 80 { continue; }
        // Another mobile mine already has a committed post at this seam.
        // Do not send a second one into the same foundation and then blame
        // native deployment when the first one unfolds there.
        if brain.slave_sites.iter().any(|(id, (site, _, _))|
            *id != miner && super::advance::cell_distance(*site, patch.cell) <= scan)
        { continue; }
        for ring in 0i32..=scan {
            for dy in -ring..=ring {
                for dx in -ring..=ring {
                    if dx.abs().max(dy.abs()) != ring { continue; }
                    let (Ok(x),Ok(y)) = (
                        u16::try_from(i32::from(patch.cell.0) + dx),
                        u16::try_from(i32::from(patch.cell.1) + dy),
                    ) else { continue; };
                    let site = (x,y);
                    if brain.slave_rejected.contains_key(&site)
                        || !obs.is_cell_in_playfield(x,y)
                        || !space.ground_at(site).buildable()
                        || !obs.is_ground_walkable(x,y)
                        || brain.census.enemies.iter().any(|enemy|
                            obs.is_cell_visible(enemy.cell.0,enemy.cell.1)
                            && super::squared_distance(enemy.cell,site) <= 12*12)
                        || !obs.deploy_admits_at(rules, miner, building, site)
                        || !mining_leg_safe(brain,obs,ty.movement_zone,from,site,&guns)
                    { continue; }
                    return Some(site);
                }
            }
        }
    }
    None
}

/// Two-stage economic mission: Move to a legal slave-refinery plot, then
/// Deploy. Distinguish it from both MCV expansion and normal ore Harvest.
/// Keep the destination sticky while driving; abort a genuinely stalled or
/// newly blocked plot instead of selecting a different one every frame.
pub(super) fn slave_miners(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    if !obs.production_enabled() || !obs.forces_enabled() { return; }
    let now = obs.tick();
    brain.slave_rejected.retain(|_,until| *until > now);
    let mobiles: Vec<_> = brain.census.units.iter()
        .filter(|unit| unit.orderable && unit.controllable() && !unit.in_service())
        .filter(|unit| obs.object_type(rules, unit.type_id)
            .is_some_and(|ty| mobile_slave_refinery(rules, ty).is_some()))
        .map(|unit| (unit.entity_id, unit.cell, unit.type_id))
        .collect();
    brain.slave_sites.retain(|id,_| mobiles.iter().any(|unit| unit.0 == *id));
    for (id, cell, type_id) in mobiles.into_iter().take(3) {
        if out.ordered_this_frame(id)
            || brain.miner_avoid_until.get(&id).is_some_and(|until| *until > now)
        { continue; }
        let Some(ty) = obs.object_type(rules, type_id) else { continue; };
        let Some(building) = mobile_slave_refinery(rules, ty) else { continue; };
        if let Some((site, last, progress)) = brain.slave_sites.get(&id).copied() {
            let visible:Vec<_>=obs.visible_enemy_entities().collect();
            let guns=super::safety::envelopes(rules,obs,id,&visible,true);
            if !mining_leg_safe(brain,obs,ty.movement_zone,cell,site,&guns) {
                brain.slave_sites.remove(&id);
                brain.slave_rejected.insert(site,now.saturating_add(1200));
                stand_miner_down(brain,rules,obs,out,id,cell,ty.movement_zone,&guns);
                continue;
            }
            if cell == site && obs.deploy_site_admits(rules, id, building) {
                if issue(brain, out, rules, obs, id, Goal::Deploy) {
                    log::info!("auto play: slave refinery {id} deploys at {site:?}");
                }
                // Native transformation is the confirmation; it removes this
                // vehicle from the mobile list on the following frame.
                continue;
            }
            let progress = if cell != last { now } else { progress };
            if now.saturating_sub(progress) >= 300
                || !obs.can_reach(ty.movement_zone, cell, site)
                || (cell == site && !obs.deploy_site_admits(rules, id, building)
                    && now.saturating_sub(progress) >= 150)
            {
                brain.slave_sites.remove(&id);
                brain.slave_rejected.insert(site, now.saturating_add(1200));
                log::debug!("auto play: slave refinery {id} rejects stalled site {site:?}");
            } else {
                brain.slave_sites.insert(id, (site, cell, progress));
                if obs.destination(id) == Some(site) { continue; }
                if obs.destination(id).is_some() { continue; }
                // Reissue only when the native mission has actually stopped.
                issue(brain, out, rules, obs, id, Goal::Move { cell: site });
                continue;
            }
        }
        // Another task may have just moved the miner out of observed danger.
        if obs.destination(id).is_some() { continue; }
        if let Some(site) = slave_work_site(brain, rules, obs, id, cell, ty) {
            let goal = if site == cell { Goal::Deploy } else { Goal::Move { cell: site } };
            if issue(brain, out, rules, obs, id, goal) {
                brain.slave_sites.insert(id, (site, cell, now));
                log::info!("auto play: slave refinery {id} assigned safe mineral site {site:?}");
            }
        }
    }
    // A depleted *deployed* slave mine should be allowed to move to a new
    // known safe patch. The native can_repack gate is final authority; never
    // pack another type of refinery, a still productive mine, or a structure
    // held by the player's control groups.
    if now < brain.slave_pack_after { return; }
    let scan = (rules.general.slave_miner_slave_scan / 256).clamp(4, 20);
    for unit in &brain.census.units {
        if !unit.orderable || !unit.controllable() { continue; }
        let Some(ty) = obs.object_type(rules, unit.type_id) else { continue; };
        if ty.category != ObjectCategory::Building || !ty.resource_destination
            || ty.enslaves.is_none()
            || !ty.undeploys_into.as_deref()
                .and_then(|name| rules.object(name))
                .is_some_and(|mobile| mobile_slave_refinery(rules, mobile).is_some())
            || !obs.can_repack_yard(rules, unit.entity_id)
        { continue; }
        let local_stock = brain.ore_known.iter()
            .filter(|(cell,_)| super::advance::cell_distance(**cell,unit.cell) <= scan)
            .map(|(_,stage)| u32::from(*stage)+1).sum::<u32>();
        let useful_remote = brain.ore_scan.as_ref().is_some_and(|survey|
            survey.patches.iter().any(|p|
                slave_relocation_worthwhile(local_stock,p.stock,
                    super::advance::cell_distance(unit.cell,p.cell),scan)
                && !economic_ground_blocked(brain,p.cell)
                && !brain.census.enemies.iter().any(|enemy|
                    obs.is_cell_visible(enemy.cell.0,enemy.cell.1)
                    && super::squared_distance(enemy.cell,p.cell) <= 12*12)));
        if !useful_remote { continue; }
        out.intent(Intent::UndeployBuilding { entity_id: unit.entity_id });
        brain.slave_pack_after = now.saturating_add(1200);
        log::info!("auto play: depleted slave refinery {} at {:?} relocates toward known ore",
            unit.entity_id,unit.cell);
        break;
    }
}

/// Put an idle harvester back on the ore.
///
pub(super) fn sell_hard_to_hold(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let tick = obs.tick();
    if tick < brain.sale_at {
        return;
    }
    let Some(home) = brain.census.base_cell else {
        return;
    };
    // What this house's yards could make: the yard itself is `BuildConst=` and
    // is in this list, so it is excluded by name below as well.
    let buildable: BTreeSet<crate::sim::intern::InternedId> =
        super::build::class_types(rules, obs, ObjectCategory::Building)
            .map(|(_, id)| id)
            .collect();
    let space = super::terrain::Space::read(obs, rules, &brain.census.home_cells, Some(home));
    for unit in &brain.census.units {
        let Some(ty) = obs.object_type(rules, unit.type_id) else {
            continue;
        };
        if ty.category != ObjectCategory::Building
            || buildable.contains(&unit.type_id)
            || !obs.can_sell_own_building(rules,unit.entity_id)
            || public_map_technology(ty)
        {
            continue;
        }
        // A sale the world did not show is not a sale that is about to happen.
        // The refund path has no answer for a type the house's own yards cannot
        // produce, so the same captured building qualified again every
        // `SALE_GAP_FRAMES` for the whole match. Written off after
        // [`SALE_ATTEMPTS`], and said once.
        match brain.sale_attempts.get(&unit.entity_id).copied() {
            Some(attempts) if attempts >= SALE_ATTEMPTS => continue,
            Some(attempts) => {
                log::info!(
                    "auto play: {} at {:?} did not sell (attempt {})",
                    ty.id,
                    unit.cell,
                    attempts + 1
                );
            }
            None => {}
        }
        // The yard: the house, not a hostage. And a maker building is worth
        // packing and driving home, which is a different errand.
        if super::expand::makes_a_yard(rules, ty) {
            continue;
        }
        // A Construction Yard is never sold and never packed while it is the
        // house's only one, whatever its cell reads as. An enemy at the gate
        // makes every cell near it Contested, and reading that as "cannot be
        // held" is how a base packs itself up under fire — the wishlist's
        // "主基地车会收缩".
        if ty.construction_yard
            && (brain.census.yards <= 1 || brain.census.base_cell == Some(unit.cell))
        {
            continue;
        }
        let far = squared_distance(home, unit.cell) > HOLDLESS_CELLS * HOLDLESS_CELLS;
        let hurt = unit.health_permille <= HOLDLESS_HEALTH;
        let threatened = brain.census.enemies.iter().any(|enemy| {
            obs.is_cell_visible(enemy.cell.0, enemy.cell.1)
                && squared_distance(enemy.cell, unit.cell)
                    <= SALE_THREAT_CELLS * SALE_THREAT_CELLS
        });
        // The build-list membership is not capture provenance. Be maximally
        // conservative: never liquidate a source of money, power, production,
        // radar, tech or a Construction Yard, even if it came from the enemy.
        // A distant, unthreatened trophy is an asset, not a hostage.
        let strategic = ty.build_const_eligible()
            || ty.construction_yard || ty.hospital || ty.unsellable
            || ty.refinery
            || ty.produce_cash_amount != 0
            || ty.factory_type().is_some()
            || ty.unit_repair
            || ty.ore_purifier
            || ty.cloning
            || ty.factory_plant
            || ty.power > 0
            || ty.radar
            || ty.spy_sat
            || ty.super_weapon.is_some()
            || ty.super_weapon2.is_some()
            || super::build::earns_its_keep(rules, ty);
        if !may_sell_captured(far, hurt, threatened, strategic) {
            continue;
        }
        let abandoned = !space.ground_at(unit.cell).buildable();
        log::info!(
            "auto play: sell {} at {:?} (far={far} hurt={hurt} abandoned={abandoned})",
            ty.id,
            unit.cell
        );
        out.intent(Intent::SellBuilding {
            entity_id: unit.entity_id,
        });
        *brain.sale_attempts.entry(unit.entity_id).or_default() += 1;
        // One at a time: a dozen refunds in a frame is a windfall, and the next
        // one is a frame away.
        brain.sale_at = tick.saturating_add(SALE_GAP_FRAMES);
        return;
    }
}

/// Sale requires all positive evidence: distant, dying, under direct enemy
/// attack, and not important to continued play. It never fires from a stale
/// strategic memory or simply from the absence of friendly units nearby.
fn may_sell_captured(far: bool, dying: bool, threatened: bool, strategic: bool) -> bool {
    far && dying && threatened && !strategic
}

/// How far from the house's own base a captured building may stand before it
/// is sold rather than held, in cells.
const HOLDLESS_CELLS: i32 = 36;

/// Only a building nearly destroyed during a currently visible attack may be
/// considered for sale solely because it is far away or weak.
const HOLDLESS_HEALTH: u16 = 120;
const SALE_THREAT_CELLS: i32 = 10;

/// How many frames between two sales.
const SALE_GAP_FRAMES: u64 = 60;

/// How many times one building may be sold before it is written off.
///
/// Three, because the refund is not instant: a sale the world accepts takes the
/// building down over a few frames, and a step that gave up on the first frame
/// would write off a sale that was already working. Three gaps is a sale that
/// plainly did not take.
const SALE_ATTEMPTS: u32 = 3;

/// Whether a type's weapon carries a mind-control warhead.
///
/// The warhead query the wishlist asked for: `Primary=`/`Secondary=` name a
/// weapon, the weapon names a warhead, and the warhead carries the flags. Retail
/// marks nothing at unit level for this — a Yuri clone and a rifleman differ only
/// in what their weapons point at — so this is the only place the answer exists.
fn mind_controls(rules: &RuleSet, ty: &ObjectType) -> bool {
    (0..2).any(|slot| {
        ty.weapon_at(slot)
            .and_then(|name| rules.weapon(name))
            .and_then(|weapon| weapon.warhead.as_deref())
            .and_then(|name| rules.warhead(name))
            .is_some_and(|warhead| warhead.mind_control)
    })
}

/// The infiltration classes that unlock something once per match: a barracks
/// gives veteran infantry, a war factory veteran vehicles, a lab the other
/// side's tech. Any one of them is enough; a second spy into the same class
/// buys nothing.
fn spy_class_code(rules:&RuleSet,ty:&ObjectType)->Option<u8>{
    let purpose=spy_purpose(rules,ty);
    (1..=5).contains(&purpose).then_some(purpose)
}

/// Whether an enemy can see or take a spy on its way to `cell`.
///
/// A spy is revealed before it arrives, and a spy taken by mind control is worse
/// than one shot: it walks into the enemy's own base afterwards.
fn has_disguise_weapon(rules: &RuleSet, ty: &ObjectType) -> bool {
    (0..ty.weapon_record_count()).any(|slot| {
        ty.weapon_at(slot).and_then(|name| rules.weapon(name))
            .filter(|weapon| !weapon.never_use)
            .and_then(|weapon| weapon.warhead.as_deref()
                .and_then(|name| rules.warhead(name)))
            .is_some_and(|head| head.makes_disguise)
    })
}

/// A negative range is the original MakeupKit's special fire-from-anywhere
/// convention. This is an *attack* through L2, not a move toward the specimen.
pub(super) fn disguise_shot_is_remote(rules: &RuleSet, ty: &ObjectType) -> bool {
    (0..ty.weapon_record_count()).any(|slot| {
        ty.weapon_at(slot).and_then(|name| rules.weapon(name))
            .filter(|weapon| !weapon.never_use && weapon.range_leptons < 0)
            .and_then(|weapon| weapon.warhead.as_deref()
                .and_then(|name| rules.warhead(name)))
            .is_some_and(|head| head.makes_disguise)
    })
}

// Spy endpoint and approach safety now share spy_watcher_reach/spy_threat_reach.

/// How near a spy's target a watcher may stand before the walk is refused, in
/// cells: the reveal range plus a step, since the spy is seen on approach.
/// Strategic memory lasts longer than live combat sightings, but the next
/// Capture still requires current visual confirmation of the actual building.
const SPY_SITE_MEMORY_FRAMES: u64 = 7_200;

/// How near a crate has to be for it to be a detour, in cells.
///
/// A crate next to the unit is a bonus it takes on its way past, and any
/// unit may take it. A crate further away is a job, and the house does not
/// give a unit one: measured, a fighter that walked thirty cells for a box
/// turned a win into a timeout.
const CRATE_SEEK_CELLS: i32 = 8;
/// Crates are transient overlays. A sighting behind fog is a *lead*, not a
/// guaranteed box: the random crate may expire before the runner gets there.
/// Keep the lead briefly, but give currently visible boxes first refusal.
const CRATE_MEMORY_FRAMES: u64 = 3600;
/// The actual claim and task ledger share the same distance-derived expiry.
const CRATE_CLAIM_FRAMES: u64 = super::tasks::CRATE_MAX_TRIP_FRAMES;

fn crate_collector_type(ty:&ObjectType)->bool {
    matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
        && ty.speed>0 && !ty.jumpjet && !ty.balloon_hover
        && ty.movement_zone!=MovementZone::Fly
        && !matches!(ty.locomotor,crate::rules::locomotor_type::LocomotorKind::Fly
            |crate::rules::locomotor_type::LocomotorKind::Jumpjet
            |crate::rules::locomotor_type::LocomotorKind::Rocket
            |crate::rules::locomotor_type::LocomotorKind::Teleport)
        && !ty.spawned && !ty.engineer && !ty.agent && !ty.resource_gatherer
}

fn crate_sighting_fresh(now: u64, last_seen: u64) -> bool {
    now.saturating_sub(last_seen) <= CRATE_MEMORY_FRAMES
}

fn crate_lead_valid(now:u64,last_seen:u64,active_trip:bool)->bool {
    active_trip || crate_sighting_fresh(now,last_seen)
}

/// Give an available scout a visible crate collection errand.
///
/// Scout exploration may be interrupted for a valuable crate; ordinary
/// combat units are borrowed only when idle and nearby. The pickup is the
/// walk itself, and a claimed box must not attract another unit.
pub(super) fn crates(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let tick = obs.tick();
    let visible_cells: BTreeSet<(u16, u16)> = obs.crate_cells(rules)
        .into_iter().filter(|cell| obs.is_cell_visible(cell.0, cell.1))
        .collect();
    for &cell in &visible_cells {
        brain.crate_sightings.insert(cell, tick);
    }
    // Do not peek at crate slots behind fog to determine whether a sighting
    // still exists. Confirm disappearance only where we have current vision.
    let active_cells:BTreeSet<_>=brain.crate_claims.values()
        .filter(|(_,until)|tick<*until).map(|(cell,_)|*cell).collect();
    brain.crate_sightings.retain(|cell, seen| {
        crate_lead_valid(tick,*seen,active_cells.contains(cell))
            && (!obs.is_cell_visible(cell.0, cell.1)
                || obs.visible_crate_at(rules, *cell))
    });
    let cells: Vec<(u16, u16)> = brain.crate_sightings.keys().copied().collect();
    // A collection run must *end*. An idle scout that picked up a crate at
    // the front was otherwise immediately made an independent assault member,
    // where one dog or fast IFV attacked a base alone and died. Keep a brief
    // regroup order, never a permanent exclusion from the army.
    let live: BTreeSet<u64> = brain.census.units.iter()
        .map(|unit| unit.entity_id).collect();
    brain.crate_returns.retain(|id, (post, until)| {
        // A collector may turn into a crate-spawned yard maker without changing
        // its entity ID. Its old return-to-the-fist order is no longer valid.
        live.contains(id) && tick < *until
            && !brain.census.units.iter().any(|unit|
                unit.entity_id == *id && unit.traits.yard_maker)
            && brain.census.units.iter().any(|unit| unit.entity_id == *id
                && unit.controllable() && !unit.in_service()
                && obs.object_type(rules,unit.type_id).is_some_and(crate_collector_type)
                && squared_distance(unit.cell, *post) > 4 * 4)
    });
    brain.crate_retry_after.retain(|(id,_),until|live.contains(id) && tick<*until);
    let air_contacts:Vec<_>=obs.visible_enemy_entities().filter(|e|
        obs.object_type(rules,e.type_id).is_some_and(|ty|
            ty.strength>=500 && (ty.category==ObjectCategory::Aircraft
                || ty.balloon_hover || (ty.jumpjet && !obs.is_deployed(e.entity_id)))))
        .collect();
    let census=&brain.census;
    let air_needed=|u:&super::census::Unit|census.mobile_aa.contains(&u.entity_id)
        && air_contacts.iter().any(|e|super::advance::cell_distance(u.cell,e.cell)<=32
            || census.base_cell.is_some_and(|home|
                super::advance::cell_distance(home,e.cell)<=44));
    let invalid:Vec<_>=brain.crate_claims.iter().filter_map(|(&id,&(cell,_))|{
        let u=brain.census.units.iter().find(|u|u.entity_id==id)?;
        let valid=obs.object_type(rules,u.type_id).is_some_and(|ty|
            crate_collector_type(ty) && obs.can_reach(ty.movement_zone,u.cell,cell));
        (!valid || !u.controllable() || u.in_service() || air_needed(u))
            .then_some((id,cell,u.controllable(),u.in_service()))
    }).collect();
    for (id,cell,controllable,in_service) in invalid {
        if !obs.is_cell_visible(cell.0,cell.1) {brain.crate_sightings.remove(&cell);}
        brain.crate_claims.remove(&id);
        brain.crate_returns.remove(&id);
        brain.tracked.tasks.release(id);
        brain.tracked.void(id,TrackedKind::Move);
        brain.tracked.forget_primary(id);
        brain.crate_retry_after.insert((id,cell),tick.saturating_add(900));
        if controllable && !in_service && obs.destination(id)==Some(cell) && !out.ordered_this_frame(id) {
            let _=out.want(id,2,Goal::Stop);
        }
        log::info!("auto play: v60_crate_release tick={tick} actor={id} cell={cell:?} reason=invalid-collector");
    }
    let finished: Vec<u64> = brain.crate_claims.iter()
        .filter(|(id, (cell, until))| !live.contains(id)
            || brain.census.units.iter().any(|unit|
                unit.entity_id == **id && unit.traits.yard_maker)
            || *until <= tick || !cells.contains(cell)
            || !brain.tracked.tasks.active(**id, JobKind::Crate))
        .map(|(id, _)| *id).collect();
    for id in finished {
        if let Some((cell,_))=brain.crate_claims.remove(&id) {
            if cells.contains(&cell) {
                if !obs.is_cell_visible(cell.0,cell.1) {
                    brain.crate_sightings.remove(&cell);
                }
                brain.crate_retry_after.insert((id,cell),tick.saturating_add(900));
                if brain.census.units.iter().any(|u|u.entity_id==id && u.controllable() && !u.in_service())
                    && obs.destination(id)==Some(cell) && !out.ordered_this_frame(id) {
                    let _=out.want(id,2,Goal::Stop);
                }
                log::info!("auto play: v60_crate_release tick={tick} actor={id} cell={cell:?} reason=no-result");
            }
        }
        brain.tracked.tasks.release(id);
        brain.tracked.void(id, TrackedKind::Move);
        brain.tracked.forget_primary(id);
        // Returning alone to a home 100 cells away may be more dangerous
        // than the original box errand. Regroup with a *nearby friendly
        // formation* first; fall back to the base when nobody is close.
        if let Some(unit) = brain.census.units.iter().find(|unit|
            unit.entity_id == id && unit.controllable() && !unit.in_service()
                && !unit.traits.yard_maker && obs.object_type(rules,unit.type_id)
                    .is_some_and(crate_collector_type)) {
            let nearby = brain.census.units.iter()
                .filter(|other| other.entity_id != id && other.traits.combat
                    && other.controllable() && !other.in_service()
                    && !brain.crate_claims.contains_key(&other.entity_id)
                    && !brain.crate_returns.contains_key(&other.entity_id)
                    && squared_distance(unit.cell, other.cell) <= 26 * 26)
                .min_by_key(|other| (squared_distance(unit.cell, other.cell), other.entity_id))
                .map(|other| other.cell);
            let post = nearby.filter(|cell| super::orders::reachable(rules, obs, id, *cell)
                && !super::tactics::unsafe_post(rules, obs, id, *cell))
                .or(brain.census.rally.or(brain.census.base_cell)
                    .filter(|cell| super::orders::reachable(rules, obs, id, *cell)
                        && !super::tactics::unsafe_post(rules, obs, id, *cell)));
            if let Some(post) = post
                && squared_distance(unit.cell, post) > 4 * 4
            {
                brain.crate_returns.insert(id, (post, tick.saturating_add(1_200)));
                log::debug!("auto play: crate courier {id} regroups at {post:?}");
            }
        }
    }
    for (&id, &(post, _)) in &brain.crate_returns {
        if out.ordered_this_frame(id) || obs.destination(id) == Some(post) { continue; }
        if issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
            id, TrackedKind::Avoid, None, Some(post), Goal::Move { cell: post }) {
            log::debug!("auto play: crate courier {id} returning to {post:?}");
        }
    }
    if cells.is_empty() { return; }
    // A crate is a bonus and not a job, and the unit that takes it is one
    // with nothing else to do: not a unit the push owns, not a unit that is
    // already walking somewhere, not a unit that is fighting.
    // The detail: fast bodies whose job this is. A crate is a bonus, and the unit
    // that takes it should be one the house can spare for thirty seconds, not
    // whichever fighter happens to be standing nearest — a Grizzly pulled off the
    // line for a box is a tank the push does not have.
    //
    // The wishlist's "捡箱子单独拉出一个线程": the detail is a standing
    // assignment of the quickest idle-capable types, and only its members collect.
    // Speed is the rules' own `Speed=`, so a mod's fast unit joins it and a slow
    // one does not, with no type named here.
    let scouts: BTreeSet<u64> = brain.census.units.iter()
        .filter(|unit| unit.traits.scout).map(|unit| unit.entity_id).collect();
    let attackers: BTreeSet<u64> = brain.squads.squad(super::squads::Role::Attack)
        .map(|squad| squad.members.iter().copied().collect()).unwrap_or_default();
    // A nearby crate need not wait for a dedicated fast
    // scout when a spare rifleman is already nearby. Do not alter skirmish
    // collector ranges or divert an active exchange of fire.
    let detour=CRATE_SEEK_CELLS;
    let home_guards=brain.squads.squad(super::squads::Role::Defend)
        .map(|s|s.members.clone()).unwrap_or_default();
    let mut detail: Vec<(u64, (u16, u16), MovementZone, i32)> = brain
        .census
        .units
        .iter()
        .filter(|unit| {
            (unit.traits.scout || unit.traits.combat)
                && !unit.traits.yard_maker && !unit.traits.irreplaceable
                && unit.health_permille>=600
                && !brain.census.factory_handoffs.contains_key(&unit.entity_id)
                && !brain.tracked.held(tick,unit.entity_id)
                && brain.tracked.tasks.get(unit.entity_id).is_none()
                && !brain.asset_guards.contains_key(&unit.entity_id)
                && !brain.specialist_shuttles.contains_key(&unit.entity_id)
                && !brain.specialist_shuttles.values().any(|trip|trip.has_passenger(unit.entity_id))
                && !super::advanced::repair_ifv_loaded(rules,obs,&brain.census,unit.entity_id)
                && !air_needed(unit)
                && !(brain.director.under_attack_now()
                    && (brain.census.mobile_aa.contains(&unit.entity_id)
                        || home_guards.contains(&unit.entity_id)))
                && unit.controllable()
                && !unit.in_service()
                // A scout on an ordinary exploration Move is still the
                // dedicated crate runner. Combat units may only be borrowed
                // when idle: never interrupt a tank's attack for a box.
                && (unit.traits.scout || !holds_or_fights(unit.mission)
                    || (obs.attack_target(unit.entity_id).is_none()
                        && obs.destination(unit.entity_id).is_none())
                    // A box at a soldier's feet is not a remote expedition.
                    // Borrow a unit already walking to a *different* goal,
                    // but never interrupt an actual exchange of fire.
                    || (obs.attack_target(unit.entity_id).is_none()
                        && !super::micro::firing(obs, unit.mission, unit.entity_id)
                        && cells.iter().any(|cell|
                            squared_distance(unit.cell, *cell) <= 2 * 2)))
                && !brain.crate_returns.contains_key(&unit.entity_id)
                && !brain.joint_ops.reserves(unit.entity_id)
        })
        .filter_map(|unit| {
            let ty=obs.object_type(rules,unit.type_id)?;
            if !crate_collector_type(ty) || (obs.own_elite(unit.entity_id)
                && !cells.iter().any(|cell|squared_distance(unit.cell,*cell)<=2*2))
            {return None;}
            let zone=ty.movement_zone;
            let speed=i32::from(ty.speed);
            Some((unit.entity_id, unit.cell, zone, speed))
        })
        // Nearby crates belong to *any* mobile spare infantryman, even a
        // Speed=4 GI. The remote detail still uses the fast-runner threshold.
        .filter(|(_, cell, _, speed)| *speed >= CRATE_RUNNER_SPEED
            || cells.iter().any(|crate_cell|
                squared_distance(*cell,*crate_cell)<=detour*detour))
        .collect();
    // Quickest first, so the detail is the same units every frame rather than
    // whichever the store yields first.
    detail.sort_by_key(|(id, _, _, speed)| {
        (if scouts.contains(id) { 0 } else { 1 }, -*speed, *id)
    });
    // Do not take the first four globally *before* checking distance.
    // They may all be on the other side of the map; the fifth scout could
    // stand on the crate. Cap simultaneous claims, not candidates examined.
    let idle: Vec<(u64, (u16, u16), MovementZone, bool, i32)> = detail
        .into_iter()
        .map(|(id, cell, zone, speed)| (id, cell, zone, false, speed))
        .collect();
    if idle.is_empty() {
        return;
    }
    // The crates, nearest the house first: the box closest to home is the
    // one a player sends for first, and the one further out is a walk only
    // worth it once the near one is taken.
    let anchor = brain
        .census
        .rally
        .or(brain.census.base_cell)
        .unwrap_or((0, 0));
    let mut crates = cells;
    // A box at a soldier's feet must not wait behind four distant jobs simply
    // because those boxes are closer to the old home anchor.
    crates.sort_by_key(|cell| {
        let closest = idle.iter().map(|(_, from, _, _, speed)|
            squared_distance(*from, *cell) / (*speed).max(1)).min()
            .unwrap_or(i32::MAX);
        let adjacent = idle.iter().any(|(_, from, _, _, _)|
            squared_distance(*from, *cell) <= 3 * 3);
        // A visible box is known to exist NOW. A remembered box may already
        // have been replaced by the next random crate wave. If a box appears
        // under a nearby unit, that immediate opportunity still comes first.
        (!adjacent, !visible_cells.contains(cell), closest,
            squared_distance(anchor, *cell), *cell)
    });
    let visible_threats:Vec<_>=obs.visible_enemy_entities().collect();
    let mut sent: BTreeSet<u64> = BTreeSet::new();
    for cell in crates {
        if !brain.crate_sightings.contains_key(&cell) {continue;}
        // Two extra slots are reserved for boxes appearing *under our feet*.
        // Otherwise four distant claimants can lock out a free soldier who
        // could collect a fresh trigger crate in the next two steps.
        let immediately_reachable = idle.iter().any(|(_, from, _, _, _)|
            squared_distance(*from, cell) <= 3 * 3);
        let cap = CRATE_RUNNERS + if immediately_reachable { 2 } else { 0 };
        if !crate_runner_available(brain.crate_claims.len(), cap) {
            continue;
        }
        // Each site is a firsthand or time-limited remembered sighting.
        // Never read the current hidden global crate slots at assignment time.
        // The nearest available scout across the map, or an idle nearby
        // fighter. The unit's own movement
        // zone: a tank and a dog reach different ground, and asking with the
        // infantry's zone for everybody sends vehicles at cells they cannot
        // walk to.
        //
        // One range, and it is the detour a unit takes on its way past. A
        // crate across the map is a walk, and the house that walks across
        // the map for it is a house that is not fighting: measured, sending a
        // fighter thirty cells for a box turned a win into a timeout.
        let reachable = |unit: &(u64, (u16, u16), MovementZone, bool, i32)| {
            // Dedicated scouts can cross the entire *known* map for a prize.
            // Combat units remain limited to their short detour range.
            let remote_runner = remote_crate_runner(
                scouts.contains(&unit.0), unit.4, attackers.contains(&unit.0));
            crate_runner_in_range(remote_runner,
                squared_distance(unit.1,cell),CRATE_SEEK_CELLS)
                && obs.can_reach(unit.2,unit.1,cell)
                && super::safety::safe_leg(
                    &super::safety::envelopes(rules,obs,unit.0,&visible_threats,true),
                    unit.1,cell,false)
        };
        // The soonest arrival, not the nearest body. The walk is the entire cost
        // of a crate, so the question is who gets there first per unit of army
        // taken off the line — a dog four cells out beats a Grizzly one cell
        // out, and a fast IFV beats both a slow one and a rifleman. Distance
        // over the type's own `Speed=` is that comparison in one integer, and it
        // is scale-free: a mod that doubles every speed changes nothing here.
        //
        // The detour range itself stays as it was. Measured, a *fighter* sent
        // thirty cells for a box turned a win into a timeout, and that is a
        // statement about the range, not about which unit takes it.
        let arrival = |unit: &(u64, (u16, u16), MovementZone, bool, i32)| {
            let speed = unit.4.max(1);
            squared_distance(unit.1, cell) / speed
        };
        if brain.crate_claims.values().any(|(claimed,until)|
            *claimed == cell && *until > tick)
        { continue; }
        let picked = idle
            .iter()
            .filter(|(id, _, _, _, _)| !sent.contains(id)
                && !brain.crate_claims.contains_key(id)
                && !brain.crate_retry_after.contains_key(&(*id,cell))
                && !out.ordered_this_frame(*id)
                && brain.tracked.admits(tick, *id, TrackedKind::Move,
                    None, Some(cell)))
            .filter(|unit| reachable(unit))
            .min_by_key(|unit| (arrival(unit), unit.0))
            .copied();
        let Some((id, from, zone, _, _)) = picked else {
            continue;
        };
        if issue_tracked(
            &mut brain.tracked, brain.trace, out, rules, obs,
            id, TrackedKind::Move, None, Some(cell), Goal::Move { cell },
        ) {
            sent.insert(id);
            let duration=super::tasks::crate_trip_frames(from,cell).min(CRATE_CLAIM_FRAMES);
            brain.crate_claims.insert(id,(cell,tick.saturating_add(duration)));
            brain.tracked.tasks.claim_requested(tick,id,JobKind::Crate,None,
                Some(cell),from,Goal::Move{cell});
            log::info!(
                "auto play: unit {id} goes for the crate at {cell:?} taken={}",
                obs.ground_object_cells(rules).contains(&cell)
            );
        }
    }
}

/// When planning collectors, all eligible candidates must be considered
/// before applying the *simultaneous assignment* cap. Cap candidates first and
/// a fast dog on the wrong side of the map can hide a nearby reachable dog.
fn crate_runner_available(claimed: usize, cap: usize) -> bool {
    claimed < cap
}

/// How fast a unit has to be before it belongs to the crate detail, in the
/// rules' `Speed=`. Below this a unit is a fighter first and a courier never:
/// the walk is the whole cost of a crate, and a slow body on it is a body off
/// the line for nothing.
const CRATE_RUNNER_SPEED: i32 = 6;

/// How many units the crate detail holds at once.
/// The dedicated scout detail travels to already-seen crates across the
/// entire reachable map; ordinary fighters are constrained to short detours.
/// Visibility and zone connectivity are checked separately at assignment.
fn crate_runner_in_range(remote: bool, distance_squared: i32, near: i32) -> bool {
    remote || distance_squared <= near.saturating_mul(near)
}

fn remote_crate_runner(scout: bool, speed: i32, in_attack: bool) -> bool {
    scout || (speed >= 9 && !in_attack)
}

const CRATE_RUNNERS: usize = 4;

/// The health a building is worth the wrench at, in permille of its full
/// strength.
///
/// Below nine tenths: a house that waits for a red bar repairs the building
/// after it has already lost the fight it was holding, and a house that repairs
/// a scratch spends credits it cannot spare. The repair costs the damage, so
/// the threshold is where a scratch becomes a wound.
const REPAIR_HEALTH_PERMILLE: i32 = 900;

/// How long a building is left with the wrench the house has already switched
/// on, in frames: a minute (900 frames at 15 a second). A repair takes minutes,
/// so a click that never took is worth asking again after a quarter of one.
const REPAIR_REARM_FRAMES: u64 = 900;

/// Turn the wrench on the house's own damaged buildings.
///
/// `Command::ToggleRepair` is the Display REPAIR15 click
/// (`Display BandBox_LeftUp4AC0E7`): the building spends the house's credits to
/// heal over time and switches itself off at full strength. It is a toggle, so
/// asking twice turns a repair *off* — the brain therefore remembers the
/// buildings it has already switched on, and forgets one only when it is whole
/// again. Nothing about the click is per-frame, so nothing here is either.
fn repair_wrench_allowed(ty: &ObjectType) -> bool {
    ty.category == ObjectCategory::Building && ty.repairable && !ty.can_be_occupied
}

/// Last construction yard first, then actual production, then income
/// and power. Use rules properties, never a stock-side type-name list.
fn core_repair_priority(yard:bool,last_yard:bool,producer:bool,
    income:bool,power:bool)->Option<u8> {
    if yard {Some(if last_yard {0}else{1})}
    else if producer {Some(2)}
    else if income {Some(3)}
    else if power {Some(4)}
    else {None}
}

/// One early repair on an actually attacked own core. The existing native
/// quote rejects construction, sale and already-running toggles. Reserve
/// exactly the quoted obligation in the *same* producer budget; the later
/// normal repair pass sees both the reduced wallet and the existing cooldown.
/// No extra repair owner, raw healing or paid-queue cancellation.
pub(super) fn prioritize_core_repair(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,budget:&mut super::plan::Budget,out:&mut Outbox) {
    if !super::p3_core_enabled() || !obs.production_enabled()
        || obs.has_pending_production_commands() || !brain.board.core_at_risk() {return;}
    let now=obs.tick();
    // Revalidate the board's contact witness against the current visible
    // native target. A stale alarm is not permission to spend.
    let targeted:BTreeSet<_>=brain.board.core_contacts().iter().filter_map(|(&enemy,&asset)|
        (obs.visible_enemy_contains(enemy)&&obs.owns_object(asset)
            && obs.attack_target(enemy)==Some(asset)).then_some(asset)).collect();
    if targeted.is_empty(){return;}
    let mut candidates=Vec::new();
    for entity in obs.own_entities() {
        let id=entity.entity_id;
        if !targeted.contains(&id)||obs.owned_by_hand(id)
            ||brain.repairing.get(&id).is_some_and(|until|now<*until){continue;}
        let Some(ty)=obs.object_type(rules,entity.type_id)else{continue;};
        if !repair_wrench_allowed(ty){continue;}
        let Some(priority)=core_repair_priority(ty.build_const_eligible(),
            brain.census.yards==1,ty.factory_type().is_some(),
            ty.resource_destination||ty.refinery,ty.power>0)else{continue;};
        let Some(full)=obs.max_health(rules,entity.type_id).filter(|hp|*hp>0)else{continue;};
        let permille=(i64::from(entity.health.max(0))*1000/i64::from(full)) as i32;
        if permille>=950{continue;}
        // Unlike the legacy ever-whole heuristic, the actual quote proves
        // the building is not in its construction/sale lifecycle. A captured
        // damaged core is therefore eligible too.
        let Some((false,cost))=obs.own_repair_quote(rules,id)else{continue;};
        if cost<0||cost>budget.free{continue;}
        candidates.push((priority,permille,id,cost));
    }
    candidates.sort_unstable();
    for (priority,permille,id,cost) in candidates {
        if !budget.try_commit(cost){continue;}
        brain.repairing.insert(id,now.saturating_add(REPAIR_REARM_FRAMES));
        out.command(Command::ToggleRepair{entity_id:id});
        log::info!("auto play: p3_core_repair_request tick={now} asset={id} priority={priority} hp_permille={permille} quoted={cost} free={}",budget.free);
        break;
    }
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap020_p3_core_repair_prioritizes_last_yard_and_real_infrastructure(){
    assert_eq!(core_repair_priority(true,true,true,false,false),Some(0));
    assert_eq!(core_repair_priority(true,false,true,false,false),Some(1));
    assert_eq!(core_repair_priority(false,true,true,true,true),Some(2));
    assert_eq!(core_repair_priority(false,false,false,true,true),Some(3));
    assert_eq!(core_repair_priority(false,false,false,false,true),Some(4));
    assert_eq!(core_repair_priority(false,false,false,false,false),None);
}

pub(super) fn repairs(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    budget: &super::plan::Budget,
    out: &mut Outbox,
) {
    let mut budget = *budget;
    let mut issued = 0;
    let mut whole: Vec<u64> = Vec::new();
    let mut hurt: Vec<(bool,bool,i32,u64,i32)> = Vec::new();
    for entity in obs.own_entities() {
        let Some(ty) = obs.object_type(rules, entity.type_id) else {
            continue;
        };
        // An occupied civilian building is maintained with an engineer, not
        // a native sidebar wrench. The toggle is refused or wastes orders.
        if !repair_wrench_allowed(ty) {
            continue;
        }
        let Some(full) = obs
            .max_health(rules, entity.type_id)
            .filter(|full| *full > 0)
        else {
            continue;
        };
        let permille =
            i32::try_from(i64::from(entity.health.max(0)) * 1_000 / i64::from(full)).unwrap_or(0);
        if permille >= 1_000 {
            whole.push(entity.entity_id);
        } else if (permille < REPAIR_HEALTH_PERMILLE
            || brain.board.core_targeted(entity.entity_id)&&permille<950)
            && brain.repaired.contains(&entity.entity_id) {
            // Repair actual infrastructure before incidental towers. Never
            // start a repair on an already active native toggle.
            if let Some((false,cost)) = obs.own_repair_quote(rules,entity.entity_id) {
                let core = ty.resource_destination || ty.factory_type().is_some() || ty.power > 0;
                hurt.push((!brain.board.core_targeted(entity.entity_id),!core,permille,entity.entity_id,cost));
            }
        }
    }
    // A building is worth the wrench once it has stood whole: a structure still
    // going up is at a fraction of its strength by definition, and healing it
    // would spend the house's credits on the build it has already paid for.
    for entity_id in &whole {
        brain.repaired.insert(*entity_id);
        brain.repairing.remove(entity_id);
    }
    hurt.sort_unstable();
    for (_unthreatened,_optional,_,entity_id,cost) in hurt {
        if issued >= FORCE_ORDERS_PER_FRAME {
            break;
        }
        if obs.owned_by_hand(entity_id) {
            // A denied wrench is a toggle that never happened. Leave the
            // repair cooldown untouched until this building enters scope.
            continue;
        }
        // The memory has a term. A click that was refused — the budget, the
        // domain, the gate — leaves nothing behind, and a house that remembers
        // a repair it never started never asks again, which is why some
        // buildings healed and others never did.
        if brain
            .repairing
            .get(&entity_id)
            .is_some_and(|until| obs.tick() < *until)
        {
            continue;
        }
        if !budget.try_commit(cost) { continue; }
        brain
            .repairing
            .insert(entity_id, obs.tick().saturating_add(REPAIR_REARM_FRAMES));
        out.command(Command::ToggleRepair { entity_id });
        issued += 1;
    }
}

pub(super) fn observe_campaign_repairs(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>) {
    let now=obs.tick();
    brain.engineer_repair_after.retain(|_,end|now<*end);
    brain.campaign_restored_cover.retain(|_,end|now<*end);
    let mut repaired=Vec::new();
    let tasks=&brain.tracked.tasks;
    brain.campaign_repairs.retain(|target,(actor,before,until)| {
        if !obs.owns_object(*actor) && obs.observed_object_cell(*target).is_some()
            && !obs.is_hostile(*target) && obs.health(*target).is_some_and(|hp|
                hp>*before && obs.entity_type(rules,*target).is_some_and(|ty|hp>=ty.strength))
        {
            repaired.push(*target);
            return false;
        }
        now<*until && (!obs.owns_object(*actor) || tasks.get(*actor)
            .is_some_and(|job|job.kind==JobKind::Engineer && job.target==Some(*target)))
    });
    for id in repaired {
        brain.engineers.note_repaired();
        brain.engineer_repair_after.insert(id,now.saturating_add(900));
        brain.campaign_restored_cover.insert(id,now.saturating_add(900));
        log::info!("auto play: v59_garrison_repair_observed tick={now} target={id}");
    }
}

fn repair_campaign_cover(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox) {
    let now=obs.tick();
    if brain.cover_detail.is_empty() && !brain.census.units.iter().any(|u|
        u.traits.engineer && u.controllable() && !u.in_service()
        && !ordered_this_frame(out,u.entity_id) && !brain.tracked.held(now,u.entity_id))
    {return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let active:Vec<_>=brain.cover_detail.iter().map(|(id,detail)|(*id,*detail)).collect();
    for (site,(actor,post,deadline)) in active {
        let soldier=brain.census.units.iter().find(|u|u.entity_id==actor).copied();
        if obs.inside_transport(actor)==Some(site) && obs.owns_object(actor) {
            brain.cover_detail.remove(&site);
            log::info!("auto play: v62_cover_occupied tick={now} actor={actor} target={site}");
            continue;
        }
        let valid=soldier.is_some_and(|u|u.controllable() && u.health_permille>=600
            && !u.in_service() && obs.observed_object_cell(site).is_some()
            && !obs.is_hostile(site)
            && !brain.safety.reserved(rules,obs,&u)
            && super::safety::safe_attack_leg(rules,obs,&u,post,&visible)
            && reachable(rules,obs,actor,post));
        // A native Capture mission is in_service, but it is exactly the
        // final phase of this operation, not a conflicting task.
        let entering=soldier.is_some_and(|u|u.controllable()
            && brain.tracked.tasks.get(actor).is_some_and(|job|
                job.kind==JobKind::Garrison && job.target==Some(site))
            && super::safety::garrison_approach_safe(rules,obs,actor,site));
        if now>=deadline || (!valid && !entering) {
            brain.cover_detail.remove(&site);
            brain.engineer_repair_after.insert(site,now.saturating_add(600));
            if let Some((engineer,_,_))=brain.campaign_repairs.remove(&site) {
                brain.tracked.cancel_for_safety(engineer);
                brain.safety.abandon(engineer);
                brain.tracked.hold(engineer,now.saturating_add(90));
                if obs.owns_object(engineer) {let _=out.want(engineer,0,Goal::Stop);}
            }
            if soldier.is_some_and(|u|u.controllable()) {
                brain.tracked.cancel_for_safety(actor);
                brain.safety.abandon(actor);
                let _=out.want(actor,0,Goal::Stop);
            }
            continue;
        }
        if entering {
            if obs.own_destination_object(actor)!=Some(site) && now%30==actor%30
                && !ordered_this_frame(out,actor) {
                let _=issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                    actor,TrackedKind::Capture,Some(site),obs.observed_object_cell(site),
                    Goal::Capture{target:site});
            }
            continue;
        }
        let Some(u)=soldier else {continue;};
        if obs.can_garrison(rules,actor,site)
            && super::safety::garrison_approach_safe(rules,obs,actor,site) {
            if !ordered_this_frame(out,actor) && out.want(actor,0,Goal::Capture{target:site}) {
                brain.tracked.cancel_for_safety(actor);
                brain.tracked.propose_goal(now,actor,TrackedKind::Capture,Some(site),
                    obs.observed_object_cell(site),Goal::Capture{target:site});
                brain.tracked.tasks.claim_requested(now,actor,JobKind::Garrison,Some(site),
                    obs.observed_object_cell(site),u.cell,Goal::Capture{target:site});
                log::info!("auto play: v62_cover_entry tick={now} actor={actor} target={site}");
            }
            continue;
        }
        if squared_distance(u.cell,post)>2*2 {
            if !ordered_this_frame(out,actor) && obs.destination(actor)!=Some(post)
                && admits(rules,obs,actor,&Goal::Move{cell:post}) {
                let _=out.want(actor,0,Goal::Move{cell:post});
            }
            brain.tracked.hold(actor,now.saturating_add(2));
            continue;
        }
        // Wait just outside the foundation. Do not give the soldier a
        // speculative Capture before native red-health admission opens.
        brain.tracked.hold(actor,now.saturating_add(2));
    }
    let engineers:Vec<_>=brain.census.units.iter().copied().filter(|u|
        u.traits.engineer && u.controllable() && !u.in_service()
        && !brain.safety.reserved(rules,obs,u)
        && !brain.specialist_waypoints.contains_key(&u.entity_id)
        && !ordered_this_frame(out,u.entity_id) && !brain.tracked.held(now,u.entity_id)
        && brain.tracked.tasks.get(u.entity_id).is_none()
        && !brain.specialist_shuttles.values().any(|t|t.has_passenger(u.entity_id))).collect();
    if engineers.is_empty(){return;}
    let mut sites:Vec<_>=obs.engineering_sites(rules).filter_map(|(site,repair)|
        (repair && campaign_repair_needed(brain,rules,obs,&site,&visible)).then_some(site)).collect();
    sites.sort_by_key(|site|(!brain.cover_detail.contains_key(&site.entity_id),
        brain.census.base_cell.map_or(0,|home|squared_distance(home,site.cell)),site.entity_id));
    for site in sites {
        let id=site.entity_id;
        let Some(hp)=obs.health(id) else {continue;};
        let Some(engineer)=engineers.iter().filter(|u|brain.safety.engineer_assignment(rules,obs,u,id))
            .min_by_key(|u|(squared_distance(u.cell,site.cell),u.entity_id)) else {continue;};
        let (actor,post,_)=if let Some(plan)=brain.cover_detail.get(&id).copied(){plan}
            else {
                if !brain.cover_detail.is_empty(){continue;}
                let Some((actor,post))=cover_partner(brain,rules,obs,&site,&visible) else {continue;};
                let plan=(actor,post,now.saturating_add(1800));
                brain.cover_detail.insert(id,plan);
                brain.census.unavailable.insert(actor);
                brain.tracked.cancel_for_safety(actor);
                log::info!("auto play: v62_cover_pair tick={now} soldier={actor} target={id}");
                plan
            };
        if obs.observed_object_cell(actor).is_none_or(|cell|squared_distance(cell,post)>2*2) {
            if !ordered_this_frame(out,actor) && admits(rules,obs,actor,&Goal::Move{cell:post}) {
                let _=out.want(actor,0,Goal::Move{cell:post});
            }
            brain.tracked.hold(actor,now.saturating_add(2));
            break;
        }
        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,engineer.entity_id,
            TrackedKind::Capture,Some(id),Some(site.cell),Goal::Capture{target:id}) {
            brain.tracked.tasks.claim_requested(now,engineer.entity_id,JobKind::Engineer,
                Some(id),Some(site.cell),engineer.cell,Goal::Capture{target:id});
            brain.engineer_repair_after.insert(id,now.saturating_add(450));
            brain.campaign_repairs.insert(id,(engineer.entity_id,hp,now.saturating_add(1800)));
            log::info!("auto play: v62_cover_repair tick={now} engineer={} soldier={actor} target={id}",engineer.entity_id);
            break;
        }
    }
}

/// Occupied civilian buildings have no ordinary repair-wrench path. The
/// native engineer's `Repair(true)` cursor issues `CaptureBuilding`, consumes
/// the engineer and restores the structure. Reserve that costly action for
/// valuable, seriously damaged positions rather than every scratched house.
pub(super) fn repair_garrisons(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    if brain.director.under_attack_now() && brain.cover_detail.is_empty() {return;}
    // A finite specialist is spent only on useful, reachable cover. Normal
    // capture has already run; actual ownership/health determines outcomes.
    repair_campaign_cover(brain,rules,obs,out);
}

/// Whether a unit's click on an enemy building is a Capture click: the two
/// flags the per-cell handler branches on, an engineer's by `Engineer=` and a
/// spy's by `Infiltrate=` (which `Engineer=` also implies, per
/// `InfantryTypeClass::ReadINI` `0x0052466E..0x0052469A`).
pub(super) fn walks_into_buildings(rules: &RuleSet, ty: &ObjectType) -> bool {
    super::census::Traits::of(rules, ty).captures
}

/// The health fraction at which a fighting unit belongs to the retreat routine
/// rather than to the brain's own orders.
///
/// A unit the sim's own mission owns fights to the death, which is the wrong
/// trade for a house that pays for every replacement: a third of its strength
/// left is the point where a player walks it home. The routine hands the unit
/// back as soon as it is healthy again, so the threshold is the whole rule.
const RETREAT_HEALTH_PERMILLE: u16 = 300;

/// The health a unit pulls out at, which for a hero is most of it.
///
/// The wishlist's "保护英雄单位": `BuildLimit=1` means there is one of these and
/// the house cannot buy another, so the trade that is worth it for a rifleman —
/// a third of a health bar for a structure — is not worth it for the one unit
/// the house can never replace. A hero leaves at [`HERO_RETREAT_PERMILLE`], well
/// before the ordinary line, and the same routine walks it home.
fn retreat_line(traits: &super::census::Traits) -> u16 {
    if traits.irreplaceable {
        HERO_RETREAT_PERMILLE
    } else {
        RETREAT_HEALTH_PERMILLE
    }
}

/// Where a hero turns back, in permille of its full strength.
///
/// Three quarters: a Tanya at 200 strength leaves at 150, which is one rifleman
/// burst past the point a player would have walked her out. The exchange has to
/// be very good before a cap of one is worth spending.
const HERO_RETREAT_PERMILLE: u16 = 750;

/// How much the house's army has to outweigh what stands around a hurt unit
/// before the unit stays in the fight, in permille.
///
/// Half again is a clear trade, not a close one: the retreat is for the
/// exchange being lost, and a unit that pulls out of a fight the house is
/// winning is the "拉扯" that makes a push a string of small fights instead
/// of one. The margin is stricter than the push's own (1.2), because the
/// push may wait for a better moment and this unit cannot.
const RETREAT_SUPERIORITY_PERMILLE: i32 = 1_500;

/// A safe managed retreat is never a blind Move to a ground base cell.
/// Move's destination belongs to the unit's locomotor. A ship needs revealed
/// connected water; an airport-bound aircraft keeps its native flight/return
/// handling rather than being dragged to a ground rally. This is a deliberately
/// small search, not another pathfinder or a new global military owner.
fn managed_retreat_post(rules:&RuleSet, obs:&Observation<'_>,
    type_id:crate::sim::intern::InternedId, slot:super::census::Slot,
    from:(u16,u16), rally:Option<(u16,u16)>, base:Option<(u16,u16)>,
) -> Option<(u16,u16)> {
    use crate::rules::locomotor_type::MovementZone;
    let ty = obs.object_type(rules,type_id)?;
    let zone = ty.movement_zone;
    // A fixed-wing/airport-bound aircraft already has native landing and
    // rearming orders. Never replace them with a ground-base Move. Mobile
    // jumpjets may still retreat to a valid staging cell.
    if ty.airport_bound || (slot==super::census::Slot::Aircraft
        && !ty.jumpjet && !ty.balloon_hover) { return None; }
    let flying = zone==MovementZone::Fly || ty.jumpjet || ty.balloon_hover;
    let water = slot==super::census::Slot::Ship || ty.naval
        || matches!(zone,MovementZone::Water|MovementZone::WaterBeach);
    let passable = |at:(u16,u16)| {
        obs.is_cell_in_playfield(at.0,at.1)
            && (if water { obs.known_water_cell(at.0,at.1) }
                else { !obs.has_ground_grid() || obs.is_ground_walkable(at.0,at.1) })
            && (flying || !obs.has_zone_grid() || obs.can_reach(zone,from,at))
    };
    // An exact base footprint is not walkable. Inspect a handful of nearby
    // cells of the same accessible movement zone, not the building's cell.
    let directions:[(i32,i32);8]=[
        (1,0),(-1,0),(0,1),(0,-1),
        (1,1),(-1,-1),(1,-1),(-1,1),
    ];
    for anchor in [rally,base].into_iter().flatten() {
        if passable(anchor) { return Some(anchor); }
        let mut best = None;
        for radius in [2i32,4,7,11] {
            for (dx,dy) in directions {
                let (Ok(x),Ok(y))=(
                    u16::try_from(i32::from(anchor.0)+radius*dx),
                    u16::try_from(i32::from(anchor.1)+radius*dy)) else { continue; };
                let post=(x,y);
                if !passable(post) { continue; }
                let key=(super::advance::cell_distance(anchor,post),
                    super::advance::cell_distance(from,post),post);
                if best.is_none_or(|(old,_)|key<old){best=Some((key,post));}
            }
            if let Some((_,post))=best { return Some(post); }
        }
    }
    if !water { return None; }
    // A water unit with a landlocked base has no valid home post. When an
    // actually visible hostile is near, choose reachable local water that
    // increases separation. Without such evidence there is no reason to
    // invent a direction and turn a fighter into a wandering ship.
    let hostile:Vec<_> = obs.visible_enemy_entities()
        .filter(|enemy|super::advance::cell_distance(from,enemy.cell)<=20)
        .take(24).map(|enemy|enemy.cell).collect();
    let current_danger = hostile.iter()
        .map(|p|super::advance::cell_distance(from,*p)).min()?;
    let mut best = None;
    for radius in [4i32,8,12] {
        for (dx,dy) in directions {
            let (Ok(x),Ok(y))=(
                u16::try_from(i32::from(from.0)+radius*dx),
                u16::try_from(i32::from(from.1)+radius*dy)) else { continue; };
            let post=(x,y);
            if !passable(post) { continue; }
            let danger=hostile.iter().map(|p|super::advance::cell_distance(post,*p))
                .min().unwrap_or(0);
            if danger<=current_danger { continue; }
            let key=(std::cmp::Reverse(danger),
                super::advance::cell_distance(from,post),post);
            if best.is_none_or(|(old,_)|key<old){best=Some((key,post));}
        }
    }
    best.map(|(_,post)|post)
}

/// Hand the house's hurt fighters back to a depot, or home when it has none.
///
/// With a `UnitRepair=` building standing, the retreat is the click a player
/// makes on it: Enter on the building (`FootClass::ClickedAction`'s depot arm).
/// The Enter mission asks the bay for `CAN_DOCK`, walks the unit onto the pad,
/// and the `DOCK_NOW` that follows hands both sides their service missions
/// (`radio::receive`'s `building_dock_now` queues `Repair` on the building and
/// `Sleep` on the unit), so the bay heals the unit and pays for it. Walking at
/// the depot's *cell* is not that click and cannot be: the pad is inside the
/// foundation, a Move to it has no arrival, and the unit stood at the wall
/// hurt for the rest of the match — which is what this step used to do.
///
/// With no depot, the unit is a managed routine's: it walks to the base's own
/// anchor so it breaks off rather than freezing where the fight left it. That
/// is the one place the brain uses a routine, asked through `Outbox::attach`
/// because the table of attached objects is L2's. Asking again for a unit the
/// table already holds is free: `MicroTable::attach` refuses a second attach,
/// so no bookkeeping is kept here and a routine that hands an object back is
/// picked up again the next frame its condition holds.
///
/// Either way a unit that has arrived is held out of the push, and is held
/// again every frame: it is still under the line the retreat was called at.
pub(super) fn managed(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    tick: u64,
    out: &mut Outbox,
) {

    // Ground casualties now keep actor-scoped recovery ownership; the legacy
    // managed routine remains for other movement classes.
    super::safety::recover(brain, rules, obs, tick, out);
    // Collected before anything is written: the routine takes the unit, and
    // the ledger is borrowed while it is read.
    let retreating: Vec<(u64, (u16, u16), MissionId, super::census::Slot,
        crate::sim::intern::InternedId, u16)> = brain
        .census
        .units
        .iter()
        .filter(|unit| !unit.hand && unit.orderable && !unit.in_service())
        .filter(|unit| {
            (unit.traits.combat && (unit.health_permille <= retreat_line(&unit.traits)
                || super::tactics::exposed_casualty(rules,obs,unit)))
                || ((unit.traits.combat || unit.traits.harvester)
                    && obs.has_parasite(unit.entity_id)
                    && !brain.census.repair_sites.is_empty())
        })
        .filter(|unit| !super::safety::ground_recovery_unit(rules,obs,unit))
        // A hurt unit in a fight the house is winning stays in it. The
        // comparison is the push's own, with a stricter margin: the push may
        // wait for a better moment, this unit cannot, and a third of the
        // attackers walking home mid-exchange is what makes a push a series
        // of small fights that each one can be lost.
        .filter(|unit| {
            obs.has_parasite(unit.entity_id)
                || !super::squads::winning_fight(
                    &brain.census,
                    rules,
                    obs,
                    unit.cell,
                    RETREAT_SUPERIORITY_PERMILLE,
                )
        })
        .map(|unit| (unit.entity_id, unit.cell, unit.mission, unit.slot,
            unit.type_id, retreat_line(&unit.traits)))
        .collect();
    for (entity_id, cell, mission, slot, type_id, health_floor) in retreating {
        if brain.managed_retreat_retry_after.get(&entity_id)
            .is_some_and(|until|tick<*until) { continue; }
        // The bay this unit walks to: the nearest one the house owns, so two
        // service depots share the work instead of every hurt unit crossing the
        // base to the first. With no bay the walk ends beside the base — the
        // yard's own cell is its foundation, and a Move to it is a walk that
        // never arrives.
        // UnitRepair is a vehicle bay, not an infantry hospital. Walking a
        // wounded soldier to its pad leaves a refused Enter intent; infantry
        // instead use the existing safe-home retreat routine.
        let site = (slot == super::census::Slot::Vehicle)
            .then(|| brain.census.nearest_repair_site(cell)).flatten();
        let depot = site.map(|(_, entity)| entity);
        let post = site.map(|(cell, _)| cell).or_else(||
            managed_retreat_post(rules,obs,type_id,slot,cell,
                brain.census.rally,brain.census.base_cell));
        // No reachable and legal post means no managed owner. Retaining the
        // fighter's normal orders is preferable to a per-frame impossible Move.
        if depot.is_none() && post.is_none() { continue; }
        // Standing on the post is the end of the walk. The army does not get the
        // unit back yet — it is still under the line the retreat was called at —
        // but it does not need a routine either: attaching one only to have it
        // answer `Done` costs an attach and a hand-back every frame, which is
        // how a hurt unit parked on the depot became the log's own subject. The
        // hold is what keeps the push from spending it again. On a depot the
        // same cell is the pad the bay is already servicing.
        if depot.is_none() && post.is_some_and(|at|
            crate::sim::behavior::view::within_native_close_enough(
                cell,at,rules.general.close_enough)) {
            brain
                .tracked
                .hold(entity_id, tick.saturating_add(HOLD_FRAMES));
            continue;
        }
        if let Some(depot) = depot {
            // The bay owns the unit once it is in. A depot whose pad is offset
            // from its own cell keeps the vehicle off the post while the repair
            // runs, so the cell is not enough: `Enter` is the visit, and the
            // docking `Sleep` and the building's `Repair` are the service. A
            // second Enter on top of a running repair is a new visit queued over
            // the paid one.
            if mission == MissionId::from_known(MissionType::Enter)
                || mission == MissionId::from_known(MissionType::Sleep)
                || mission == MissionId::from_known(MissionType::Repair)
            {
                brain
                    .tracked
                    .hold(entity_id, tick.saturating_add(HOLD_FRAMES));
                continue;
            }
            // The same click again while the previous one is still walking is
            // what restarts the walk: the intent table is the throttle.
            if brain
                .tracked
                .admits(tick, entity_id, TrackedKind::Enter, Some(depot), Some(cell))
            {
                brain
                    .tracked
                    .record(tick, entity_id, TrackedKind::Enter, Some(depot), Some(cell));
                issue(
                    brain,
                    out,
                    rules,
                    obs,
                    entity_id,
                    Goal::Enter { target: depot },
                );
            }
            brain
                .tracked
                .hold(entity_id, tick.saturating_add(HOLD_FRAMES));
            continue;
        }
        out.attach(
            entity_id,
            MicroKind::Retreat,
            MicroParams {
                health_floor,
                standoff_cells: 4,
                radius_cells: 10,
                hold_frames: HOLD_FRAMES as u32,
            },
            post,
        );
        // The routine owns the unit while it walks it out, so the layers above
        // leave it alone rather than ordering it back into the fight.
        brain
            .tracked
            .hold(entity_id, tick.saturating_add(HOLD_FRAMES));
    }
}

/// How long a routine keeps a unit it has taken, in frames: the retreat's own
/// `hold_frames`.
const HOLD_FRAMES: u64 = 15;

/// How long a fired super waits before this brain tries it again, in frames.
///
/// The charge itself is the real gate — a launched super is not ready until it
/// recharges — so this only covers the refusal case, where the click did not
/// take (no warhead for the type, the house's wallet for a paid launch) and the
/// button stays lit. Forty seconds (600 frames at 15 a second): long enough
/// not to spend the frame budget on a refused command, short enough to catch a
/// refusal that clears.
const SUPER_RETRY_FRAMES: u64 = 600;

/// A planned passenger is reserved before boarding, but only the actual
/// native inside_transport relationship is a boarding receipt.
#[derive(Debug,Clone)]
struct FerryPassenger {
    actor:u64,
    boarded:bool,
    landed_at:Option<u64>,
    handoff_at:Option<u64>,
    landing_confirmed:bool,
    last_cell:(u16,u16),
    refusals:u8,
}

/// One transport task, common to land, sea and air. The cohort shares
/// pickup/drop and objective; capture tickets intentionally carry one engineer.
#[derive(Debug,Clone)]
pub(super) struct SpecialistShuttle {
    passengers:Vec<FerryPassenger>,
    target:u64,
    target_cell:(u16,u16),
    capture:bool,
    target_static:bool,
    drop:(u16,u16),
    origin:(u16,u16),
    until:u64,
    departed:bool,
    returning:bool,
    return_post:Option<(u16,u16)>,
    last_carrier:(u16,u16),
    progress:u64,
    // Only a newly proposed same-target walking-to-IFV transfer uses
    // this. The usual boarding, cargo and capture lifecycle is unchanged.
    initial_boarding:Option<(u64,u64)>,
}

impl SpecialistShuttle {
    pub(super) fn sea_landing(&self)->Option<(u64,(u16,u16))>{
        (!self.returning&&!self.is_empty()).then_some((self.target,self.drop))
    }

    pub(super) fn has_passenger(&self,id:u64)->bool {
        self.passengers.iter().any(|p|p.actor==id)
    }
    pub(super) fn passenger_ids(&self)->impl Iterator<Item=u64>+'_ {
        self.passengers.iter().map(|p|p.actor)
    }
    pub(super) fn cancel_waiting(&mut self,id:u64) {
        if self.passengers.iter().any(|p|p.actor==id&&p.boarded&&p.landed_at.is_none()){
            self.returning=true;
        }else{
            self.passengers.retain(|p|p.actor!=id);
        }
    }
    pub(super) fn boarding_refused(&mut self,id:u64){
        let Some(p)=self.passengers.iter_mut().find(|p|p.actor==id&&!p.boarded)else{return;};
        p.refusals=p.refusals.saturating_add(1);
        if p.refusals>=3{self.cancel_waiting(id);}
    }

    pub(super) fn abort_route(&mut self){
        self.returning=true;self.departed=true;self.return_post=None;
    }
    pub(super) fn is_empty(&self)->bool {self.passengers.is_empty()}
    pub(super) fn reserves_capture(&self,target:u64)->bool{
        self.capture && !self.returning && self.target==target && !self.is_empty()
    }

    /// Only the exact submitted Capture may transfer a landed passenger.
    /// Deferred, refused, or filtered proposals retain the appointment.
    fn settle_handoff(&mut self,now:u64,actor:u64,goal:Goal,accepted:bool)->bool{
        if !self.capture || self.returning || goal!=(Goal::Capture{target:self.target}){return false;}
        let Some(i)=self.passengers.iter().position(|p|p.actor==actor
            &&p.landed_at.is_some()&&p.landing_confirmed&&p.handoff_at==Some(now))else{return false;};
        if accepted{self.passengers.remove(i);}
        else{self.passengers[i].handoff_at=None;}
        true
    }

    fn refuse_handoff(&mut self,now:u64,actor:u64,goal:Goal)->bool{
        if !self.capture || self.returning || goal!=(Goal::Capture{target:self.target}){return false;}
        let Some(i)=self.passengers.iter().position(|p|p.actor==actor
            &&p.landed_at.is_some()&&p.landing_confirmed&&p.handoff_at==Some(now))else{return false;};
        let p=&mut self.passengers[i];
        p.handoff_at=None;
        p.refusals=p.refusals.saturating_add(1);
        if p.refusals<3{return false;}
        self.passengers.remove(i);
        true
    }

    pub(super) fn capture_prize(&self,obs:&Observation<'_>)->Option<u64> {
        (self.capture&&!self.returning&&obs.tick()<self.until
            && self.passengers.iter().any(|p|obs.owns_object(p.actor)
                && !obs.owned_by_hand(p.actor) && obs.health(p.actor).is_some_and(|hp|hp>0)))
            .then_some(self.target)
    }
}

fn landing_pending(now:u64,landed:u64)->bool{now.saturating_sub(landed)<180}

/// The specialist ledger must have received the matching admission before
/// a ferry transfers ownership. An erased journal cannot become a success.
pub(super) fn settle_ferry_handoff(brain:&mut AssistBrain,now:u64,actor:u64,goal:Goal,accepted:bool){
    if let Goal::Enter{target:carrier}=goal {
        if brain.specialist_shuttles.get(&carrier).is_some_and(|p|
            p.initial_boarding==Some((actor,now))){
            if accepted{
                if let Some(p)=brain.specialist_shuttles.get_mut(&carrier){
                    p.initial_boarding=None;
                    log::info!("auto play: p3_ferry_transfer_settled tick={now} carrier={carrier} actor={actor} target={} admitted=true",p.target);
                }
            }else if let Some(p)=brain.specialist_shuttles.remove(&carrier){
                brain.ferry_retry.insert(carrier,now.saturating_add(180));
                log::info!("auto play: p3_ferry_transfer_settled tick={now} carrier={carrier} actor={actor} target={} admitted=false",p.target);
            }
        }
        return;
    }
    let Goal::Capture{target}=goal else{return;};
    let transferred=accepted&&brain.tracked.tasks.get(actor).is_some_and(|job|
        job.kind==JobKind::Engineer && job.target==Some(target));
    for (&carrier,plan) in &mut brain.specialist_shuttles {
        if plan.settle_handoff(now,actor,goal,transferred){
            log::debug!("auto play: ap016_ferry_handoff tick={now} carrier={carrier} actor={actor} target={target} admitted={transferred}");
            if transferred&&super::p3_transport_enabled(){
                log::info!("auto play: p3_ferry_capture_handoff tick={now} carrier={carrier} actor={actor} target={target} native=false");
            }
            break;
        }
    }
}

/// Only an explicit native Refused callback consumes a retry. Deferral,
/// safety filtering and scope transfer never count as admission failure.
pub(super) fn refuse_ferry_handoff(brain:&mut AssistBrain,now:u64,actor:u64,goal:Goal){
    let Goal::Capture{target}=goal else{return;};
    let exhausted=brain.specialist_shuttles.values_mut().any(|plan|
        plan.refuse_handoff(now,actor,goal));
    if exhausted{
        brain.specialist_risk_after.entry((actor,target))
            .and_modify(|until|*until=(*until).max(now.saturating_add(450)))
            .or_insert(now.saturating_add(450));
        log::debug!("auto play: ap016_ferry_end tick={now} actor={actor} target={target} reason=refusals_exhausted");
    }
}

/// Lower-bound travel cost in comparable speed-scaled ticks, including
/// waiting for the other participant and the boarding/unloading overhead.
/// The native connectivity tests remain mandatory.
fn ferry_eta(person_speed:i32,boat_speed:i32,person_pickup:i32,
    boat_pickup:i32,trip:i32,exit:i32)->i64{
    let eta=|distance:i32,speed:i32|i64::from(distance.max(0))*100/i64::from(speed.max(1));
    eta(person_pickup,person_speed).max(eta(boat_pickup,boat_speed))
        +eta(trip,boat_speed)+eta(exit,person_speed)+45
}

fn ferry_eta_saves(walking:bool,walk:i32,person_speed:i32,boat_speed:i32,
    person_pickup:i32,boat_pickup:i32,trip:i32,exit:i32)->bool{
    if person_speed<=0||boat_speed<=0{return false;}
    if !walking{return true;}
    let ride=ferry_eta(person_speed,boat_speed,person_pickup,boat_pickup,trip,exit);
    let walk=i64::from(walk.max(0))*100/i64::from(person_speed);
    // Don't load for negligible predicted savings. Not a map-distance cap.
    ride.saturating_mul(5)<walk.saturating_mul(4)
}

const SPECIALIST_FERRY_LEASE:u64=3600;
const FERRY_STALL:u64=450;
const FERRY_ORDERS:usize=8;

/// A detour is allowed within the existing stall interval, but A-B-A
/// motion is not new progress toward a fixed appointment.
fn ferry_made_progress(previous:(u16,u16),current:(u16,u16),toward:(u16,u16))->bool{
    cell_distance(current,toward)<cell_distance(previous,toward)
}

/// A transport has a ground landing requirement even if it crosses water.
/// Retail hover transports unload on land; pure water hulls must not be
/// treated as hovercraft. Armed open-topped/IFV platforms have another owner.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum FerryMode { Land, Sea, Air }

pub(super) fn ferry_mode(rules:&RuleSet,ty:&ObjectType)->Option<FerryMode> {
    if ty.passengers<=0 || ty.gunner || ty.open_topped || ty.spawned
        || ty.airport_bound || ty.speed<=0
        || super::pilots::Pilot::of(rules,ty)!=super::pilots::Pilot::Transport
        || !matches!(ty.category,ObjectCategory::Vehicle|ObjectCategory::Aircraft) {return None;}
    if ty.movement_zone==MovementZone::Fly || ty.jumpjet || ty.balloon_hover
        || ty.category==ObjectCategory::Aircraft {return Some(FerryMode::Air);}
    if matches!(ty.movement_zone,MovementZone::Amphibious|MovementZone::AmphibiousCrusher
        |MovementZone::AmphibiousDestroyer|MovementZone::WaterBeach) {return Some(FerryMode::Sea);}
    if ty.naval || ty.movement_zone==MovementZone::Water {return None;}
    Some(FerryMode::Land)
}

/// An existing empty land gunner may perform a capture-only taxi job.
/// Keep the general transport classifier unchanged: a rifle-loaded IFV is
/// not a ferry, and this path never buys or unloads a generic combat carrier.
fn specialist_ferry_mode(rules:&RuleSet,ty:&ObjectType)->Option<FerryMode>{
    if ty.gunner && ty.passengers>0 && ty.speed>0 && !ty.open_topped
        && !ty.spawned && !ty.airport_bound && !ty.naval
        && !ty.jumpjet && !ty.balloon_hover && ty.category==ObjectCategory::Vehicle
        && ty.movement_zone!=MovementZone::Fly
        && ty.movement_zone!=MovementZone::Water {
        return Some(FerryMode::Land);
    }
    ferry_mode(rules,ty)
}

fn ferry_reachable(obs:&Observation<'_>,ty:&ObjectType,mode:FerryMode,
    from:(u16,u16),to:(u16,u16))->bool {
    obs.is_cell_in_playfield(to.0,to.1) && obs.is_ground_walkable(to.0,to.1)
        && (mode==FerryMode::Air || obs.can_reach(ty.movement_zone,from,to))
}

/// Candidate landing cells are revealed, dry, with a walkable exit for
/// cargo. The hovercraft does NOT unload in water and let native search
/// choose an arbitrary bank. Routes are conservative straight-leg checks,
/// not omniscient knowledge of native navigation.
fn ferry_posts(obs:&Observation<'_>,near:(u16,u16),rings:&[i32])->Vec<(u16,u16)> {
    let mut cells=Vec::new();
    for &r in rings {
        for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)] {
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(near.0)+dx),
                u16::try_from(i32::from(near.1)+dy)) else{continue;};
            if obs.is_cell_revealed(x,y) && obs.is_cell_in_playfield(x,y)
                && obs.is_ground_walkable(x,y) && !cells.contains(&(x,y)) {
                cells.push((x,y));
            }
        }
    }
    cells
}

fn ferry_leg(rules:&RuleSet,obs:&Observation<'_>,id:u64,
    visible:&[EnemyEntity],from:(u16,u16),to:(u16,u16))->bool {
    super::safety::safe_leg(&super::safety::envelopes(rules,obs,id,visible,true),from,to,false)
}

pub(super) fn prospective_ferry_eta(rules:&RuleSet,obs:&Observation<'_>,
    boat:&ObjectType,person:&ObjectType,factory:(u16,u16),start:(u16,u16),
    site:EnemyEntity,capture:bool,visible:&[EnemyEntity])->Option<i64>{
    let mode=ferry_mode(rules,boat)?;
    let entries=ferry_posts(obs,factory,&[0,2,4,6,8,10]);
    let mut pickups=ferry_posts(obs,start,&[0,2,4,6]);
    pickups.sort_by_key(|p|(cell_distance(start,*p)+cell_distance(factory,*p),*p));
    let drops=ferry_posts(obs,site.cell,&[6,8,10,12,16]);
    let walking=building_approachable(obs,person.movement_zone,start,site.cell);
    let person_guns=std::cell::OnceCell::new();
    let boat_guns=std::cell::OnceCell::new();
    let person_safe=|from,to|person_guns.get_or_init(||
        super::site_risk::ProspectiveLegs::read(rules,obs,person,visible)).safe(from,to);
    let boat_safe=|from,to|boat_guns.get_or_init(||
        super::site_risk::ProspectiveLegs::read(rules,obs,boat,visible)).safe(from,to);
    let mut best=None;
    for pickup in pickups.into_iter().filter(|p|obs.can_reach(person.movement_zone,start,*p)
        &&person_safe(start,*p)).take(8){
        let Some(entry)=entries.iter().filter(|entry|ferry_reachable(obs,boat,mode,**entry,pickup)
            &&boat_safe(**entry,pickup))
            .min_by_key(|entry|cell_distance(**entry,pickup)).copied()else{continue;};
        for &drop in &drops{
            if !obs.is_cell_visible(drop.0,drop.1)||!ferry_reachable(obs,boat,mode,pickup,drop)
                ||!building_approachable(obs,person.movement_zone,drop,site.cell)
                ||!boat_safe(pickup,drop)||!person_safe(drop,if capture{site.cell}else{drop})
            {continue;}
            let legs=(cell_distance(start,pickup),cell_distance(entry,pickup),
                cell_distance(pickup,drop),cell_distance(drop,site.cell));
            if !ferry_eta_saves(walking,cell_distance(start,site.cell),person.speed,boat.speed,
                legs.0,legs.1,legs.2,legs.3){continue;}
            let eta=ferry_eta(person.speed,boat.speed,legs.0,legs.1,legs.2,legs.3);
            if best.is_none_or(|old|eta<old){best=Some(eta);}
        }
    }
    best
}

/// Recheck the common voyage against a particular passenger. It must be
/// able to reach the pickup and leave the landing area under its own zone.
fn ferry_passenger_route(rules:&RuleSet,obs:&Observation<'_>,person_id:u64,
    boat:&ObjectType,from:(u16,u16),pickup:(u16,u16),drop:(u16,u16),
    site:EnemyEntity,capture:bool,visible:&[EnemyEntity])->bool
{
    let Some(person)=obs.entity_type(rules,person_id) else{return false;};
    let Some(start)=obs.observed_object_cell(person_id) else{return false;};
    let walking=building_approachable(obs,person.movement_zone,start,site.cell);
    let guns=std::cell::OnceCell::new();
    ferry_passenger_geometry(obs,person,boat,start,from,pickup,drop,site,capture,walking,
        |a,b|super::safety::safe_leg(guns.get_or_init(||
            super::safety::envelopes(rules,obs,person_id,visible,true)),a,b,false))
}

fn ferry_passenger_geometry(obs:&Observation<'_>,person:&ObjectType,boat:&ObjectType,
    start:(u16,u16),from:(u16,u16),pickup:(u16,u16),drop:(u16,u16),
    site:EnemyEntity,capture:bool,walking:bool,
    safe:impl Fn((u16,u16),(u16,u16))->bool)->bool {
    obs.can_reach(person.movement_zone,start,pickup)
        &&building_approachable(obs,person.movement_zone,drop,site.cell)
        &&safe(start,pickup)
        &&safe(drop,if capture{site.cell}else{drop})
        &&ferry_eta_saves(walking,cell_distance(start,site.cell),person.speed,boat.speed,
            cell_distance(start,pickup),cell_distance(from,pickup),
            cell_distance(pickup,drop),cell_distance(drop,site.cell))
}

pub(super) fn ferry_destination(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,passenger:u64,
    carrier:u64,from:(u16,u16),site:EnemyEntity,capture:bool,
    visible:&[EnemyEntity])->Option<((u16,u16),(u16,u16))> {
    let person=obs.entity_type(rules,passenger)?;
    let boat=obs.entity_type(rules,carrier)?;
    let mode=specialist_ferry_mode(rules,boat)?;
    if boat.gunner&&(!capture||!person.engineer){return None;}
    let start=obs.observed_object_cell(passenger)?;
    let person_guns=std::cell::OnceCell::new();
    let boat_guns=std::cell::OnceCell::new();
    let person_safe=|a,b|(!capture||brain.safety.specialist_route(false,a,b))
        &&super::safety::safe_leg(person_guns.get_or_init(||
        super::safety::envelopes(rules,obs,passenger,visible,true)),a,b,false);
    let boat_safe=|a,b|super::safety::safe_leg(boat_guns.get_or_init(||
        super::safety::envelopes(rules,obs,carrier,visible,true)),a,b,false);
    let walking=building_approachable(obs,person.movement_zone,start,site.cell);
    let mut pickups=ferry_posts(obs,start,&[0,2,4,6,8]);
    pickups.retain(|p|ferry_reachable(obs,boat,mode,from,*p)
        && obs.can_reach(person.movement_zone,start,*p)
        &&person_safe(start,*p)
        &&boat_safe(from,*p));
    pickups.sort_by_key(|p|(cell_distance(start,*p)+cell_distance(from,*p),*p));
    let drops=ferry_posts(obs,site.cell,if boat.gunner&&capture{
        &[2,3,4,6,8,10,12,16]
    }else{&[6,8,10,12,16]});
    let mut best=None;
    for pickup in pickups.into_iter().take(4){
        for drop in drops.iter().copied().filter(|p|obs.is_cell_visible(p.0,p.1)
            &&ferry_reachable(obs,boat,mode,pickup,*p)
            &&boat_safe(pickup,*p)
            &&ferry_passenger_geometry(obs,person,boat,start,from,pickup,*p,
                site,capture,walking,&person_safe)){
            let score=(ferry_eta(person.speed,boat.speed,cell_distance(start,pickup),
                cell_distance(from,pickup),cell_distance(pickup,drop),
                cell_distance(drop,site.cell)),pickup,drop);
            if best.is_none_or(|old|score<old){best=Some(score);}
        }
    }
    best.map(|(_,pickup,drop)|(pickup,drop))
}

/// Both procurement and boarding use real operation objectives. A visible
/// but inaccessible enemy district can request a ferry even before a land
/// front exists; do not use the lexicographically first enemy coordinate.
pub(super) fn ferry_objectives(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity])->Vec<(EnemyEntity,bool)>
{
    let home=brain.census.base_cell.unwrap_or((0,0));
    let mut sites:Vec<_>=obs.capturable_buildings(rules).filter(|e|
        obs.is_cell_visible(e.cell.0,e.cell.1) && brain.asset_ops.permits_capture(0,e.entity_id)
        && !engineer_claimed(rules,obs,&brain.census,&brain.tracked,*e)
        && !brain.specialist_shuttles.values().any(|trip|trip.capture_prize(obs)==Some(e.entity_id))
        && super::asset_ops::capture_opportunity(brain,rules,obs,e,visible)).collect();
    let screened=brain.joint_ops.screened_prize();
    sites.sort_by_key(|e|(screened!=Some(e.entity_id),
        std::cmp::Reverse(super::asset_ops::capture_priority(
        rules,obs,e,home,brain.census.refineries<2)),e.entity_id));
    let mut objectives:Vec<_>=sites.into_iter().map(|e|(e,true)).collect();
    let mut fronts:BTreeSet<_>=super::advance::ordinary::front_targets(brain,obs)
        .into_iter().map(|(id,_)|id).collect();
    if let Some((target,_,_))=brain.push_target {fronts.insert(target);}
    let mut combat:Vec<_>=visible.iter().copied().filter(|e|
        obs.object_type(rules,e.type_id).is_some_and(|ty|!ty.naval&&!ty.underwater
            && !ty.jumpjet&&!ty.balloon_hover&&matches!(ty.category,
                ObjectCategory::Building|ObjectCategory::Infantry|ObjectCategory::Vehicle))
        && !active_capture_prize(brain,rules,obs,*e)
        && !obs.visible_enemy_invulnerable(e.entity_id)
        && (fronts.contains(&e.entity_id)||obs.object_type(rules,e.type_id)
            .is_some_and(|ty|ty.category==ObjectCategory::Building))).collect();
    combat.sort_by_key(|e|(!fronts.contains(&e.entity_id),cell_distance(home,e.cell),e.entity_id));
    objectives.extend(combat.into_iter().map(|e|(e,false)));
    objectives
}

/// Bound expensive route probes while keeping a fair rotating tail.
pub(super) fn ferry_probe_objectives(mut goals:Vec<(EnemyEntity,bool)>,round:u64)
    ->Vec<(EnemyEntity,bool)>
{
    let head=goals.len().min(6);
    let tail=goals.len()-head;
    if tail>0{goals[head..].rotate_left((round as usize).wrapping_mul(12)%tail);}
    goals.truncate(18);
    goals
}

/// A real planned mission must be compatible with the passenger, and an
/// unrelated engaged front must not be drained for a speculative voyage.
pub(super) fn ferry_passenger_for(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    unit:&super::census::Unit,site:EnemyEntity,capture:bool)->bool
{
    if capture!=unit.traits.engineer{return false;}
    if capture {
        !brain.safety.specialist_returning(unit.entity_id)
            &&!brain.specialist_waypoints.contains_key(&unit.entity_id)
            &&!brain.tracked.tasks.reserved(JobKind::Engineer,site.entity_id,unit.entity_id)
            &&brain.asset_ops.permits_capture(unit.entity_id,site.entity_id)
            &&obs.can_take_building(rules,unit.entity_id,site.entity_id)
    }else{
        !super::advance::ordinary::committed_elsewhere(brain,unit.entity_id,site.cell)
            && obs.can_contribute_attack(rules,unit.entity_id,site.entity_id)
            && (super::advance::ordinary::assigned_target(brain,unit.entity_id)==Some(site.entity_id)
                || super::advance::ordinary::search_ready(brain,unit.entity_id)
                || obs.entity_type(rules,unit.entity_id).is_some_and(|ty|
                    !building_approachable(obs,ty.movement_zone,unit.cell,site.cell)))
    }
}

/// A conservative reservation size: ceil each positive passenger Size, so
/// later native CanLoad/Enter checks never rely on speculative free seats.
/// Real boarding and the native cargo calculator are still authoritative.
fn ferry_size(ty:&ObjectType)->i32 {
    if ty.size.is_finite(){ty.size.ceil().clamp(1.0,f64::from(i32::MAX)) as i32}
    else{i32::MAX}
}

/// A walking engineer can change vehicle, but not objective, when an
/// eligible IFV is already close enough for an immediate native Enter.
fn try_walking_engineer_taxi(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox,carrier:&super::census::Unit,
    visible:&[EnemyEntity])->bool {
    if !super::p3_transport_enabled()||!obs.has_zone_grid(){return false;}
    let now=obs.tick();
    let id=carrier.entity_id;
    let Some(boat)=obs.object_type(rules,carrier.type_id)else{return false;};
    if !boat.gunner||specialist_ferry_mode(rules,boat)!=Some(FerryMode::Land){return false;}
    let mut walking:Vec<_>=brain.census.units.iter().filter_map(|u|{
        if !u.traits.engineer||!u.controllable()||u.health_permille<700
            ||cell_distance(u.cell,carrier.cell)>3
            ||brain.tracked.held(now,u.entity_id)||brain.safety.reserved(rules,obs,u)
            ||brain.safety.specialist_returning(u.entity_id)
            ||brain.specialist_waypoints.contains_key(&u.entity_id)
            ||brain.joint_ops.reserves(u.entity_id)
            ||brain.specialist_shuttles.values().any(|p|p.has_passenger(u.entity_id))
            ||ordered_this_frame(out,u.entity_id)
            ||obs.inside_transport(u.entity_id).is_some()
            ||!obs.can_enter_transport(rules,u.entity_id,id){return None;}
        let job=brain.tracked.tasks.get(u.entity_id)?;
        let target=job.target?;
        let cell=obs.observed_object_cell(target)?;
        if !obs.is_cell_visible(cell.0,cell.1){return None;}
        if job.kind!=JobKind::Engineer
            ||super::safety::native_capture_target(obs,u)!=Some(target)
            ||brain.tracked.tasks.reserved(JobKind::Engineer,target,u.entity_id)
            ||brain.campaign_repairs.contains_key(&target)
            ||brain.specialist_shuttles.values().any(|p|p.reserves_capture(target))
            ||brain.specialist_risk_after.get(&(u.entity_id,target)).is_some_and(|end|now<*end)
            ||!brain.asset_ops.permits_capture(u.entity_id,target)
            ||!obs.can_take_building(rules,u.entity_id,target)||obs.owns_object(target)
        {return None;}
        let (_,type_id)=obs.object_cell_and_type(target)?;
        if cell_distance(u.cell,cell)<16
            ||!obs.object_type(rules,type_id).is_some_and(|ty|ty.category==ObjectCategory::Building&&ty.capturable)
            ||!super::site_risk::capture_direct_safe(rules,obs,target,cell,visible)
            ||brain.census.units.iter().any(|other|other.entity_id!=u.entity_id&&other.traits.engineer
                &&super::safety::native_capture_target(obs,other)==Some(target))
        {return None;}
        Some((cell_distance(u.cell,carrier.cell),u.entity_id,u.cell,
            EnemyEntity{entity_id:target,cell,type_id}))
    }).collect();
    walking.sort_unstable_by_key(|(distance,actor,_,_)|(*distance,*actor));
    for (_,actor,at,site) in walking.into_iter().take(4){
        let Some((origin,drop))=ferry_destination(brain,rules,obs,actor,id,
            carrier.cell,site,true,visible)else{continue;};
        // The model must actually find a time-saving itinerary with a
        // pickup here. Never cancel a working walk for a distant taxi.
        let Some(person)=obs.entity_type(rules,actor)else{continue;};
        if cell_distance(carrier.cell,origin)>1
            ||!obs.can_reach(person.movement_zone,at,origin)
            ||!building_perimeter_reachable(rules,obs,person.movement_zone,drop,site.entity_id)
            ||!ferry_eta_saves(true,cell_distance(at,site.cell),person.speed,boat.speed,
                cell_distance(at,origin),cell_distance(carrier.cell,origin),
                cell_distance(origin,drop),cell_distance(drop,site.cell))
            ||!brain.safety.known_control_leg(rules,obs,id,carrier.cell,drop,false)
            ||!brain.safety.known_control_leg(rules,obs,actor,at,carrier.cell,false)
            ||!ferry_leg(rules,obs,actor,visible,at,carrier.cell){continue;}
        let target=site.entity_id;
        let goal=Goal::Enter{target:id};
        if !brain.tracked.tasks.yield_engineer_to_ferry(now,actor,target,id){continue;}
        if !issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,actor,
            TrackedKind::Enter,Some(id),Some(carrier.cell),goal){
            brain.tracked.tasks.settle_request(now,actor,goal,false);
            continue;
        }
        brain.specialist_shuttles.insert(id,SpecialistShuttle{
            passengers:vec![FerryPassenger{actor,boarded:false,landed_at:None,
                handoff_at:None,landing_confirmed:false,last_cell:at,refusals:0}],
            target,target_cell:site.cell,capture:true,target_static:true,drop,origin,
            until:now.saturating_add(SPECIALIST_FERRY_LEASE),departed:false,returning:false,
            initial_boarding:Some((actor,now)),return_post:None,last_carrier:carrier.cell,progress:now,
        });
        brain.census.unavailable.insert(id);
        brain.census.unavailable.insert(actor);
        brain.census.ferry_capture_prizes.insert(target);
        log::info!("auto play: p3_ferry_transfer_proposed tick={now} carrier={id} actor={actor} target={target}");
        return true;
    }
    false
}

/// One task owner for land, hovercraft and air ferries. Plan a pickup and
/// destination BEFORE boarding, watch actual cargo, and return if the
/// destination becomes unsafe. An expired loaded ticket is not released
/// to arbitrary generic transport movement.
pub(super) fn specialist_transports(
    brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
) {
    let now=obs.tick();
    if now%15!=0{return;}
    let taxi_only=now%60!=0;
    let idle_engineer=||brain.census.units.iter().any(|u|
        u.traits.engineer&&u.controllable()&&!u.in_service()
        &&brain.tracked.tasks.get(u.entity_id).is_none()
        &&!brain.specialist_shuttles.values().any(|trip|trip.has_passenger(u.entity_id))
        &&!brain.tracked.held(now,u.entity_id));
    let taxi_due=taxi_only&&idle_engineer();
    if brain.specialist_shuttles.is_empty() && taxi_only&&!taxi_due{return;}
    let visible:Vec<_>=obs.visible_enemy_entities().filter(|e|
        !obs.object_type(rules,e.type_id).is_some_and(|ty|ty.underwater)
            || obs.naval_contact_visible(e.entity_id)).collect();
    // Keep other appointments visible during this review. Removing the
    // entire map temporarily hid their passenger and prize reservations.
    let mut active:Vec<_>=brain.specialist_shuttles.keys().copied().collect();
    let n=active.len();
    if n>0{active.rotate_left((now/15) as usize%n);}
    let mut issued=0usize;
    for carrier in active {
        let Some(mut plan)=brain.specialist_shuttles.remove(&carrier)else{continue;};
        if super::p3_transport_enabled()&&plan.initial_boarding.is_some(){
            // Synchronous receipts are required. Do not carry a provisional
            // handoff into the next review or replace the old native walk.
            if let Some((actor,at))=plan.initial_boarding{
                brain.tracked.tasks.settle_request(at,actor,Goal::Enter{target:carrier},false);
                log::info!("auto play: p3_ferry_transfer_unconfirmed tick={now} carrier={carrier} actor={actor}");
            }
            brain.ferry_retry.insert(carrier,now.saturating_add(180));
            continue;
        }
        if !obs.owns_object(carrier)||obs.owned_by_hand(carrier)
            || obs.health(carrier).is_none_or(|hp|hp<=0)
            || plan.passengers.iter().any(|p|obs.owned_by_hand(p.actor))
            || (obs.passengers(carrier)>0 && obs.own_entities().any(|p|
                obs.inside_transport(p.entity_id)==Some(carrier)
                    && obs.owned_by_hand(p.entity_id)))
        {continue;}
        let Some(boat)=obs.entity_type(rules,carrier) else{continue;};
        let Some(mode)=specialist_ferry_mode(rules,boat) else{continue;};
        let Some((cell,_))=obs.object_cell_and_type(carrier) else{continue;};
        let leg=if plan.returning{plan.return_post}else if plan.departed{
            Some(plan.drop)
        }else{Some(plan.origin)};
        if leg.is_some_and(|at|ferry_made_progress(plan.last_carrier,cell,at)){
            plan.last_carrier=cell;plan.progress=now;
        }
        let was_departed=plan.departed;
        let was_returning=plan.returning;
        let mut remaining=Vec::new();
        for mut p in std::mem::take(&mut plan.passengers) {
            let id=p.actor;
            if !obs.owns_object(id)||obs.health(id).is_none_or(|hp|hp<=0){continue;}
            let loaded=obs.inside_transport(id)==Some(carrier);
            if loaded {
                if !p.boarded{
                    plan.progress=now;
                    if super::p3_transport_enabled(){
                        log::info!("auto play: p3_ferry_boarded tick={now} carrier={carrier} actor={id} target={} capture={} gunner={}",
                            plan.target,plan.capture,boat.gunner);
                    }
                }
                p.boarded=true;p.landed_at=None;p.handoff_at=None;p.landing_confirmed=false;p.refusals=0;
                remaining.push(p);continue;
            }
            if p.boarded {
                // The actual exit (not the Unload request) starts a bounded
                // handoff. While the native passenger has no current cell,
                // keep the ticket but do not issue another unload or click.
                if p.landed_at.is_none(){brain.tracked.cancel_for_safety(id);}
                if plan.departed && !plan.returning && obs.inside_transport(id).is_none(){
                    let first_landing=p.landed_at.is_none();
                    let landed=*p.landed_at.get_or_insert(now);
                    p.handoff_at=None; // synchronous receipt absent: never credit it
                    if first_landing{
                        plan.progress=now;
                        plan.until=plan.until.max(now.saturating_add(180));
                        log::debug!("auto play: ap016_ferry_exit tick={now} carrier={carrier} passenger={id} target={}",plan.target);
                    }
                    if !landing_pending(now,landed){
                        log::debug!("auto play: ap016_ferry_end tick={now} actor={id} target={} reason=handoff_timeout",plan.target);
                        continue;
                    }
                    let Some(at)=obs.observed_object_cell(id)else{
                        remaining.push(p);continue;
                    };
                    // A delayed native cell does not certify arrival at the
                    // intended drop. On the first usable position require
                    // the same landing vicinity as before.
                    if !p.landing_confirmed{
                        if cell_distance(at,plan.drop)>8{continue;}
                        if super::p3_transport_enabled(){
                            let Some(unit)=brain.census.unit(id).filter(|u|u.controllable())else{
                                remaining.push(p);continue;
                            };
                            let Some(person)=obs.object_type(rules,unit.type_id)else{continue;};
                            let Some(target_cell)=obs.observed_object_cell(plan.target)else{
                                if !obs.is_cell_visible(plan.target_cell.0,plan.target_cell.1){
                                    remaining.push(p);
                                }
                                continue;
                            };
                            if !obs.has_zone_grid(){remaining.push(p);continue;}
                            let connected=if plan.target_static{
                                building_perimeter_reachable(rules,obs,person.movement_zone,at,plan.target)
                            }else{
                                obs.can_reach(person.movement_zone,at,target_cell)
                            };
                            if !connected{
                                log::info!("auto play: p3_ferry_exit_unconfirmed tick={now} carrier={carrier} actor={id} target={} reason=exit_disconnected",plan.target);
                                continue;
                            }
                        }
                        p.landing_confirmed=true;
                        log::info!("auto play: stable_u9_ferry_delivered tick={now} carrier={carrier} passenger={id} target={}",plan.target);
                    }
                    if !plan.capture{
                        super::advance::ordinary::resume_delivery(brain,id,plan.target,now);
                        if super::p3_transport_enabled(){
                            log::info!("auto play: p3_ferry_combat_handoff tick={now} carrier={carrier} actor={id} target={}",plan.target);
                        }
                        continue;
                    }
                    if obs.owns_object(plan.target)||brain.safety.specialist_returning(id)
                        ||brain.tracked.tasks.reserved(JobKind::Engineer,plan.target,id)
                        ||brain.specialist_shuttles.values().any(|trip|trip.reserves_capture(plan.target))
                        ||brain.census.units.iter().any(|u|u.entity_id!=id&&u.traits.engineer
                            &&super::safety::native_capture_target(obs,u)==Some(plan.target))
                    {continue;}
                    if brain.tracked.tasks.get(id).is_some_and(|j|
                        j.kind!=JobKind::Engineer||j.target!=Some(plan.target)){continue;}
                    if obs.observed_object_cell(plan.target).is_none(){
                        if !obs.is_cell_visible(plan.target_cell.0,plan.target_cell.1){remaining.push(p);}
                        continue;
                    }
                    let safe=super::site_risk::capture_direct_safe(rules,obs,
                        plan.target,plan.target_cell,&visible);
                    if !safe{continue;}
                    if brain.census.unit(id).is_some_and(|u|
                        super::safety::native_capture_target(obs,u)==Some(plan.target)) {
                        brain.tracked.tasks.claim(now,id,JobKind::Engineer,
                            Some(plan.target),Some(plan.target_cell),at);
                        log::debug!("auto play: ap016_ferry_native_handoff tick={now} actor={id} target={}",plan.target);
                        if super::p3_transport_enabled(){
                            log::info!("auto play: p3_ferry_capture_handoff tick={now} carrier={carrier} actor={id} target={} native=true",plan.target);
                        }
                        continue;
                    }
                    if cell_distance(at,plan.drop)>8{continue;}
                    let legal=brain.asset_ops.permits_capture(id,plan.target)
                        &&brain.specialist_risk_after.get(&(id,plan.target)).is_none_or(|until|now>=*until)
                        &&brain.census.unit(id).is_some_and(|u|
                            brain.safety.engineer_assignment(rules,obs,u,plan.target));
                    if legal && issued<FERRY_ORDERS && !ordered_this_frame(out,id)
                        &&issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                            TrackedKind::Capture,Some(plan.target),Some(plan.target_cell),
                            Goal::Capture{target:plan.target}) {
                        // No durable claim before the actual proposal. If it
                        // is filtered or rejected, the ledger rolls back and
                        // the ferry still owns the bounded appointment.
                        brain.tracked.tasks.claim_requested(now,id,JobKind::Engineer,
                            Some(plan.target),Some(plan.target_cell),at,Goal::Capture{target:plan.target});
                        brain.asset_ops.submitted(now,id,plan.target);
                        p.handoff_at=Some(now);
                        issued+=1;
                    }
                    remaining.push(p);
                }
                continue;
            }
            if obs.inside_transport(id).is_some(){continue;}
            let Some(at)=obs.observed_object_cell(id) else{continue;};
            if ferry_made_progress(p.last_cell,at,plan.origin){
                p.last_cell=at;p.refusals=0;plan.progress=now;
            }
            remaining.push(p);
        }
        plan.passengers=remaining;
        if plan.is_empty() {
            brain.tracked.cancel_for_safety(carrier);
            if plan.returning{
                brain.ferry_retry.insert(carrier,now.saturating_add(300));
            }
            continue;
        }
        if !plan.returning&&plan.passengers.iter().all(|p|p.landed_at.is_some()){
            // Preserve the target appointment, but there is no cargo left.
            // Hold this ticket for the bounded native handoff only.
            brain.specialist_shuttles.insert(carrier,plan);
            continue;
        }
        let loaded=plan.passengers.iter().any(|p|p.boarded&&p.landed_at.is_none());
        if plan.progress==now&&!plan.returning{
            // A long connected voyage can finish while real progress is
            // observed. Command requests and oscillation do not extend it.
            plan.until=now.saturating_add(SPECIALIST_FERRY_LEASE);
        }
        let stalled=now.saturating_sub(plan.progress)>=FERRY_STALL;
        // Absence from current vision is not evidence that the target was
        // destroyed. Known revealed landing terrain may still be approached;
        // validate live conditions again before issuing Unload.
        let target_invalid=obs.owns_object(plan.target)
            || (plan.target_static && obs.is_cell_visible(plan.target_cell.0,plan.target_cell.1)
                && obs.observed_object_cell(plan.target).is_none());
        let target_seen=obs.is_cell_visible(plan.target_cell.0,plan.target_cell.1)
            &&obs.observed_object_cell(plan.target).is_some();
        let capture_safe=!plan.capture||!target_seen
            ||super::site_risk::capture_direct_safe(rules,obs,plan.target,plan.target_cell,&visible);
        let safe_drop=capture_safe&&brain.safety.known_control_leg(rules,obs,carrier,cell,plan.drop,false)
            &&obs.is_cell_revealed(plan.drop.0,plan.drop.1)
            && ferry_reachable(obs,boat,mode,cell,plan.drop)
            && ferry_leg(rules,obs,carrier,&visible,cell,plan.drop)
            && plan.passengers.iter().all(|p|
                ferry_leg(rules,obs,p.actor,&visible,plan.drop,
                    if plan.capture {plan.target_cell}else{plan.drop}));
        if target_invalid || !safe_drop || now>=plan.until || stalled {
            if !loaded {
                plan.returning=true;
                plan.departed=true;
                brain.ferry_retry.insert(carrier,now.saturating_add(600));
            }
            // A partially loaded cohort can depart after waiting passengers
            // stall; a genuinely unsafe destination requires a return.
            if loaded && stalled && !plan.departed && safe_drop && !target_invalid && now<plan.until {
                plan.departed=true;
                plan.progress=now;
            }else{
                plan.returning=true;
                plan.departed=true;
            }
        }
        if plan.returning||plan.departed {
            // Release only the not-yet-loaded reservations. Never erase
            // an actual cargo member on a refusal or expiry.
            plan.passengers.retain(|p|{
                if p.boarded&&(p.landed_at.is_none()||!plan.returning){return true;}
                brain.tracked.cancel_for_safety(p.actor);
                if obs.own_destination_object(p.actor)==Some(carrier) {
                    if !ordered_this_frame(out,p.actor)&&issued<FERRY_ORDERS
                        && out.want(p.actor,0,Goal::Stop){issued+=1;}
                    return true;
                }
                false
            });
        }
        if plan.passengers.iter().all(|p|p.boarded){plan.departed=true;}
        if plan.departed!=was_departed||plan.returning!=was_returning{
            plan.last_carrier=cell;
            plan.progress=now;
            plan.return_post=None;
        }
        if !plan.passengers.iter().any(|p|p.boarded) && plan.departed {
            brain.tracked.cancel_for_safety(carrier);
            let moving=obs.destination(carrier)==Some(plan.origin);
            if moving && issued<FERRY_ORDERS && !ordered_this_frame(out,carrier)
                && out.want(carrier,0,Goal::Stop){issued+=1;}
            if !plan.is_empty()||moving {
                brain.specialist_shuttles.insert(carrier,plan);
            }
            continue;
        }
        if plan.is_empty(){continue;}
        if plan.departed {
            let drop=if !plan.returning {Some(plan.drop)}else{
                let guns=super::safety::envelopes(rules,obs,carrier,&visible,true);
                let passenger_guns:Vec<_>=plan.passengers.iter().map(|p|
                    super::safety::envelopes(rules,obs,p.actor,&visible,true)).collect();
                let legal=|p:(u16,u16)|ferry_reachable(obs,boat,mode,cell,p)
                    &&super::safety::safe_leg(&guns,cell,p,true)
                    &&!hostile_mining_ground(brain,p)
                    &&passenger_guns.iter().all(|g|super::safety::safe_leg(g,p,p,false));
                let old=plan.return_post;
                let selected=old.filter(|p|legal(*p)&&(!stalled||cell_distance(cell,*p)<=1))
                    .or_else(||std::iter::once(plan.origin)
                        .chain(ferry_posts(obs,cell,&[0,2,4,6,8,12]))
                        .filter(|p|legal(*p)&&(!stalled||Some(*p)!=old))
                        .min_by_key(|p|(cell_distance(*p,plan.origin),cell_distance(cell,*p),*p)))
                    .or_else(||old.filter(|p|legal(*p)));
                if selected!=old{
                    plan.return_post=selected;plan.last_carrier=cell;plan.progress=now;
                }
                selected
            };
            if let Some(drop)=drop {
                if issued<FERRY_ORDERS && !ordered_this_frame(out,carrier) {
                    let near=cell_distance(cell,drop)<=1 && obs.is_ground_walkable(cell.0,cell.1);
                    let unloading=brain.census.units.iter().any(|u|u.entity_id==carrier
                        && u.mission.known()==Some(MissionType::Unload));
                    if near && !unloading && obs.is_cell_visible(drop.0,drop.1)
                        &&(plan.returning||!plan.capture||target_seen&&capture_safe) {
                        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,carrier,
                            TrackedKind::Enter,None,Some(drop),Goal::Unload){issued+=1;}
                    }else if !near && obs.destination(carrier)!=Some(drop) && !unloading {
                        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,carrier,
                            TrackedKind::Move,None,Some(drop),Goal::Move{cell:drop}){issued+=1;}
                    }
                }
            }else if obs.destination(carrier).is_some() && !ordered_this_frame(out,carrier)
                && issued<FERRY_ORDERS && out.want(carrier,0,Goal::Stop) {issued+=1;}
            if stalled && now%450==0 {
                log::info!("auto play: stable_u9_ferry_wait tick={now} carrier={carrier} loaded={} returning={}",
                    plan.passengers.len(),plan.returning);
            }
        }else{
            if !ferry_reachable(obs,boat,mode,cell,plan.origin)
                || !ferry_leg(rules,obs,carrier,&visible,cell,plan.origin)
                || (super::p3_transport_enabled()
                    &&!brain.safety.known_control_leg(rules,obs,carrier,cell,plan.origin,false))
            {plan.until=now;}
            else if cell_distance(cell,plan.origin)>1 {
                if super::p3_transport_enabled()&&obs.has_zone_grid() {
                    // ETA already models parallel pickup. Only walk a
                    // reserved, unboarded passenger along a live safe leg.
                    // Stop short of the carrier's exact tile, and leave an
                    // actual native Enter or another service mission alone.
                    for passenger in &plan.passengers{
                        if issued>=FERRY_ORDERS{break;}
                        let actor=passenger.actor;
                        if passenger.boarded||ordered_this_frame(out,actor)
                            ||brain.tracked.held(now,actor)
                            ||obs.inside_transport(actor).is_some()
                            ||obs.own_destination_object(actor).is_some()
                            ||brain.tracked.tasks.get(actor).is_some(){continue;}
                        let Some(u)=brain.census.unit(actor)else{continue;};
                        if !u.controllable()||u.in_service()||brain.safety.reserved(rules,obs,u)
                            ||brain.safety.specialist_returning(actor)
                            ||cell_distance(u.cell,plan.origin)<=2{continue;}
                        let Some(person)=obs.object_type(rules,u.type_id)else{continue;};
                        let post=ferry_posts(obs,plan.origin,&[1,2]).into_iter()
                            .filter(|at|obs.can_reach(person.movement_zone,u.cell,*at)
                                &&brain.safety.known_control_leg(rules,obs,actor,u.cell,*at,false)
                                &&(!plan.capture||brain.safety.specialist_route(false,u.cell,*at))
                                &&ferry_leg(rules,obs,actor,&visible,u.cell,*at))
                            .min_by_key(|at|(obs.destination(actor)!=Some(*at),cell_distance(u.cell,*at),*at));
                        let Some(post)=post else{continue;};
                        if obs.destination(actor)!=Some(post)
                            &&issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,actor,
                                TrackedKind::Move,None,Some(post),Goal::Move{cell:post}){
                            issued+=1;
                            log::info!("auto play: p3_ferry_pickup_walk tick={now} carrier={carrier} actor={actor} post={post:?}");
                        }
                    }
                }
                if issued<FERRY_ORDERS && !ordered_this_frame(out,carrier)
                    && obs.destination(carrier)!=Some(plan.origin)
                    && issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,carrier,
                        TrackedKind::Move,None,Some(plan.origin),Goal::Move{cell:plan.origin})
                {issued+=1;}
            }else{
                // Native admission checks actual free cargo before each Enter.
                // One new boarding request per carrier per review, no
                // simultaneous overbooking of the same native radio contact.
                if let Some(p)=plan.passengers.iter().find(|p|!p.boarded
                    && obs.own_destination_object(p.actor)!=Some(carrier)
                    && !ordered_this_frame(out,p.actor)
                    && obs.can_enter_transport(rules,p.actor,carrier))
                {
                    if issued<FERRY_ORDERS && issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                        p.actor,TrackedKind::Enter,Some(carrier),Some(cell),Goal::Enter{target:carrier})
                    {issued+=1;}
                }
            }
        }
        brain.specialist_shuttles.insert(carrier,plan);
    }
    brain.ferry_retry.retain(|id,end|obs.owns_object(*id)&&now<*end);
    if (taxi_only&&!taxi_due) || brain.director.under_attack_now() || brain.director.recovering_under_fire(){return;}
    let aa_stock=std::cell::OnceCell::new();
    let mut carriers:Vec<_>=brain.census.units.iter().filter(|u|u.controllable()
        && !u.in_service() && u.health_permille>=700
        && !brain.specialist_shuttles.contains_key(&u.entity_id)
        && !brain.ferry_retry.contains_key(&u.entity_id)
        && obs.passengers(u.entity_id)==0 && !ordered_this_frame(out,u.entity_id)
        && !brain.tracked.held(now,u.entity_id)
        && !brain.census.factory_handoffs.contains_key(&u.entity_id)
        && obs.entity_type(rules,u.entity_id).is_some_and(|ty|{
            specialist_ferry_mode(rules,ty).is_some()
            &&(!taxi_only||ty.gunner)
            &&(!ty.gunner||(brain.census.main_available(u)
                &&brain.tracked.tasks.get(u.entity_id).is_none()
                &&!brain.joint_ops.reserves(u.entity_id)
                &&!brain.repair_ifv_pending.contains_key(&u.entity_id)
                &&!brain.tracked.pending_enterers(now,u.entity_id).any(|_|true)
                &&obs.attack_target(u.entity_id).is_none()
                &&(obs.destination(u.entity_id).is_none()
                    || (super::advance::ordinary::assigned_target(brain,u.entity_id).is_none()
                        && brain.census.rally.is_some_and(|rally|
                            obs.destination(u.entity_id).is_some_and(|post|
                                cell_distance(post,rally)<=3))))
                &&!super::composition::preserve_air_carrier(rules,obs,u,
                    *aa_stock.get_or_init(||super::composition::boarding_air_stock(brain,rules,obs)))
                &&!obs.visible_enemies_in_box(u.cell,18).iter().any(|e|
                    super::siege_counter::combat_air_actor(rules,obs,e.entity_id)
                        &&obs.can_hurt(rules,e.entity_id,u.entity_id))))
        }))
        .copied().collect();
    carriers.sort_by_key(|u|u.entity_id);
    let carrier_count=carriers.len();
    if carrier_count==0{return;}
    carriers.rotate_left((now/60) as usize%carrier_count);
    let objectives=ferry_probe_objectives(ferry_objectives(brain,rules,obs,&visible),now/60);
    if objectives.is_empty()&&!super::p3_transport_enabled(){return;}
    let mut planned=0usize;
    'carriers:for carrier in carriers.into_iter().take(8) {
        let id=carrier.entity_id;
        let Some(boat)=obs.entity_type(rules,id) else{continue;};
        // Do not let two freshly reserved IFVs consume the same AA margin.
        if boat.gunner&&(planned>0||brain.specialist_shuttles.keys().any(|carrier|
            obs.entity_type(rules,*carrier).is_some_and(|ty|ty.gunner))){continue;}
        if !taxi_only&&issued<FERRY_ORDERS
            &&try_walking_engineer_taxi(brain,rules,obs,out,&carrier,&visible){
            issued+=1;planned+=1;
            if planned>=2{return;}
            continue 'carriers;
        }
        if objectives.is_empty(){continue;}
        let mut passengers:Vec<_>=brain.census.units.iter().filter(|u|u.entity_id!=id
            && u.controllable() && !u.in_service() && u.health_permille>=700
            && !u.traits.harvester && !u.traits.yard_maker && !u.traits.aircraft
            && !u.traits.irreplaceable && !u.traits.carries && !u.traits.suicide
            && (u.traits.engineer || (brain.census.main_available(u)
                && !brain.census.mobile_aa.contains(&u.entity_id)))
            && !brain.specialist_shuttles.values().any(|p|p.has_passenger(u.entity_id))
            && !brain.tracked.held(now,u.entity_id)
            && brain.tracked.tasks.get(u.entity_id).is_none()
            && !brain.joint_ops.reserves(u.entity_id)
            && !super::advance::siege_member(brain,now,u.entity_id)
            && !ordered_this_frame(out,u.entity_id)
            && obs.inside_transport(u.entity_id).is_none()
            && obs.attack_target(u.entity_id).is_none()
            && obs.can_enter_transport(rules,u.entity_id,id)).copied().collect();
        passengers.sort_by_key(|u|(!u.traits.engineer,cell_distance(u.cell,carrier.cell),u.entity_id));
        // Rotate the tail instead of permanently ignoring more distant
        // passengers after the cheap nearest-candidate fast path.
        let head=passengers.len().min(6);
        let tail=passengers.len()-head;
        if tail>0{passengers[head..].rotate_left((now/60) as usize%tail);}
        for u in passengers.iter().take(12) {
            if taxi_only&&!u.traits.engineer{continue;}
            for &(site,capture) in &objectives {
                if boat.gunner&&(!capture||!u.traits.engineer){continue;}
                if !ferry_passenger_for(brain,rules,obs,u,site,capture)
                    || (capture && brain.specialist_shuttles.values().any(|p|p.target==site.entity_id&&p.capture))
                {continue;}
                let Some((origin,drop))=ferry_destination(brain,rules,obs,u.entity_id,id,
                    carrier.cell,site,capture,&visible) else{continue;};
                let Some(person)=obs.entity_type(rules,u.entity_id) else{continue;};
                let mut reserved=ferry_size(person);
                if reserved>boat.passengers {continue;}
                let mut cohort=vec![FerryPassenger{actor:u.entity_id,boarded:false,landed_at:None,handoff_at:None,landing_confirmed:false,last_cell:u.cell,refusals:0}];
                if !capture {
                    for other in &passengers {
                        if other.entity_id==u.entity_id || !ferry_passenger_for(brain,rules,obs,other,site,false)
                        {continue;}
                        let Some(kind)=obs.entity_type(rules,other.entity_id) else{continue;};
                        let size=ferry_size(kind);
                        if reserved.saturating_add(size)>boat.passengers
                            || !ferry_passenger_route(rules,obs,other.entity_id,boat,carrier.cell,
                                origin,drop,site,false,&visible) {continue;}
                        reserved=reserved.saturating_add(size);
                        cohort.push(FerryPassenger{actor:other.entity_id,boarded:false,landed_at:None,handoff_at:None,landing_confirmed:false,last_cell:other.cell,refusals:0});
                    }
                    // A lone combat taxi can reinforce a real local force;
                    // an isolated contested landing needs a cohesive cargo.
                    let contested=visible.iter().any(|e|cell_distance(e.cell,site.cell)<=12
                        && obs.can_hurt(rules,e.entity_id,u.entity_id));
                    let local=brain.census.units.iter().any(|ally|
                        brain.census.main_available(ally)&&ally.entity_id!=u.entity_id
                            && cell_distance(ally.cell,drop)<=12
                            && !cohort.iter().any(|p|p.actor==ally.entity_id)
                            && obs.can_contribute_attack(rules,ally.entity_id,site.entity_id));
                    if contested && cohort.len()<2 && !local{continue;}
                }
                let ids:Vec<_>=cohort.iter().map(|p|p.actor).collect();
                brain.specialist_shuttles.insert(id,SpecialistShuttle{
                    passengers:cohort,target:site.entity_id,target_cell:site.cell,capture,
                    target_static:obs.object_type(rules,site.type_id).is_some_and(|ty|
                        ty.category==ObjectCategory::Building),drop,origin,
                    until:now.saturating_add(SPECIALIST_FERRY_LEASE),departed:false,returning:false,
                    initial_boarding:None,return_post:None,last_carrier:carrier.cell,progress:now,
                });
                brain.census.unavailable.insert(id);
                for actor in ids.iter().copied() {
                    brain.census.unavailable.insert(actor);
                    brain.tracked.cancel_for_safety(actor);
                }
                log::info!("auto play: stable_u9_ferry_plan tick={now} carrier={id} passengers={ids:?} target={} pickup={origin:?} drop={drop:?}",site.entity_id);
                planned+=1;
                // Work quota, not a global voyage cap. The next carrier
                // sees the just-created reservations before borrowing cargo.
                if planned>=2{return;}
                continue 'carriers;
            }
        }
    }
}

/// Recover already-loaded unassigned carriers (e.g. after save/load).
/// Do not board random idle infantry or drive to the lexicographically
/// first enemy cell. Actual cargo is unloaded on a safe local ground post.
pub(super) fn transports(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox) {
    if obs.tick()%30!=0 {return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut carriers:Vec<_>=brain.census.units.iter().filter(|u|u.controllable() && !u.in_service()
        && !brain.specialist_shuttles.contains_key(&u.entity_id)
        && obs.passengers(u.entity_id)>0 && !ordered_this_frame(out,u.entity_id))
        .copied().collect();
    let n=carriers.len();
    if n>0{carriers.rotate_left((obs.tick()/30) as usize%n);}
    for u in carriers.into_iter().take(4) {
        let id=u.entity_id;
        let Some(ty)=obs.entity_type(rules,id) else{continue;};
        let Some(mode)=ferry_mode(rules,ty) else{continue;};
        if u.mission.known()==Some(MissionType::Unload) {continue;}
        let cargo:Vec<_>=obs.own_entities().filter(|p|obs.inside_transport(p.entity_id)==Some(id)).collect();
        if cargo.is_empty() || cargo.iter().any(|p|obs.owned_by_hand(p.entity_id)) {continue;}
        let post=ferry_posts(obs,u.cell,&[0,2,4,6,8,12]).into_iter().filter(|p|
            ferry_reachable(obs,ty,mode,u.cell,*p) && ferry_leg(rules,obs,id,&visible,u.cell,*p)
            && !hostile_mining_ground(brain,*p)
            && !visible.iter().any(|e|cell_distance(e.cell,*p)<=9
                && cargo.iter().any(|passenger|obs.can_hurt(rules,e.entity_id,passenger.entity_id))))
            .min_by_key(|p|(cell_distance(u.cell,*p),*p));
        if let Some(post)=post {
            if cell_distance(u.cell,post)<=1 && obs.is_ground_walkable(u.cell.0,u.cell.1) {
                let _=issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                    TrackedKind::Enter,None,Some(post),Goal::Unload);
            }else if obs.destination(id)!=Some(post) {
                let _=issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                    TrackedKind::Move,None,Some(post),Goal::Move{cell:post});
            }
        }
    }
}

/// Persistent maritime contacts use the same tracked/native order boundary
/// as ground forces. Review a rotating cohort; do not truncate the fleet.
pub(super) fn naval_operations(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    use crate::sim::control::observation::Engage;
    if obs.tick()%15!=0{return;}
    let visible:Vec<_>=obs.visible_enemy_entities().filter(|e|
        !obs.object_type(rules,e.type_id).is_some_and(|ty|ty.underwater)
            || obs.naval_contact_visible(e.entity_id)).collect();
    let mut ships:Vec<_>=brain.census.units.iter().filter(|u|
        super::naval::sea_unit(brain,rules,obs,u)
        && !brain.tracked.held(obs.tick(),u.entity_id)
        && brain.tracked.tasks.get(u.entity_id).is_none()
        && !brain.census.factory_handoffs.contains_key(&u.entity_id)
        && obs.passengers(u.entity_id)==0).copied().collect();
    ships.sort_unstable_by_key(|u|u.entity_id);
    if ships.is_empty(){return;}
    let mut landing_targets:BTreeSet<_>=super::naval::landing_threats(brain,rules,obs)
        .into_iter().chain(super::naval::shore_support(brain,rules,obs)).map(|e|e.entity_id).collect();
    if let Some(target)=super::composition::cross_region_target(brain,rules,obs){
        landing_targets.insert(target);
    }
    let total=ships.len();
    if obs.tick()%60==0 || brain.maritime.tasks.is_empty() {
        super::naval::plan_contacts(brain,rules,obs,&ships,&visible);
    }
    if obs.tick()%600==0 &&brain.maritime.repeat_suppressed>0 {
        log::info!("auto play: rc12_naval_repeat_suppressed tick={} count={}",
            obs.tick(),brain.maritime.repeat_suppressed);
        brain.maritime.repeat_suppressed=0;
    }
    ships.rotate_left(brain.maritime.cursor%total);
    let mut visited=0usize;
    let mut issued=0usize;
    let mut assigned=Vec::new();
    for u in ships.into_iter().take(24) {
        if issued>=4{break;}
        visited+=1;
        let id=u.entity_id;
        if ordered_this_frame(out,id){continue;}
        let Some(ty)=obs.entity_type(rules,id) else{continue;};
        let guns=super::safety::envelopes(rules,obs,id,&visible,true);
        let native=obs.attack_target(id);
        let safe_here=super::safety::safe_leg(&guns,u.cell,u.cell,false)
            &&brain.safety.known_control_leg(rules,obs,id,u.cell,u.cell,false);
        let safe_native=u.mission.known()==Some(MissionType::Attack)&&safe_here;
        let mut targets:Vec<_>=visible.iter().filter_map(|e|{
            if !brain.maritime.attack_allowed(id,e.entity_id,obs.tick())
                || super::advanced::protect_controlled_friend(brain,rules,obs,id,e.entity_id)
                || !obs.can_hurt(rules,id,e.entity_id)
                || !admits(rules,obs,id,&Goal::Attack{target:e.entity_id})
                || obs.visible_enemy_invulnerable(e.entity_id)
                || active_capture_prize(brain,rules,obs,*e)
            {return None;}
            let enemy=obs.object_type(rules,e.type_id)?;
            let sea=enemy.naval||enemy.underwater;
            let air=super::siege_counter::combat_air_actor(rules,obs,e.entity_id);
            let fire=if !air {super::naval::live_fire(rules,obs,id,enemy)}else{Default::default()};
            let ready=obs.engage(rules,id,e.entity_id)==Engage::Ready;
            if !sea&&!air&&fire.output90_milli==0{return None;}
            let reach=if !sea&&!air {fire.reach_cells}else{
                super::tactics::actual_threat_reach(rules,obs,id,e.entity_id).max(fire.reach_cells)};
            if reach<=0 && !ready{return None;}
            let priority=if super::tactics::actor_control_reach(rules,obs,e.entity_id).is_some(){0}
                else if sea{1}else if landing_targets.contains(&e.entity_id){2}
                else if enemy.is_base_defense{3}
                else if enemy.category==ObjectCategory::Building{4}else{5};
            let committed=brain.maritime.tasks.get(&id).is_some_and(|(old,_)|*old==e.entity_id)
                || obs.attack_target(id)==Some(e.entity_id);
            let preserve=ready&&safe_native&&native==Some(e.entity_id);
            Some((!preserve,!ready,priority,!committed,cell_distance(u.cell,e.cell),
                e.entity_id,*e,reach,sea,fire.output90_milli))
        }).collect();
        targets.sort_by_key(|(preserve,ready,p,committed,d,id,_,_,_,_)|
            (*preserve,*ready,*p,*committed,*d,*id));
        let mut working=false;
        for (_,not_ready,_,_,_,target,e,reach,sea,output) in targets {
            if !not_ready {
                // Do not create or renew a shore attack inside a threat box.
                // The existing safety owner handles the actual retreat.
                if !brain.safety.known_control_leg(rules,obs,id,u.cell,u.cell,false)
                    ||(!safe_here&&!sea){continue;}
                if obs.attack_target(id)==Some(target) {
                    brain.maritime.tasks.insert(id,(target,e.cell));working=true;break;
                }
                // L2 confirmed a same-target Attack recently. Rearming or
                // a transiently empty native target pointer is not proof
                // that its mission failed. Bounded retry after 180 ticks.
                if super::naval::same_target_lease(brain.maritime.attack_lease.get(&id),target,obs.tick()){
                    brain.maritime.repeat_suppressed=brain.maritime.repeat_suppressed.saturating_add(1);
                    brain.maritime.tasks.insert(id,(target,e.cell));working=true;break;
                }
                if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                    TrackedKind::Attack,Some(target),Some(e.cell),Goal::Attack{target})
                {
                    brain.maritime.tasks.insert(id,(target,e.cell));
                    issued+=1;working=true;break;
                }
                continue;
            }
            // A legal water pursuit is different from sailing to a building's
            // ground cell. A matching ASW hull may close its own target's
            // range under a bounded exchange estimate, but not through an
            // unrelated battery envelope.
            if sea && output>0 && obs.known_water_cell(e.cell.0,e.cell.1)
                && obs.can_reach(ty.movement_zone,u.cell,e.cell)
            {
                let post=super::safety::approach_post(u.cell,e.cell,reach);
                let safe=obs.known_water_cell(post.0,post.1)
                    &&obs.can_reach(ty.movement_zone,u.cell,post)
                    &&super::safety::safe_leg(&guns,u.cell,post,false)
                    &&brain.safety.known_control_leg(rules,obs,id,u.cell,post,false);
                let viable=!safe&&brain.safety.known_control_leg(rules,obs,id,u.cell,post,false)
                    &&super::naval::local_entry(brain,rules,obs,&u,e,&visible);
                if safe||viable {
                    if obs.attack_target(id)==Some(target) {
                        brain.maritime.tasks.insert(id,(target,e.cell));working=true;break;
                    }
                    if super::naval::same_target_lease(brain.maritime.attack_lease.get(&id),target,obs.tick()){
                        brain.maritime.repeat_suppressed=brain.maritime.repeat_suppressed.saturating_add(1);
                        brain.maritime.tasks.insert(id,(target,e.cell));working=true;break;
                    }
                    if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                        TrackedKind::Attack,Some(target),Some(e.cell),Goal::Attack{target})
                    {
                        brain.maritime.tasks.insert(id,(target,e.cell));
                        issued+=1;working=true;break;
                    }
                }
            }
            // For shore targets choose actual reachable water firing posts.
            // Keep a live satisfactory destination rather than reset it.
            let mut best=None;
            for r in [(reach-1).max(1),(reach-3).max(1)] {
                for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r*2/3,r*2/3),
                    (-r*2/3,r*2/3),(r*2/3,-r*2/3),(-r*2/3,-r*2/3)] {
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(e.cell.0)+dx),
                        u16::try_from(i32::from(e.cell.1)+dy)) else{continue;};
                    let post=(x,y);
                    if !obs.known_water_cell(x,y) || !obs.can_reach(ty.movement_zone,u.cell,post)
                        || !super::safety::safe_leg(&guns,u.cell,post,false)
                        || !brain.safety.known_control_leg(rules,obs,id,u.cell,post,false) {continue;}
                    let crowd=assigned.iter().filter(|p|cell_distance(**p,post)<=2).count();
                    let score=(obs.destination(id)!=Some(post),crowd,cell_distance(u.cell,post),post);
                    if best.is_none_or(|old|score<old){best=Some(score);}
                }
            }
            let Some((_,_,_,post))=best else{continue;};
            if obs.destination(id)==Some(post) {
                brain.maritime.tasks.insert(id,(target,e.cell));working=true;break;
            }
            if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Move,None,Some(post),Goal::Move{cell:post})
            {
                brain.maritime.tasks.insert(id,(target,e.cell));assigned.push(post);
                issued+=1;working=true;break;
            }
        }
        if working{continue;}
        if let Some((contact,post))=super::naval::search_cell(brain,rules,obs,&u)
            .filter(|(_,post)|brain.safety.known_control_leg(rules,obs,id,u.cell,*post,false)) {
            if obs.destination(id)==Some(post) {
                brain.maritime.tasks.insert(id,(contact,post));continue;
            }
            if super::safety::safe_leg(&guns,u.cell,post,false)
                && issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                    TrackedKind::Move,None,Some(post),Goal::Move{cell:post})
            {
                brain.maritime.tasks.insert(id,(contact,post));issued+=1;working=true;
                log::debug!("auto play: stable_u9_sea_search tick={} actor={id} contact={contact} cell={post:?}",obs.tick());
            }
        }else if let Some((carrier,post))=super::naval::landing_support(brain,rules,obs,&u,&visible)
            .filter(|(_,post)|brain.safety.known_control_leg(rules,obs,id,u.cell,*post,false)){
            if cell_distance(u.cell,post)<=1||obs.destination(id)==Some(post){
                brain.maritime.tasks.insert(id,(carrier,post));continue;
            }
            if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Move,None,Some(post),Goal::Move{cell:post}){
                brain.maritime.tasks.insert(id,(carrier,post));
                issued+=1;working=true;
                log::debug!("auto play: stable_u18_landing_support tick={} ship={id} carrier={carrier} post={post:?}",obs.tick());
            }
        }else if brain.maritime.tasks.get(&id).is_some_and(|(target,_)|
            !brain.maritime.contacts.contains_key(target)
                && !obs.visible_enemy_contains(*target))
        {
            brain.maritime.tasks.remove(&id);
        }
        // Only cancel this expired native attack if no safe replacement,
        // sea search or landing support was accepted. Never reset a fleet.
        if !working&&issued<4&&!ordered_this_frame(out,id)
            &&u.mission.known()==Some(MissionType::Attack)
            &&native.is_some_and(|target|!brain.maritime.attack_allowed(id,target,obs.tick())){
            if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Guard,None,None,Goal::Stop){
                issued+=1;
                log::debug!("auto play: ap007_sea_attack_release tick={} actor={id} old={native:?}",obs.tick());
            }
        }
    }
    brain.maritime.cursor=(brain.maritime.cursor%total+visited)%total;
}

#[cfg(all(test,tests_sim_p_s))]
mod transport_tests {
    use super::*;
    #[test]
    fn eta_compares_waiting_and_unloading_against_walking() {
        assert!(ferry_eta_saves(false,10,4,5,2,2,8,2));
        assert!(!ferry_eta_saves(true,10,4,5,2,2,8,2));
        assert!(ferry_eta_saves(true,60,4,20,1,2,52,7));
        assert!(!ferry_eta_saves(true,60,4,20,1,200,52,7));
    }
    #[test]
    fn u18_ferry_motion_is_progress_only_toward_the_same_appointment(){
        let target=(30,10);
        assert!(ferry_made_progress((5,10),(8,10),target));
        assert!(!ferry_made_progress((8,10),(5,10),target));
        assert!(!ferry_made_progress((8,10),(8,12),target));
        assert_eq!(ferry_eta(4,20,1,2,52,7),505);
    }
    #[test]
    fn ap020_p3_ferry_same_target_taxi_requires_real_savings(){
        assert!(ferry_eta_saves(true,60,4,12,2,0,54,4));
        assert!(!ferry_eta_saves(true,8,4,12,2,0,6,2));
        assert!(!ferry_eta_saves(true,60,4,12,0,100,54,4));
        assert!(!ferry_eta_saves(true,60,4,0,0,0,54,4));
    }

    #[test]
    fn cancellation_releases_only_waiting_members() {
        let mut ticket=SpecialistShuttle{
            passengers:vec![FerryPassenger{actor:1,boarded:true,landed_at:None,handoff_at:None,landing_confirmed:false,last_cell:(4,5),refusals:0},
                FerryPassenger{actor:2,boarded:false,landed_at:None,handoff_at:None,landing_confirmed:false,last_cell:(4,5),refusals:0}],
            target:3,target_cell:(30,30),capture:false,target_static:true,drop:(24,24),origin:(4,5),
            until:3600,departed:false,returning:false,initial_boarding:None,return_post:None,last_carrier:(4,5),progress:0,
        };
        ticket.boarding_refused(2);
        ticket.boarding_refused(2);
        assert!(ticket.has_passenger(2));
        ticket.boarding_refused(2);
        assert!(!ticket.has_passenger(2));
        assert!(ticket.has_passenger(1));
        ticket.cancel_waiting(1);
        assert!(ticket.returning&&!ticket.is_empty());
    }
    #[test]
    fn ap012_landing_handoff_is_bounded_and_not_cargo(){
        assert!(landing_pending(1179,1000));
        assert!(!landing_pending(1180,1000));
        let mut ticket=SpecialistShuttle{
            passengers:vec![FerryPassenger{actor:1,boarded:true,landed_at:Some(1000),handoff_at:None,landing_confirmed:false,last_cell:(24,24),refusals:0}],
            target:3,target_cell:(30,30),capture:true,target_static:true,drop:(24,24),origin:(4,5),
            until:3600,departed:true,returning:false,initial_boarding:None,return_post:None,last_carrier:(24,24),progress:1000,
        };
        ticket.cancel_waiting(1);
        assert!(ticket.is_empty()&&!ticket.returning);
    }
    #[test]
    fn ap016_ferry_handoff_waits_for_exact_native_receipt(){
        let mut ticket=SpecialistShuttle{
            passengers:vec![FerryPassenger{actor:1,boarded:true,landed_at:Some(1000),
                handoff_at:Some(1020),landing_confirmed:true,last_cell:(24,24),refusals:0}],
            target:3,target_cell:(30,30),capture:true,target_static:true,drop:(24,24),origin:(4,5),
            until:1180,departed:true,returning:false,initial_boarding:None,return_post:None,last_carrier:(24,24),progress:1000,
        };
        let goal=Goal::Capture{target:3};
        assert!(!ticket.settle_handoff(1019,1,goal,true));
        assert!(!ticket.settle_handoff(1020,2,goal,true));
        assert!(!ticket.settle_handoff(1020,1,Goal::Capture{target:4},true));
        assert!(ticket.settle_handoff(1020,1,goal,false));
        assert!(ticket.reserves_capture(3));
        assert!(!ticket.settle_handoff(1020,1,goal,true));
        ticket.passengers[0].handoff_at=Some(1060);
        assert!(ticket.settle_handoff(1060,1,goal,true));
        assert!(ticket.is_empty());
        assert!(!ticket.reserves_capture(3));
    }

    #[test]
    fn ap016_ferry_deferral_does_not_consume_native_refusal_budget(){
        let mut ticket=SpecialistShuttle{
            passengers:vec![FerryPassenger{actor:1,boarded:true,landed_at:Some(1000),
                handoff_at:Some(1020),landing_confirmed:true,last_cell:(24,24),refusals:0}],
            target:3,target_cell:(30,30),capture:true,target_static:true,drop:(24,24),origin:(4,5),
            until:1180,departed:true,returning:false,initial_boarding:None,return_post:None,last_carrier:(24,24),progress:1000,
        };
        let goal=Goal::Capture{target:3};
        assert!(ticket.settle_handoff(1020,1,goal,false));
        assert_eq!(ticket.passengers[0].refusals,0);
        for now in [1050,1080]{
            ticket.passengers[0].handoff_at=Some(now);
            assert!(!ticket.refuse_handoff(now,1,goal));
            assert!(!ticket.refuse_handoff(now,1,goal)); // duplicate receipt
        }
        assert_eq!(ticket.passengers[0].refusals,2);
        ticket.passengers[0].handoff_at=Some(1110);
        assert!(ticket.refuse_handoff(1110,1,goal));
        assert!(ticket.is_empty());
    }

    #[test]
    fn ap016_aborted_ferry_cannot_transfer_a_late_capture_receipt(){
        let mut ticket=SpecialistShuttle{
            passengers:vec![FerryPassenger{actor:1,boarded:true,landed_at:Some(1000),
                handoff_at:Some(1020),landing_confirmed:true,last_cell:(24,24),refusals:0}],
            target:3,target_cell:(30,30),capture:true,target_static:true,drop:(24,24),origin:(4,5),
            until:1180,departed:true,returning:false,initial_boarding:None,return_post:None,last_carrier:(24,24),progress:1000,
        };
        ticket.abort_route();
        assert!(!ticket.settle_handoff(1020,1,Goal::Capture{target:3},true));
        assert!(!ticket.reserves_capture(3));
    }

    #[test]
    fn retail_transport_modes_are_derived_from_rules() {
        let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules() else{return;};
        if let Some(ty)=rules.object("LCRF") {assert_eq!(ferry_mode(&rules,ty),Some(FerryMode::Sea));}
        if let Some(ty)=rules.object("SHAD") {assert_eq!(ferry_mode(&rules,ty),Some(FerryMode::Air));}
        if let Some(ty)=rules.object("FV") {
            assert_eq!(ferry_mode(&rules,ty),None);
            assert_eq!(specialist_ferry_mode(&rules,ty),Some(FerryMode::Land));
        }
    }
}

/// Fire the house's charged supers at the enemy, the way a player clicks the
/// button and then the target.
///
/// Native has this decision (`AI_TryFireSW @ 0x005098F0`) but gates it on the
/// house not being human (`is_controlled_by_human`), and a brain-driven house
/// is a human's: without this step it never fires one. The decision is the
/// native one's in shape — for each charged super, in the rules' order, find a
/// target — with the target read off the ledger instead of the native value
/// table: the enemy's Construction Yard when one stands, otherwise the first
/// enemy structure.
///
/// Enemy-targeting powers strike remembered hostile structures; support
/// powers pick a relevant friendly target only when a current threat exists.
/// Two-click Chronosphere transportation remains disabled until source and
/// destination can be committed as one recoverable mission.
/// A two-click Chronosphere mission, retained until the engine confirms the
/// first click by recording its source. Expiry prevents a rejected or invalid
/// second click from monopolising abilities indefinitely.
#[derive(Debug,Clone)]
pub(super) struct ChronoTrip {
    pub(super) source_type:crate::sim::intern::InternedId,
    pub(super) warp_type:crate::sim::intern::InternedId,
    pub(super) plan:super::super_ops::ChronoPlan,
    pub(super) earliest:u64,
    deadline:u64,
    pub(super) source_queued_at:Option<u64>,
    pub(super) destination_sent_at:Option<u64>,
}

impl ChronoTrip {
    pub(super) fn waiting_actor(&self,id:u64)->bool {
        self.plan.members.iter().any(|(actor,_)|*actor==id)
    }
}

pub(super) fn chrono_partner<'r>(
    rules: &'r RuleSet, source_name: &str,
) -> Option<&'r str> {
    let source = rules.super_weapon(source_name)?;
    if source.kind != SuperWeaponKind::ChronoSphere
        || !source.pre_click || source.post_click
    { return None; }
    if rules.ares_form() {
        let warp_name = crate::sim::superweapon::ares_chrono_warp_for(rules, source)?;
        let warp = rules.super_weapon(warp_name)?;
        // Ares paid two-stage pairs require an explicit sequence ticket; do
        // not send two unbound Launch intents and pretend the warp succeeded.
        if crate::sim::superweapon::paid_pair_source(rules, warp).is_some() {
            return None;
        }
        return Some(warp_name);
    }
    let index = i32::try_from(rules.super_weapon_order.iter()
        .position(|name| name == source_name)?).ok()?;
    rules.super_weapon_order.iter().find(|name| rules.super_weapon(name)
        .is_some_and(|dest| dest.kind == SuperWeaponKind::ChronoWarp
            && dest.post_click && dest.pre_dependent == index))
        .map(String::as_str)
}

/// Source readiness/coordinate is only selection evidence. Before the
/// second click recheck the exact cohort, all translated landing cells,
/// current legal objective and same-frame native/player/tactical work.
fn complete_chrono_trip(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    out:&mut Outbox)->bool
{
    let Some(mut trip)=brain.chrono_trip.take() else{return false;};
    let now=obs.tick();
    if !obs.forces_enabled() || now>trip.deadline {
        if trip.destination_sent_at.is_none(){super::super_ops::cancel_expected_warp(brain);}
        super::super_ops::release_muster(brain);
        log::debug!("auto play: stable_u10_chrono_aborted tick={now} reason=deadline_or_scope");
        return false;
    }
    if let Some(sent)=trip.destination_sent_at {
        // A real native warp transition, not the click alone, is consumed
        // by the arrival director. Do not re-send while awaiting it.
        let observed=trip.plan.members.iter().any(|(id,_)|obs.own_warp_in_progress(*id));
        let source_recharged=obs.super_charge_state(trip.source_type)
            .is_some_and(|(active,_,_,started,_)|active&&started>=sent as i32);
        if observed||source_recharged||now.saturating_sub(sent)>=45 {
            super::super_ops::release_muster(brain);
            log::debug!("auto play: stable_u10_chrono_post tick={now} native_warp_seen={observed} source_timer_changed={source_recharged}");
            return false;
        }
        brain.chrono_trip=Some(trip);
        return true;
    }
    // Until L2 says Queued, a proposed click is not a source selection.
    // Retry the SAME plan after Capacity/command-budget Waiting; revalidate
    // the whole cohort/landing geometry before each fresh native request.
    if trip.source_queued_at.is_none() {
        if now>=trip.earliest {
            let source=trip.plan.source;
            let intent=Intent::LaunchSuperWeapon{sw_type_id:trip.source_type,cell:source};
            let legal=rules.super_weapon_order.iter().find_map(|name|
                (obs.type_id(name)==Some(trip.source_type)).then(||rules.super_weapon(name)).flatten())
                .is_some_and(|sw|super::super_ops::recheck_chrono(brain,rules,obs,sw,&trip.plan,out));
            if legal&&obs.super_target_admits(rules,trip.source_type,source)
                &&!obs.intent_on_cooldown(&intent){
                super::super_ops::proposed(brain,obs,trip.source_type,source);
                out.intent(intent);
                trip.earliest=now.saturating_add(15);
            }
        }
        brain.chrono_trip=Some(trip);
        return true;
    }
    let selection=obs.super_charge_state(trip.source_type).is_some_and(|(_,ready,held,_,_)|
        !ready&&!held)&&obs.chrono_source_cell(trip.source_type)==Some(trip.plan.source);
    if !selection || now<trip.earliest {
        brain.chrono_trip=Some(trip);
        return true;
    }
    let Some(source_sw)=rules.super_weapon_order.iter().find_map(|name|
        (obs.type_id(name)==Some(trip.source_type)).then(||rules.super_weapon(name)).flatten())
    else{super::super_ops::release_muster(brain);return false;};
    // The source's area can change before PostClick. Never teleport a
    // different group or sacrifice an organic newcomer to finish a ticket.
    if !super::super_ops::recheck_chrono(brain,rules,obs,source_sw,&trip.plan,out)
        || !obs.super_target_admits(rules,trip.warp_type,trip.plan.destination) {
        brain.chrono_trip=Some(trip);
        return true;
    }
    if brain.super_at.get(&trip.warp_type).is_some_and(|at|now<*at){
        brain.chrono_trip=Some(trip);return true;
    }
    let cell=trip.plan.destination;
    let warp=trip.warp_type;
    let intent=Intent::LaunchSuperWeapon{sw_type_id:warp,cell};
    if obs.intent_on_cooldown(&intent) {
        brain.chrono_trip=Some(trip);return true;
    }
    super::super_ops::expect_warp(brain,now,&trip.plan,obs);
    super::super_ops::proposed(brain,obs,warp,cell);
    out.intent(intent);
    // L2 intents_queued sets destination_sent_at only after native admission.
    brain.super_at.insert(warp,now.saturating_add(30));
    brain.chrono_trip=Some(trip);
    true
}

pub(super) fn supers(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let ready=obs.ready_super_weapons(rules);
    super::super_ops::observe_ready(brain,&ready);
    // PostClick is allowed even though the first PreClick consumed the only
    // ready superweapon. Check the pending pair before the empty-ready gate.
    if complete_chrono_trip(brain,rules,obs,out) {
        return;
    }
    if ready.is_empty() { return; }
    let tick = obs.tick();
    let mut fired = 0;
    for name in &rules.super_weapon_order {
        if fired >= SUPERS_PER_FRAME {
            break;
        }
        let Some(type_id) = obs.type_id(name) else {
            continue;
        };
        if !ready.contains(&type_id) {
            continue;
        }
        if brain.super_at.get(&type_id).is_some_and(|at| tick < *at) {
            continue;
        }
        let Some(super_weapon) = rules.super_weapon(name) else {
            continue;
        };
        // The lobby's SuperWeapons checkbox only disables powers explicitly
        // marked disableable by the rules. American paradrops and some other
        // support powers remain legal even when offensive supers are off.
        if !auto_power_supported(super_weapon.kind)
            || !allowed_by_shell(obs.super_weapons(), super_weapon.disableable_from_shell)
        {
            continue;
        }
        // Ares Money.Amount is a real wallet transaction (negative = cost),
        // not a harmless activation. Never spend the credits promised to the
        // income/yard recovery plan on a support power.
        if !super_launch_affordable(
            super_weapon.money_amount, obs.credits(),
            brain.yard_reserve.max(if brain.director.recovering_income() { 3_000 } else { 750 }),
        ) {
            continue;
        }
        // Chronosphere is a source click followed by a post-click Warp. Do
        // not treat it as an ordinary single-target superweapon.
        if super_weapon.kind == SuperWeaponKind::ChronoSphere {
            let Some(warp_name) = chrono_partner(rules, name) else { continue; };
            let Some(warp_type) = obs.type_id(warp_name) else { continue; };
            if !obs.forces_enabled(){continue;}
            let Some(plan)=super::super_ops::chrono_plan(brain,rules,obs,super_weapon,out) else {
                brain.super_at.insert(type_id,tick.saturating_add(90));
                continue;
            };
            let source=plan.source;
            let destination=plan.destination;
            let intent=Intent::LaunchSuperWeapon{sw_type_id:type_id,cell:source};
            if obs.intent_on_cooldown(&intent){continue;}
            log::info!("auto play: stable_u10_chrono_plan tick={tick} source={source:?} destination={destination:?} members={} objective={}",
                plan.members.len(),plan.target);
            brain.chrono_trip=Some(ChronoTrip{source_type:type_id,warp_type,plan,
                earliest:tick.saturating_add(1),deadline:tick.saturating_add(450),
                source_queued_at:None,destination_sent_at:None});
            brain.super_at.insert(type_id,tick.saturating_add(SUPER_RETRY_FRAMES));
            super::super_ops::proposed(brain,obs,type_id,source);
            out.intent(intent);
            return;
        }
        // Where it lands is the power's own answer, not one cell for all of
        // them: a paradrop is soldiers, and soldiers dropped into the enemy's
        // own base land inside everything that stands there.
        let prepared=if super_weapon.kind==SuperWeaponKind::IronCurtain{
            super::super_ops::prepared_curtain(brain,rules,obs,super_weapon,out)
        }else{None};
        if super_weapon.kind==SuperWeaponKind::IronCurtain&&prepared.is_none()
            &&super::super_ops::preparing_curtain(brain,type_id){continue;}
        let cell=match super_weapon.kind {
            SuperWeaponKind::PsychicDominator=>
                super::super_ops::dominator_cell(brain,rules,obs,super_weapon),
            SuperWeaponKind::IronCurtain=>prepared.as_ref().map(|(source,_,_,_)|*source)
                .or_else(||super::super_ops::curtain_cell(brain,rules,obs,super_weapon)),
            SuperWeaponKind::GeneticConverter=>
                super::super_ops::genetic_cell(rules,obs,super_weapon),
            SuperWeaponKind::MultiMissile|SuperWeaponKind::LightningStorm
                if !rules.ares()&&!rules.ares_form()=>
                damaging_strike_cell(brain,rules,obs,super_weapon.kind),
            _=>landing_cell(brain,rules,obs,aim_of(super_weapon.kind)),
        };
        let Some(cell)=cell else {
            brain.super_at.insert(type_id,tick.saturating_add(90));
            continue;
        };
        // Force Shield blacks out its own house. Saving one tower must not
        // shut down every powered tower, radar and production line. Only an
        // actual emergency over valuable infrastructure can justify that cost.
        if super_weapon.kind == SuperWeaponKind::ForceShield
            && rules.general.force_shield_blackout_duration > 0
            && !shield_blackout_worth_it(brain, rules, obs, cell)
        {
            continue;
        }
        if !obs.super_target_admits(rules,type_id,cell){
            brain.super_at.insert(type_id,tick.saturating_add(90));
            continue;
        }
        let intent=Intent::LaunchSuperWeapon{sw_type_id:type_id,cell};
        if obs.intent_on_cooldown(&intent){continue;}
        log::info!("auto play: super request {name} at {cell:?}");
        brain.super_at.insert(type_id,tick.saturating_add(SUPER_RETRY_FRAMES));
        if let Some((_,target,at,ids))=prepared{
            super::super_ops::expect_curtain(brain,obs,type_id,target,at,ids);
        }
        super::super_ops::proposed(brain,obs,type_id,cell);
        out.intent(intent);
        fired += 1;
    }
}

/// Negative Money.Amount is a debit; positive amounts award money. Maintain a
/// reserve even when the native command would be accepted, so a flashy launch
/// cannot bankrupt the one remaining harvester or the construction yard.
fn super_launch_affordable(money_amount: i32, credits: i32, reserve: i32) -> bool {
    // No debit means no economic opportunity cost. In particular, never
    // suppress a free American paradrop while saving for a refinery.
    if money_amount >= 0 { return true; }
    let debit = money_amount.saturating_neg();
    credits.saturating_sub(debit) >= reserve
}

/// A shield that cuts all house power is an emergency last resort. Protect
/// the home yard (or *last* refinery), not every new foreign building we have
/// just captured: trading the entire army's AA and powered towers for a remote
/// prize is normally far worse than losing the prize.
fn shield_blackout_worth_it(
    brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>, cell: (u16, u16),
) -> bool {
    let radius = rules.general.force_shield_radius.max(1);
    let Some(home) = brain.census.base_cell else { return false; };
    obs.own_entities().any(|building| {
        let Some(ty) = obs.entity_type(rules, building.entity_id) else {
            return false;
        };
        if ty.category != ObjectCategory::Building
            || !(ty.construction_yard
                || (ty.refinery && brain.census.refineries <= 1))
            || squared_distance(building.cell, home) > 12 * 12
            || super::squared_distance(building.cell, cell) > radius * radius
        {
            return false;
        }
        let incoming: i32 = obs.incoming_shots(building.entity_id)
            .fold(0i32, |sum, shot| sum.saturating_add(shot.damage.max(0)));
        let attackers = obs.visible_enemy_entities()
            .filter(|enemy| obs.attack_target(enemy.entity_id) == Some(building.entity_id))
            .count();
        shield_emergency(building.health, ty.strength, incoming, attackers)
    })
}

fn shield_emergency(health: i32, strength: i32, incoming: i32, attackers: usize) -> bool {
    // Multiple attackers alone are NOT an emergency: a blackout disables the
    // very defensive towers that could stop them. Only lethal shots in flight
    // or a critically damaged home asset under sustained fire merit a shield.
    health > 0 && (incoming >= health
        || attackers >= 2 && incoming > 0
            && i64::from(health) * 100 <= i64::from(strength.max(1)) * 20)
}

fn allowed_by_shell(super_weapons_enabled: bool, disableable_from_shell: bool) -> bool {
    super_weapons_enabled || !disableable_from_shell
}

/// How many powers one frame fires.
///
/// One. Everything that is ready was being launched on the same frame, so a
/// house that had charged a missile and a paradrop together spent both on the
/// same second and had nothing when the fight it was saving them for arrived.
const SUPERS_PER_FRAME: usize = 1;

/// Where a power of this kind belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Aim {
    /// Where the enemy's base is: a missile, a storm, a dominator.
    Enemy,
    /// Where the house's own army stands: a paradrop lands soldiers, and they
    /// have to form up before they walk into anything.
    Rally,
    /// Where the house cannot see: a spy plane, a psychic reveal.
    Recon,
    /// An important building is actually under attack now.
    Shield,
    /// A fighting vehicle is in the middle of a current battle.
    Curtain,
    /// Enemy infantry worth converting without catching friendly infantry.
    Genetic,
}

/// What a power is for, by its kind: `Type=` in the rules.
fn aim_of(kind: SuperWeaponKind) -> Aim {
    match kind {
        SuperWeaponKind::ParaDrop
        | SuperWeaponKind::AmerParaDrop
        | SuperWeaponKind::UnitDelivery => Aim::Rally,
        SuperWeaponKind::SpyPlane | SuperWeaponKind::PsychicReveal => Aim::Recon,
        SuperWeaponKind::ForceShield => Aim::Shield,
        SuperWeaponKind::IronCurtain => Aim::Curtain,
        SuperWeaponKind::GeneticConverter => Aim::Genetic,
        _ => Aim::Enemy,
    }
}

/// The cell an aim resolves to this frame.
fn landing_cell(
    brain: &AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    aim: Aim,
) -> Option<(u16, u16)> {
    match aim {
        Aim::Enemy => siege_battery_cell(brain, rules, obs)
            .or_else(|| enemy_structure_cell(brain, rules, obs)),
        // Dropped where the army is, so they arrive as a squad rather than as
        // eight soldiers walking out of the enemy's own base one at a time.
        // With no army yet, the base: they are defenders until there is one.
        Aim::Rally => safe_paradrop_cell(brain, obs),
        // Enemy structures are already known; reveal a *new* part of the map
        // first. The fog is this player's own information, not all entities.
        Aim::Recon => recon_cell(obs, brain.census.base_cell)
            .or_else(|| enemy_structure_cell(brain, rules, obs)),
        Aim::Shield => threatened_building(brain, obs, rules),
        // Actual area types are evaluated in supers(), with the complete
        // SuperWeaponType rather than an abstract Aim.
        Aim::Curtain|Aim::Genetic=>None,
    }
}

/// A direct hit against an immune building, or a tiny scratch against a
/// durable facility, is not equivalent to destroying a power plant. Compare
/// current health, the actual strike warhead and economic/military value.
fn strike_value(cost:i32,importance:i32,hp:i32,damage:i32)->i64 {
    if hp<=0 || damage<=0 {return 0;}
    let value=i64::from(cost.max(100)).saturating_mul(i64::from(importance.max(1)));
    let fraction=i64::from(damage.min(hp))*100/i64::from(hp);
    if fraction<20 {return 0;}
    if damage>=hp {value*3}
    else {value*fraction/100}
}

fn damaging_strike_cell(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    kind:SuperWeaponKind)->Option<(u16,u16)> {
    let (damage,warhead,scatter)=match kind {
        SuperWeaponKind::MultiMissile=>{
            let weapon=rules.weapon("NukePayload")?;
            (weapon.damage,weapon.warhead.as_deref()?,0)
        },
        SuperWeaponKind::LightningStorm=>(rules.general.lightning_damage,
            rules.general.lightning_warhead.as_str(),(rules.general.lightning_cell_spread/2).clamp(0,32)),
        _=>return None,
    };
    let head=rules.warhead(warhead)?;
    let spread=head.cell_spread_f64.ceil().clamp(1.0,32.0) as i32;
    let radius=spread+scatter+1;
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let protected:BTreeSet<_>=visible.iter().filter(|e|
        protected_neutral(rules,obs,e.entity_id)
        || active_capture_prize(brain,rules,obs,**e))
        .map(|e|e.entity_id).collect();
    let neutral_prizes:Vec<_>=obs.neutral_structures()
        .filter(|e|obs.is_cell_visible(e.cell.0,e.cell.1)
            && (protected_neutral(rules,obs,e.entity_id)
                || active_capture_prize(brain,rules,obs,*e)
                || brain.cover_detail.contains_key(&e.entity_id)))
        .map(|e|e.cell).collect();
    let mut buildings=Vec::new();
    for e in &visible {
        let Some(ty)=obs.object_type(rules,e.type_id) else{continue;};
        if ty.category!=ObjectCategory::Building || ty.immune
            || obs.visible_enemy_invulnerable(e.entity_id)
            || protected.contains(&e.entity_id) {continue;}
        let Some(hp)=obs.health(e.entity_id) else{continue;};
        let predicted=match obs.visible_strike_building_damage(rules,e.entity_id,damage,warhead) {
            Some(value)=>value,
            // A stock rule-only lower-confidence estimate is useful when
            // a build enables an unsupported receiver feature. Do not
            // claim native damage or a guaranteed kill in this fallback.
            None=>{
                let mult=f64::from_bits(head.interaction(ty.armor_id()).multiplier().bits());
                if !mult.is_finite() || mult<=0.0 {continue;}
                (f64::from(damage)*mult*0.7).clamp(0.0,f64::from(i32::MAX)) as i32
            }
        };
        let importance=if ty.power>0 {5}
            else if ty.weapons_factory || ty.factory_type().is_some() {5}
            else if ty.resource_destination {4}
            else if ty.is_base_defense && (brain.siege_reach.is_some()
                || brain.mine_incidents.contains_key(&e.entity_id)) {5}
            else if ty.build_const_eligible() {3}
            else {2};
        let score=strike_value(obs.cost_of(rules,ty),importance,hp,predicted);
        if score>0 {buildings.push((e.cell,score,e.entity_id));}
    }
    let own:Vec<_>=obs.own_entities().filter(|e|e.health>0
        && obs.inside_transport(e.entity_id).is_none()).collect();
    let mut best=None;
    for &(center,direct,id) in &buildings {
        if !obs.is_cell_in_playfield(center.0,center.1){continue;}
        // Never deliberately centre a strike on our own productive base or
        // an engineer's reserved capture. Use the larger storm warning
        // radius for friendly risk, not a promised destruction radius.
        if own.iter().any(|e|cell_distance(e.cell,center)<=radius
            && obs.object_type(rules,e.type_id).is_some_and(|ty|
                ty.category==ObjectCategory::Building || ty.engineer || ty.resource_gatherer))
            || visible.iter().any(|e|cell_distance(e.cell,center)<=radius
                && protected.contains(&e.entity_id))
            || neutral_prizes.iter().any(|at|cell_distance(*at,center)<=radius)
            {continue;}
        let friendly=own.iter().filter(|e|cell_distance(e.cell,center)<=radius)
            .fold(0i64,|sum,e|sum+obs.object_type(rules,e.type_id)
                .map_or(0,|ty|i64::from(obs.cost_of(rules,ty).max(100))*3));
        // Neighbour value is only an approximate bonus. Never count every
        // building in the nominal spread as a direct, lethal centre hit.
        let collateral=buildings.iter().filter(|(_,_,other)|*other!=id)
            .filter(|(cell,_,_)|cell_distance(*cell,center)<=spread)
            .fold(0i64,|sum,(_,score,_)|sum+score/5);
        let score=direct+collateral-friendly;
        if score<=0 {continue;}
        let rank=(score,std::cmp::Reverse(id),center);
        if best.is_none_or(|old|rank>old){best=Some(rank);}
    }
    if let Some((score,_,cell))=best {
        log::info!("auto play: v63_strike_target tick={} kind={kind:?} cell={cell:?} score={score}",obs.tick());
        Some(cell)
    }else{None}
}

/// Place airborne reinforcements on passable *friendly staging ground*, not
/// on the coordinate of the first fighter (which may be an aircraft, in
/// limbo, or fighting inside the enemy base). Prefer the attack squad's
/// rearward safe ground, then the base's established muster cell.
fn safe_paradrop_cell(brain: &AssistBrain, obs: &Observation<'_>) -> Option<(u16,u16)> {
    let safe = |cell: (u16,u16)| {
        obs.is_cell_in_playfield(cell.0,cell.1)
            && (!obs.has_ground_grid() || obs.is_ground_walkable(cell.0,cell.1))
            && !brain.census.enemies.iter().any(|enemy| {
                obs.is_cell_visible(enemy.cell.0,enemy.cell.1)
                    && squared_distance(enemy.cell,cell) <= 10 * 10
            })
    };
    let attack = brain.squads.squad(super::squads::Role::Attack);
    let on_front = brain.census.units.iter()
        .filter(|unit| unit.slot != super::census::Slot::Aircraft
            && unit.traits.combat && unit.controllable())
        .filter(|unit| attack.is_some_and(|squad| squad.members.contains(&unit.entity_id)))
        .filter_map(|unit| {
            super::census::rally_near(obs,unit.cell,&brain.census.home_cells)
        })
        .find(|cell| safe(*cell));
    on_front
        .or_else(|| brain.census.rally.filter(|cell| safe(*cell)))
        .or_else(|| brain.census.base_cell.and_then(|home| {
            super::census::rally_near(obs,home,&brain.census.home_cells)
                .filter(|cell| safe(*cell))
        }))
}

/// Only single-click powers with a safe, currently meaningful target are
/// autonomous. Chronosphere/ChronoWarp need a paired source/destination
/// transaction, so firing either as a single click would consume the charge.
fn auto_power_supported(kind: SuperWeaponKind) -> bool {
    spent_on_the_enemy(kind)
        || matches!(kind, SuperWeaponKind::ForceShield | SuperWeaponKind::IronCurtain
            | SuperWeaponKind::ChronoSphere)
}

/// Pick one still-shrouded *walkable* sample, farthest from home. Spy planes
/// need not be driven there, but using real terrain avoids repeatedly
/// revealing the padded fog outside the map. Stable integer ordering avoids
/// replay divergence and no live enemy coordinates are read through fog.
fn recon_cell(obs: &Observation<'_>, home: Option<(u16, u16)>) -> Option<(u16, u16)> {
    let (width, height) = obs.map_extent();
    let home = home.unwrap_or((width / 2, height / 2));
    let mut best: Option<(i32, (u16, u16))> = None;
    for y in (0..height).step_by(8) {
        for x in (0..width).step_by(8) {
            if obs.is_cell_revealed(x, y) || !obs.is_ground_walkable(x, y) {
                continue;
            }
            let cell = (x, y);
            let score = squared_distance(home, cell);
            if best.is_none_or(|(value, current)| (score, cell) > (value, current)) {
                best = Some((score, cell));
            }
        }
    }
    best.map(|(_, cell)| cell)
}

/// The Force Shield goes over the threatened *structure*, never an arbitrary
/// empty base location or an enemy. Otherwise it stays charged.
fn threatened_building(brain: &AssistBrain, obs: &Observation<'_>, rules: &RuleSet)
    -> Option<(u16, u16)>
{
    obs.own_entities()
        .filter_map(|entity| {
            let ty = obs.object_type(rules, entity.type_id)?;
            if ty.category != ObjectCategory::Building
                || !(ty.construction_yard
                    || ty.refinery && brain.census.refineries <= 1)
                || !brain.census.base_cell.is_some_and(|home|
                    squared_distance(entity.cell, home) <= 12 * 12)
            {
                return None;
            }
            let incoming: i32 = obs.incoming_shots(entity.entity_id)
                .fold(0i32, |sum, shot| sum.saturating_add(shot.damage.max(0)));
            let attackers = obs.visible_enemy_entities()
                .filter(|enemy| obs.attack_target(enemy.entity_id) == Some(entity.entity_id))
                .count();
            shield_emergency(entity.health, ty.strength, incoming, attackers).then_some((
                (ty.construction_yard, incoming, -entity.health),
                entity.cell,
            ))
        })
        .max_by_key(|(weight, cell)| (*weight, *cell))
        .map(|(_, cell)| cell)
}

/// Whether a power is aimed at an enemy cell rather than held for the house's
/// own force.
fn spent_on_the_enemy(kind: SuperWeaponKind) -> bool {
    match kind {
        SuperWeaponKind::MultiMissile
        | SuperWeaponKind::LightningStorm
        | SuperWeaponKind::ParaDrop
        | SuperWeaponKind::AmerParaDrop
        | SuperWeaponKind::SpyPlane
        | SuperWeaponKind::PsychicReveal
        | SuperWeaponKind::PsychicDominator
        | SuperWeaponKind::GeneticConverter
        | SuperWeaponKind::GenericWarhead
        | SuperWeaponKind::UnitDelivery
        // Ares' seeker picks its own target among the enemy's
        // (`AiTargetingMode::HunterSeeker`, `HouseMask::ENEMIES`), so a cell
        // of theirs is still what it is fired at.
        | SuperWeaponKind::HunterSeeker
        // A VERA power: one ion blast at the cell it is fired at, so the
        // target is an enemy's.
        | SuperWeaponKind::IonCannon => true,
        // Spent on the house's own units and buildings, or on nothing.
        SuperWeaponKind::IronCurtain
        | SuperWeaponKind::ChronoSphere
        | SuperWeaponKind::ChronoWarp
        | SuperWeaponKind::ForceShield
        | SuperWeaponKind::NoEffect => false,
        // Ares powers AI_TryFireSW leaves to team scripts
        // ([`super::super::super::super::superweapon::ai_fire::AiFireArm::None`]):
        // Protect is an Iron Curtain over the house's own force, Battery and
        // Firestorm spend on its own power, SonarPulse and EMPulse act from the
        // cannon's own cell, and DropPod is a paradrop, which `aim_of` sites on
        // the army. None of them is aimed at an enemy cell here, so the policy
        // does not fire them rather than invent a target the ported AI does not.
        SuperWeaponKind::Protect
        | SuperWeaponKind::Battery
        | SuperWeaponKind::SonarPulse
        | SuperWeaponKind::EMPulse
        | SuperWeaponKind::Firestorm
        | SuperWeaponKind::DropPod => false,
    }
}

/// When artillery has pinned our main force, a charged strike is a way to
/// break the fortified line without driving short-range units into it. This
/// uses only current visible defenders near the actual campaign objective;
/// an old enemy sighting is not permission to aim a new missile precisely.
fn siege_battery_cell(
    brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
) -> Option<(u16, u16)> {
    let center = brain.push_target?.2;
    brain.siege_reach?;
    brain.census.enemies.iter().filter_map(|enemy| {
        let ty = obs.object_type(rules, enemy.type_id)?;
        if !ty.is_base_defense || !obs.is_cell_visible(enemy.cell.0, enemy.cell.1)
            || !obs.visible_enemy_building_operational(rules, enemy.entity_id)
            || super::advance::cell_distance(enemy.cell, center) > 14
        { return None; }
        Some((super::advance::weapon_range_cells(rules, ty,
            obs.is_deployed(enemy.entity_id)),ty.strength, enemy.entity_id,enemy.cell))
    }).max_by_key(|(reach,health,id,_)| (*reach,*health,*id))
        .map(|(_,_,_,cell)| cell)
}

/// The cell a super is fired at: the enemy Construction Yard when one stands,
/// otherwise the first enemy structure in storage order.
///
/// The yard is native's own most-valued target (`AI_FindBestRallyTarget`'s
/// value table puts a Construction Yard at 100 against a power plant's 60 and a
/// tank's 2), and it is the cell a single missile decides a match at.
fn enemy_structure_cell(
    brain: &AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
) -> Option<(u16, u16)> {
    let mut first = None;
    for enemy in obs.visible_enemy_entities() {
        let Some(ty)=obs.object_type(rules,enemy.type_id) else{continue;};
        if ty.category!=ObjectCategory::Building
            || active_capture_prize(brain,rules,obs,enemy)
            || obs.visible_enemy_invulnerable(enemy.entity_id) {continue;}
        if ty.build_const_eligible() {
            return Some(enemy.cell);
        }
        first.get_or_insert(enemy.cell);
    }
    first
}

/// Whether an object is one these orders step around: an infantry, vehicle or
/// aircraft that is neither a gatherer nor a Construction Yard maker.
/// Buildings and terrain are not.
pub(super) fn is_combat_unit(rules: &RuleSet, ty: &ObjectType) -> bool {
    super::census::Traits::of(rules, ty).combat
}

#[cfg(all(test, tests_sim_p_s))]
mod tests;

#[cfg(all(test, tests_sim_p_s))]
mod v14_crate_runner_tests {
    use super::*;
    #[test]
    fn limit_active_crate_claims_not_potential_candidates() {
        assert!(crate_runner_available(0, CRATE_RUNNERS));
        assert!(crate_runner_available(1, CRATE_RUNNERS));
        assert!(crate_runner_available(3, CRATE_RUNNERS));
        assert!(!crate_runner_available(4, CRATE_RUNNERS));
        assert!(!crate_runner_available(5, CRATE_RUNNERS));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v15_superweapon_tests {
    use super::*;

    #[test]
    fn v63_strike_prefers_real_destruction_to_an_expensive_minor_scratch() {
        assert_eq!(strike_value(5000,2,2000,0),0);
        assert_eq!(strike_value(5000,2,2000,300),0);
        assert!(strike_value(800,5,600,900)>strike_value(5000,2,2000,600));
    }

    #[test]
    fn two_stage_chrono_source_is_autonomous_but_warp_is_not_a_first_click() {
        assert!(auto_power_supported(SuperWeaponKind::ChronoSphere));
        assert!(!auto_power_supported(SuperWeaponKind::ChronoWarp));
    }

    #[test]
    fn support_and_genetic_powers_never_target_enemy_buildings_by_default() {
        assert_eq!(aim_of(SuperWeaponKind::GeneticConverter), Aim::Genetic);
        assert_eq!(aim_of(SuperWeaponKind::IronCurtain), Aim::Curtain);
        assert_eq!(aim_of(SuperWeaponKind::ForceShield), Aim::Shield);
        assert_eq!(aim_of(SuperWeaponKind::AmerParaDrop), Aim::Rally);
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v16_objective_tests {
    use super::*;

    #[test]
    fn money_spies_are_worth_sending_even_when_our_wallet_is_rich() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let Some(refinery) = rules.object("GAREFN") else { return; };
        assert!(refinery.storage > 0, "refinery is a native money-spy target");
        assert!(cash_spy_target(&rules, refinery));
        assert_eq!(infiltration_value(&rules, refinery, 25_000), 8);
        assert_eq!(infiltration_value(&rules, refinery, 2_000), 9);
        if let Some(power) = rules.object("GAPOWR") {
            assert!(!cash_spy_target(&rules, power));
        }
    }

    #[test]
    fn occupied_public_infrastructure_remains_a_capture_priority() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let Some(oil) = rules.object("CAOILD") else { return; };
        assert!(strategic_public_asset(oil));
        assert!(capture_value(&rules, oil, false) >= 7);
        assert!(capture_value(&rules, oil, true) >= 8);
    }

    #[test]
    fn abandoned_yards_and_factories_outweigh_one_more_oil_well() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let (Some(yard), Some(factory), Some(oil)) = (
            rules.object("NACNST"), rules.object("GAWEAP"), rules.object("CAOILD"),
        ) else { return; };
        assert!(yard.build_const_eligible());
        assert!(factory.factory_type().is_some());
        assert!(capture_value(&rules, yard, false) > capture_value(&rules, oil, false));
        assert!(capture_value(&rules, factory, false) > capture_value(&rules, oil, false));
    }

    #[test]
    fn garrison_borrows_only_nonfiring_units_for_nearby_cover() {
        let attack = MissionId::from_known(MissionType::Attack);
        let move_mission = MissionId::from_known(MissionType::Move);
        assert!(may_garrison_from_mission(attack, true, false));
        assert!(may_garrison_from_mission(move_mission, true, false));
        assert!(!may_garrison_from_mission(attack, true, true));
        assert!(!may_garrison_from_mission(attack, false, false));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v18_execution_tests {
    use super::*;

    #[test]
    fn repair_toggle_excludes_houses_that_need_an_engineer() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let Some(plant) = rules.object("GAPOWR") else { return; };
        assert!(repair_wrench_allowed(plant));
        if let Some(house) = rules.all_objects().find(|obj| obj.can_be_occupied) {
            assert!(!repair_wrench_allowed(house));
        }
    }

    #[test]
    fn only_a_truly_disguised_spy_ignores_ordinary_soldiers() {
        assert_eq!(spy_ordinary_reach(true,false,8),0);
        assert_eq!(spy_ordinary_reach(false,false,8),8);
        assert_eq!(spy_ordinary_reach(true,true,8),8);
        assert_eq!(spy_ordinary_reach(false,false,0),0);
    }

    #[test]
    fn v60_aircraft_and_jumpjets_are_not_crate_collectors() {
        let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules() else {return;};
        assert!(!crate_collector_type(rules.object("ZEP").expect("Kirov")));
        assert!(!crate_collector_type(rules.object("ORCA").expect("Harrier")));
        assert!(crate_collector_type(rules.object("MTNK").expect("Grizzly")));
        assert!(!crate_collector_type(rules.object("ENGINEER").expect("Engineer")));
    }

    #[test]
    fn fast_reserve_collects_remote_crates_but_attack_tanks_do_not() {
        assert!(remote_crate_runner(true, 6, false));
        assert!(remote_crate_runner(false, 9, false));
        assert!(!remote_crate_runner(false, 8, false));
        assert!(!remote_crate_runner(false, 9, true));
    }

    #[test]
    fn dedicated_scouts_can_pursue_crates_across_the_seen_map() {
        assert!(crate_runner_in_range(true, 120 * 120, CRATE_SEEK_CELLS));
        assert!(!crate_runner_in_range(false, 120 * 120, CRATE_SEEK_CELLS));
        assert!(crate_runner_in_range(false, 4 * 4, CRATE_SEEK_CELLS));
    }

    #[test]
    fn a_box_seen_one_wave_ago_does_not_hold_a_courier_forever() {
        assert!(crate_sighting_fresh(300, 1));
        assert!(!crate_sighting_fresh(CRATE_MEMORY_FRAMES + 2, 1));
        assert!(CRATE_CLAIM_FRAMES <= 1_800);
    }

    #[test]
    fn both_sides_can_capture_a_public_oil_asset() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let Some(oil) = rules.object("CAOILD") else { return; };
        assert!(strategic_public_asset(oil));
        assert!(capture_value(&rules, oil, true) > 0);
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v26_spy_effect_priority_tests {
    use super::*;

    #[test]
    fn tech_and_unit_experience_beats_repeat_rich_refinery_spying() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
            else { return; };
        let Some(money) = rules.object("GAREFN") else { return; };
        let Some(lab) = rules.object("GATECH") else { return; };
        let Some(barracks) = rules.object("GAPILE") else { return; };
        let Some(factory) = rules.object("GAWEAP") else { return; };
        assert!(cash_spy_target(&rules, money));
        assert_eq!(infiltration_value(&rules, money, 25_000), 8,
            "existing V16 money-spy priority must not regress");
        assert!(rules.is_build_tech(&lab.id));
        assert!(infiltration_value(&rules, lab, 25_000)
            > infiltration_value(&rules, money, 25_000));
        assert_eq!(spy_class_code(&rules, barracks), Some(1));
        assert_eq!(spy_class_code(&rules, factory), Some(2));
        assert_eq!(spy_class_code(&rules, lab), Some(3));
        assert!(infiltration_value(&rules, barracks, 25_000) >= 8);
        assert!(infiltration_value(&rules, factory, 25_000) >= 8);
    }

    #[test]
    fn u16_spy_purpose_matches_stock_permanent_and_repeatable_effects(){
        let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules()else{return;};
        for (name,purpose) in [("GAPILE",1),("GAWEAP",2),("GATECH",3),
            ("GAREFN",23),("GAPOWR",21)]{
            if let Some(ty)=rules.object(name){assert_eq!(spy_purpose(&rules,ty),purpose,"{name}");}
        }
    }

    #[test]
    fn power_sabotage_is_repeatable_and_has_a_real_power_effect() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
            else { return; };
        let Some(power) = rules.object("GAPOWR") else { return; };
        assert!(power.power > 0);
        assert_eq!(spy_class_code(&rules, power), None,
            "a temporary blackout cannot permanently exhaust a spy class");
        assert!(infiltration_value(&rules, power, 25_000) > 1);
    }

    #[test]
    fn a_spy_considers_real_travel_cost_without_losing_valuable_tech() {
        assert!(spy_opportunity_rank(10,40)>spy_opportunity_rank(8,5),
            "nearby lab unlock remains worth a reasonable walk");
        assert!(spy_opportunity_rank(10,140)<spy_opportunity_rank(8,4),
            "distant tech must not always defeat a nearby safe infiltration");
        assert_eq!(spy_opportunity_rank(8,0),800);
    }

    #[test]
    fn successful_breach_prefers_new_capabilities_over_repeatable_cash() {
        // A laboratory and a barracks provide persistent capabilities; their
        // value should rise after escorts have secured a real approach, even
        // though their original rule-based target weights are unchanged.
        let cash = spy_context_value(8, 23, None, 10_000, true, false);
        let lab = spy_context_value(10, 3, None, 10_000, true, false);
        let barracks = spy_context_value(8, 1, None, 10_000, true, false);
        assert!(lab > cash);
        assert!(barracks > cash);
    }

    #[test]
    fn diversifies_attempts_without_marking_them_as_success() {
        let first_cash = spy_context_value(8, 23, None, 2_000, false, false);
        let repeated_cash = spy_context_value(8, 23, Some(1_900), 2_000, false, false);
        let factory = spy_context_value(8, 2, None, 2_000, false, false);
        assert!(first_cash > repeated_cash);
        assert!(factory > repeated_cash);
        // Emergency sabotage of an *active* battery should still win when
        // the same target's power has been attacked recently.
        assert!(spy_context_value(6, 21, Some(1_900), 2_000, false, true)
            > factory);
        // A recent *attempt* expires; only native observed house effects are
        // allowed to make a one-time unlock permanently exhausted.
        assert_eq!(spy_context_value(8, 23, Some(1_000), 3_000, false, false), 8);
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v22_spy_disguise_rules_tests {
    use super::*;

    #[test]
    fn spy_attack_uses_a_real_makes_disguise_weapon_not_a_simulation_cheat() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
            else { return; };
        let spy = rules.object("SPY").expect("retail spy exists");
        let infantry = rules.object("E1").expect("retail infantry exists");
        assert!(has_disguise_weapon(&rules, spy),
            "the spy should disguise by a native attack/detonation");
        assert!(!has_disguise_weapon(&rules, infantry),
            "ordinary infantry must not borrow the disguise exception");
        assert!(disguise_shot_is_remote(&rules, spy),
            "retail MakeupKit has a negative range: approaching infantry to fire is wrong");
        assert!(!disguise_shot_is_remote(&rules, infantry));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v23_garrison_ore_priority_tests {
    use super::{ore_garrison_buckets, ore_garrison_score, ORE_GARRISON_MIN_CELLS};
    use std::collections::BTreeMap;

    #[test]
    fn center_mineral_garrison_beats_edge_house_without_hidden_ore() {
        let known: BTreeMap<(u16, u16), u8> = (0..16)
            .map(|i| ((50 + i % 4, 50 + i / 4), 1))
            .collect();
        let buckets = ore_garrison_buckets(&known);
        assert!(ore_garrison_score(&buckets, (53, 53)) >= ORE_GARRISON_MIN_CELLS);
        assert_eq!(ore_garrison_score(&buckets, (4, 4)), 0);
        assert_eq!(ore_garrison_score(&ore_garrison_buckets(&BTreeMap::new()),
            (53, 53)), 0);
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v23_initial_army_and_crate_tests {
    use super::{crate_runner_available, FORCE_ORDERS_PER_FRAME, CRATE_RUNNERS};

    #[test]
    fn opening_ten_infantry_are_not_truncated_by_the_old_eight_order_cap() {
        assert!(FORCE_ORDERS_PER_FRAME >= 10);
    }

    #[test]
    fn immediate_crates_get_two_extra_claim_slots_over_distant_ones() {
        assert!(!crate_runner_available(CRATE_RUNNERS, CRATE_RUNNERS));
        assert!(crate_runner_available(CRATE_RUNNERS, CRATE_RUNNERS + 2));
        assert!(!crate_runner_available(CRATE_RUNNERS + 2, CRATE_RUNNERS + 2));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v28_slave_miner_strategy_tests {
    use super::*;

    #[test]
    fn retail_slave_miner_is_a_mobile_refinery_not_a_normal_ore_truck() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
            else { return; };
        let mobile = rules.object("SMIN").expect("standard slave miner");
        let deployed = mobile_slave_refinery(&rules, mobile)
            .expect("Enslaves= and DeploysInto= give the true refinery lifecycle");
        assert!(deployed.resource_destination);
        assert_eq!(deployed.id, "YAREFN");
        let normal = rules.object("CMIN").expect("standard chrono miner");
        assert!(mobile_slave_refinery(&rules, normal).is_none());
    }

    #[test]
    fn a_working_slave_mine_does_not_pack_for_minor_gain() {
        assert!(!slave_relocation_worthwhile(12, 100, 40, 14));
        assert!(!slave_relocation_worthwhile(0, 8, 40, 14));
        assert!(!slave_relocation_worthwhile(0, 100, 8, 14));
        assert!(slave_relocation_worthwhile(0, 80, 60, 14));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v41_defense_regression_tests {
    use super::*;

    #[test]
    fn field_houses_beat_home_houses_and_opening_stays_mobile() {
        assert_eq!(garrison_priority(true, 0, false), 0);
        assert_eq!(garrison_priority(false, ORE_GARRISON_MIN_CELLS, false), 1);
        assert_eq!(garrison_priority(false, 0, true), 2);
        assert_eq!(garrison_priority(false, 0, false), 3);
        assert_eq!(HOME_GARRISON_OPENING_CAP, 3);
    }

    #[test]
    fn force_shield_blackout_requires_actual_home_emergency() {
        assert!(!shield_emergency(400, 500, 40, 2));
        assert!(!shield_emergency(400, 500, 0, 12));
        assert!(shield_emergency(80, 500, 40, 2));
        assert!(shield_emergency(80, 500, 80, 1));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v82_garrison_tests {
    use super::*;
    #[test]
    fn irrelevant_cover_has_no_seat_demand_even_with_a_large_army() {
        assert_eq!(regional_seat_demand(0,0,false,false,30,10),0);
        assert_eq!(regional_seat_demand(3,0,false,false,30,10),6);
    }
    #[test]
    fn ore_cover_is_not_nine_whole_buckets() {
        let known=BTreeMap::from([((40,40),2u8),((44,40),3),((46,46),12),((55,40),12)]);
        assert_eq!(ore_fire_cover(&known,(40,40),6),(2,7));
        assert_eq!(ore_fire_cover(&known,(40,40),0),(0,0));
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn u11_garrison_demand_follows_contact_and_actual_capacity() {
    assert_eq!(regional_seat_demand(0,0,false,false,100,20),0);
    assert_eq!(regional_seat_demand(8,12,true,true,30,20),20);
    assert_eq!(regional_seat_demand(8,12,true,true,4,20),4);
    assert_eq!(regional_seat_demand(8,12,true,true,30,7),7);
    assert_eq!(regional_seat_demand(0,12,true,false,20,10),4);
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v84_crate_memory_is_bounded_not_hidden_discovery() {
    assert!(crate_lead_valid(3600,0,false));
    assert!(!crate_lead_valid(3601,0,false));
    assert!(crate_lead_valid(3601,0,true));
}

#[cfg(all(test, tests_sim_p_s))]
mod u6_pose_tests {
    use super::*;

    #[test]
    fn specialist_or_native_entry_owns_pose_even_without_ordinary_front() {
        let mut brain = AssistBrain::new(7);
        let mut unit = super::super::census::Unit {
            entity_id: 7,
            type_id: crate::sim::intern::InternedId::from_index(1),
            cell: (10, 10), health_permille: 1000, points: 100,
            mission: MissionId::from_known(MissionType::Guard),
            orderable: true, hand: false,
            slot: super::super::census::Slot::Infantry, tier: 0,
            traits: super::super::census::Traits {
                deployer: true, ..Default::default()
            },
        };
        let empty = BTreeSet::new();
        let mut out = Outbox::default();
        assert!(autonomous_pose_available(&brain, &unit, &out, &empty));
        brain.tracked.tasks.claim(10, 7, JobKind::Garrison, Some(90), Some((12, 12)), unit.cell);
        assert!(!autonomous_pose_available(&brain, &unit, &out, &empty));
        brain.tracked.tasks.release(7);
        unit.mission = MissionId::from_known(MissionType::Capture);
        assert!(!autonomous_pose_available(&brain, &unit, &out, &empty));
        unit.mission = MissionId::from_known(MissionType::Guard);
        assert!(!autonomous_pose_available(&brain, &unit, &out, &BTreeSet::from([7])));
        out.want(7, 0, Goal::Capture { target: 90 });
        assert!(!autonomous_pose_available(&brain, &unit, &out, &empty));
    }
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn u17_local_cover_demand_can_use_nearby_compatible_firepower(){
    assert_eq!(garrison_mobile_budget(8,8,0),0);
    assert_eq!(garrison_mobile_budget(8,8,2),4);
    assert!(!local_cover_trade(8,8,0,true,6,4));
    assert!(!local_cover_trade(8,8,2,false,6,4));
    assert!(!local_cover_trade(8,8,2,true,3,4));
    assert!(local_cover_trade(8,8,2,true,6,4));
}
