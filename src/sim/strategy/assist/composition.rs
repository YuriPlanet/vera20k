//! What the production lines make: the house's target shape, and the type each
//! idle factory starts next.
//!
//! The old rule here ranked types by *summed* role weight, so one IFV's
//! anti-air, anti-infantry and anti-armour weights together answered a tank and
//! a conscript at once, `shortfall` came back empty, and the fallback — the
//! dearest type in the thinnest price band — bought the same IFV forever. That
//! is the "one type deep" army a play test reports. This module counts instead:
//! how many of the house's units can actually do each job
//! ([`Census::able`]) against how many of the enemy's units ask for it
//! ([`Census::threat`]), and it holds the infantry share to a floor, so the
//! barracks is a line that fires rather than one that stands idle.
//!
//! Every idle line is filled, including the aircraft and the naval ones: a
//! house that owns a factory of a category and never uses it has paid for
//! nothing.
//!
//! Determinism: integer comparisons over the rules' arrays in their own order,
//! with the role arithmetic (`f64`) used as a comparison only — the same
//! contract [`crate::rules::unit_role`] states for its weights.

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::unit_role::{ROLES, Role};
use crate::sim::control::brain::Outbox;
use crate::sim::control::intent::Intent;
use crate::sim::control::observation::Observation;
use crate::sim::intern::InternedId;
use crate::sim::production::{CanBuild, ProductionCategory};

use super::AssistBrain;
use super::build;
use super::census::{self, Census, Slot, price_tier};
use super::plan::Budget;

/// The wallet the house wants in hand before it buys troops. Below it every
/// credit buys another harvester or another bay, which is what makes the army
/// affordable later.
const COMBAT_MIN_CREDITS: i32 = 2_000;

/// The wallet the infantry line needs: a soldier costs a tenth of a tank, and
/// at the vehicle's floor the barracks never fires at all.
const INFANTRY_MIN_CREDITS: i32 = 500;

/// The wallet past which the house reaches for the heavy end; under it, one
/// line unit's price is as far as it goes ([`unit_ceiling`]).
const RICH_CREDITS: i32 = 4_000;

/// How many line vehicles in hand make a house rich enough that the infantry
/// ceiling stops applying, in vehicles.
///
/// The ceiling's reason is that the wallet has to reach one vehicle's price.
/// Six is "several times over": the house could buy a line vehicle and still
/// have the price of five more, so there is nothing left for the ceiling to
/// protect. Read against the line vehicle's own price rather than as a
/// constant, because the two sides' tanks cost different amounts.
const RICH_VEHICLES: i32 = 6;

/// The share of the fighting army that has to be infantry, in percent.
///
/// Infantry is the cheapest way to hold ground and the only answer to another
/// house's infantry that does not cost a factory's worth of credits per unit.
/// A brain that never buys it fights every engagement with vehicles it cannot
/// replace, which is what "still the IFV thing" describes from the outside.
const INFANTRY_SHARE_PERCENT: usize = 40;

/// The share of the fighting army infantry may *not* pass, in percent.
///
/// The floor above is what makes the barracks fire; this is what makes it
/// stop. A soldier is a tenth of a tank, so a barracks that answers every
/// frame buys infantry with every credit the house earns and the wallet never
/// reaches the price of a vehicle — the army a play test reports as "only ever
/// infantry". Past this the barracks waits for the vehicles to be paid for.
const INFANTRY_CEILING_PERCENT: usize = 55;

/// How much of one job's gap a single unit's weight can claim, in units. One
/// bottomless gap — a wall of conscripts — must not decide the whole army's
/// composition by itself.
const GAP_CAP: i32 = 3;

/// The most of one pool a single type may be, in percent, while another type
/// can still close a gap.
///
/// A gap the ranking answers is answered by *one* unit; the line that keeps
/// producing the same answer is a pool with one shape — the play test's "it
/// still only makes IFVs". Past this share the next best type takes the cycle.
const TYPE_SHARE_PERCENT: usize = 60;

/// The pool has to be big enough for a share to mean anything: two units of
/// three is 66%, and a factory told to rotate on the second vehicle of a
/// match makes a worse army, not a mixed one.
const TYPE_SHARE_MIN_POOL: usize = 5;

/// Fill every idle production line with what the house needs next.
/// The reserve is measured in real, living direct-fire armour, not in
/// generic vehicle slots (miners and empty gunner chassis are not tanks).
/// Derive a modest first screen from the economy it has to protect. No
/// legal producer means no saving target, and last-miner/yard recovery
/// remains ahead of this purchase.
fn armour_target(miners:usize)->usize {miners.div_ceil(2).clamp(2,6)}
#[cfg(test)]
#[test]
fn m1_armour_floor_tracks_mining_capacity_with_a_bound() {
    assert_eq!(armour_target(1),2);
    assert_eq!(armour_target(3),2);
    assert_eq!(armour_target(9),5);
    assert_eq!(armour_target(100),6);
}


pub(super) fn core_armour_floor(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>)->Option<i32> {
    if brain.census.yards==0 || brain.census.refineries==0
        || brain.census.harvesters==0 || brain.director.field_operation()
        || brain.director.recovering_income()
    {return None;}
    let healthy=brain.census.units.iter().filter(|u|!u.hand
        && u.health_permille>=500
        && obs.object_type(rules,u.type_id).is_some_and(|ty|
            super::mobilization::line_quality(rules,ty)>0)).count();
    if healthy>=armour_target(brain.census.harvesters) {return None;}
    build::class_types(rules,obs,ObjectCategory::Vehicle)
        .filter(|(ty,_)|super::mobilization::line_quality(rules,ty)>0
            && obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty))
        .map(|(ty,_)|obs.cost_of(rules,ty))
        .filter(|price|*price>0).min()
}

/// One legal additional miner for a viable first income chain. A large
/// campaign starting wallet is not sustainable income; do not let the
/// armour floor postpone the second worker indefinitely.
pub(super) fn basic_miner_floor(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>)->Option<i32> {
    if brain.census.yards==0 || brain.census.refineries==0
        || brain.census.harvesters!=1 || brain.director.field_operation()
        || brain.census.ore_targets.is_none_or(|t|t.harvesters<2)
    {return None;}
    build::harvester(rules,obs).filter(|(ty,id)|
        ty.enslaves.is_none() && obs.can_build(rules,ty,true)==CanBuild::Yes
            && obs.has_producer(rules,ty) && !obs.in_production(rules,*id))
        .map(|(ty,_)|obs.cost_of(rules,ty)).filter(|cost|*cost>0)
}

/// Is the standing power problem actionable by the current legal native
/// construction line? A low-power field base with no producer cannot be
/// repaired merely by withholding every engineer purchase forever.
fn power_recovery_available(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool {
    if !obs.production_enabled() {return false;}
    let line=brain.census.line(ProductionCategory::Building);
    if line.product.or(line.ready).is_some_and(|id|
        obs.object_type(rules,id).is_some_and(|ty|ty.power>0)) {
        return true;
    }
    if brain.census.units.iter().any(|u|
        obs.object_type(rules,u.type_id).is_some_and(|ty|ty.power>0)
            && obs.building_under_construction(u.entity_id)) {
        return true;
    }
    // Actual rules and native producer/prerequisite admission, not the map
    // name, campaign mode, or a nominal power-plant type on a build list.
    build::all_class_types(rules,obs,ObjectCategory::Building).any(|(ty,id)|
        ty.power>0 && !ty.is_1x1_with_undeploy()
            && (obs.in_production(rules,id)
                || obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty)))
}

/// A feasible emergency recovery retains first refusal. An unrepairable
/// power shortage alone must not monopolise the independent infantry line.
/// Use the existing infantry line, not a second spy/engineer producer.
/// One free native engineer can execute the separate capture opportunity
/// while a spy is purchased for a valid infiltration. A house without an
/// available engineer keeps capture-first spending.
fn choose_specialist_purchase<T>(capture:Option<T>,spy:Option<T>,free_engineer:bool)->Option<T>{
    if free_engineer {spy.or(capture)}else{capture.or(spy)}
}

fn engineering_procurement_allowed(raided:bool,recovery:bool,
    low_power:bool,power_recoverable:bool)->bool {
    !raided && !recovery && !(low_power && power_recoverable)
}

pub(super) fn fill_lines(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    budget: &Budget,
    out: &mut Outbox,
) -> Budget {
    // What the yard is saving for is not the lines' money: it decided on a
    // structure, and paying for it is what "decided" means. Taken here, once,
    // so no line below can spend it.
    if obs.has_pending_production_commands() { return *budget; }
    let prior_quality_hold=brain.quality_reserve;
    brain.quality_reserve=0;
    // A locally observed raid may need the money before the base director
    // declares an emergency. Release only optional research, not recovery.
    if brain.yard_reserve>0 && brain.research_bank.active(obs.tick()).is_some()
        && !brain.director.emergency_spending(obs) && brain.census.yards>0
        && brain.census.refineries>0 && brain.census.harvesters>0
    {
        let airborne:Vec<_>=local_threats(brain,rules,obs).into_iter()
            .filter(|(_,_,kind)| *kind==ThreatClass::Airborne).collect();
        if !airborne.is_empty() && [ProductionCategory::Vehicle,ProductionCategory::Infantry,ProductionCategory::Aircraft]
            .into_iter().any(|category| !brain.census.line(category).busy()
                && counter_on_line(brain,rules,obs,category,budget.free,&airborne).is_some())
        {
            brain.research_bank.interrupt(obs.tick());
            brain.yard_reserve=0;
        }
    }
    let mut budget = budget.reserving(if brain.director.under_attack_now() {0} else {brain.yard_reserve});
    brain.engineers.observe_outcomes(obs.tick(), brain.census.units.iter()
        .filter(|unit| unit.traits.engineer).count());
    let emergency = brain.director.emergency_spending(obs);
    // The director now separates observed attrition from an actual emergency.
    // A safe base in RebuildArmy continues normal mixed-force production.
    let hard_emergency = emergency;
    // A house with a standing yard but no unloading bay must save its wallet
    // for the first refinery. The barracks' cheap infantry purchases could
    // otherwise keep its credits below the refinery's price indefinitely.
    // This never applies to recovering a *lost yard*: an existing factory
    // must still be permitted to buy the replacement MCV.
    if brain.director.recovering_income()
        && brain.census.yards > 0
        && brain.census.refineries == 0
        && !brain.director.under_attack_now()
    {
        return budget.reserving(budget.free.max(0));
    }
    // The first miner is a hard dependency of every future purchase. Save
    // for its *actual rules price* and give the vehicle line first refusal;
    // otherwise an infantry-short opening can buy one cheap soldier every
    // frame and never accumulate the miner's price.
    let last_miner_needed = brain.director.initialized()
        && brain.census.refineries > 0
        && brain.census.harvesters == 0;
    let active_vehicle = brain.census.line(ProductionCategory::Vehicle).product;
    let maker_needed = !brain.director.field_operation()
        && !super::expand::yard_stands(&brain.census)
        && !super::expand::owns_yard_maker(&brain.census)
        && !active_vehicle.and_then(|id| obs.object_type(rules, id))
            .is_some_and(|ty| super::expand::makes_a_yard(rules, ty));
    let replacement = maker_needed.then(|| super::expand::yard_maker(rules, obs)).flatten()
        .filter(|(ty, _)| obs.can_build(rules, ty, true) == CanBuild::Yes && obs.has_producer(rules, ty));
    let miner = last_miner_needed.then(|| build::harvester(rules, obs)).flatten()
        .filter(|(ty, _)| obs.can_build(rules, ty, true) == CanBuild::Yes && obs.has_producer(rules, ty));
    // If both are legal, restore a last miner first when the wallet cannot
    // fund both. A yard without any income may be the last purchase it can
    // afford. When both are funded the yard still takes priority.
    let critical = match (replacement, miner) {
        (Some(yard), Some(truck)) if prefer_last_miner(budget.free,
            obs.cost_of(rules, yard.0), obs.cost_of(rules, truck.0)) => Some(truck),
        (yard, truck) => yard.or(truck),
    };
    let mut vehicle_claimed = super::plan::line_proposed(rules,obs,out,ProductionCategory::Vehicle);
    if let Some((ty, id)) = critical {
        let cost = obs.cost_of(rules, ty);
        if !obs.in_production(rules, id) {
            let busy = brain.census.line(ProductionCategory::Vehicle).busy();
            vehicle_claimed = true;
            if busy || !queue_unit(rules, obs, &mut budget, out, Some((ty, id))) {
                if obs.tick() % 600 == 0 {
                    log::info!("auto play: recovery_purchase tick={} type={} cost={} free={} reason={}",
                        obs.tick(), ty.id, cost, budget.free, if busy { "line-busy" } else { "credits" });
                }
                budget = budget.reserving(cost);
            }
        }
    } else if maker_needed && emergency && obs.tick() % 600 == 0 {
        log::info!("auto play: recovery_purchase tick={} type=mcv reason=no-legal-producer-or-prerequisites", obs.tick());
    }
    // The infantry floor decides who gets the wallet first when it is thin: a
    // house below its share of infantry spends on the barracks before it
    // spends on the war factory.
    let (infantry_floor,infantry_ceiling)=infantry_targets(&brain.census);
    let infantry_short = infantry_below_share(&brain.census, infantry_floor);
    // And the ceiling decides when it stops. A soldier costs a tenth of a tank,
    // so a barracks left to itself spends every credit the house earns on
    // infantry and the wallet never reaches the price of one — which is the
    // "only ever infantry" army. Past the ceiling the barracks waits, unless
    // the house is rich enough that the vehicles are not being starved.
    //
    // And only in the band of the wallet where a vehicle is actually
    // affordable. The ceiling is there to save the wallet for a tank; saving
    // it for a tank the line cannot yet pay for is a base producing nothing
    // at all — the barracks waiting on the vehicle's floor and the war factory
    // waiting on the same floor, both of them idle. So below that price the
    // barracks keeps its own line running, and at it the wallet is the war
    // factory's.
    //
    // The floor is one line vehicle's price, not a heavy unit's: held to the
    // dearer number the barracks spent every credit above its own floor and the
    // wallet never reached the price the war factory wanted — the army the
    // play test reports as "only infantry and dogs, no tank all match".
    let vehicle_floor =
        super::economy::line_vehicle_floor(rules, obs).unwrap_or(COMBAT_MIN_CREDITS);
    let ground_line_available = has_ground_line(rules,obs);
    // A visible heavy air raid is an actual need, not a discretionary tech
    // suggestion. Give idle lines a chance even during mobilization or refit.
    // Last miner/yard commitments and the shared wallet are still authoritative.
    let mut air_claimed = Vec::new();
    if [ProductionCategory::Vehicle, ProductionCategory::Infantry, ProductionCategory::Aircraft]
        .into_iter().any(|category| !brain.census.line(category).busy()
            && !(category == ProductionCategory::Vehicle && vehicle_claimed))
    {
        let airborne: Vec<_> = local_threats(brain,rules,obs).into_iter()
            .filter(|(enemy,_,kind)|*kind==ThreatClass::Airborne
                || brain.census.base_cell.is_some_and(|home|
                    super::advance::cell_distance(enemy.cell,home)<=24)
                || obs.attack_target(enemy.entity_id).is_some_and(|id|obs.owns_object(id)))
            .collect();
        if !airborne.is_empty() {
            for category in [ProductionCategory::Vehicle, ProductionCategory::Infantry, ProductionCategory::Aircraft] {
                if brain.census.line(category).busy()
                    || (category == ProductionCategory::Vehicle && vehicle_claimed) { continue; }
                let wanted = if category==ProductionCategory::Vehicle
                    &&!airborne.iter().any(|(_,_,kind)|*kind==ThreatClass::Airborne) {
                    obstruction_siege(brain,rules,obs,budget.free)
                        .or_else(||counter_on_line(brain,rules,obs,category,budget.free,&airborne))
                }else{counter_on_line(brain,rules,obs,category,budget.free,&airborne)};
                if queue_unit(rules,obs,&mut budget,out,wanted) {
                    air_claimed.push(category);
                    vehicle_claimed |= category == ProductionCategory::Vehicle;
                    if let Some((ty,_)) = wanted {
                        log::info!("auto play: v60_threat_purchase tick={} type={}",obs.tick(),ty.id);
                        if airborne.iter().any(|(_,enemy,kind)|*kind==ThreatClass::Airborne
                            && counter_quality(rules,ty,enemy,*kind)>0) {
                            log::info!("auto play: v56_air_raid_purchase tick={} type={}",obs.tick(),ty.id);
                        }
                    }
                }
            }
        }
    }
    // The real emergency counter/replacement purchases above retain
    // priority. A second basic worker now precedes discretionary armour
    // and infantry expenditure in a campaign with usable nearby stock.
    if let Some(price)=basic_miner_floor(brain,rules,obs)
        && !vehicle_claimed && !brain.director.under_attack_now()
        && !hard_emergency && budget.free>=price
    {
        if !brain.census.line(ProductionCategory::Vehicle).busy() {
            if queue_unit(rules,obs,&mut budget,out,build::harvester(rules,obs)) {
                vehicle_claimed=true;
                log::info!("auto play: stable_u1_miner_purchase tick={} price={price}",obs.tick());
            }
        } else {
            // Preserve funds for this actual legal truck; no overdraw.
            budget=budget.reserving(price);
        }
    }
    // First locally needed artillery precedes optional armour replenishment
    // and AP008 matchup purchases. A genuine current raid has already had
    // first refusal above; never steal the essential recovery wallet.
    if !vehicle_claimed&&!hard_emergency&&!brain.census.line(ProductionCategory::Vehicle).busy() {
        if let Some(wanted)=obstruction_siege(brain,rules,obs,budget.free) {
            if queue_unit(rules,obs,&mut budget,out,Some(wanted)) {
                vehicle_claimed=true;
                log::info!("auto play: ap011_first_siege_proposal tick={} type={}",obs.tick(),wanted.0.id);
            }
        }
    }
    // Core armour owns the next optional vehicle slot. A genuine local
    // counter and the last miner/yard purchases above have first refusal.
    // No additional miners while the economy already runs but its direct
    // fire screen is missing. The existing shared Budget pays exactly once.
    let core_floor=core_armour_floor(brain,rules,obs)
        .filter(|floor|budget.without_reserve(obs.credits()).free>=*floor
            || budget.income.is_none_or(|rate|rate>0));
    if let Some(floor)=core_floor
        && !vehicle_claimed && !brain.census.line(ProductionCategory::Vehicle).busy()
    {
        let wanted=super::mobilization::vehicle(rules,obs,budget.free);
        if queue_unit(rules,obs,&mut budget,out,wanted) {
            vehicle_claimed=true;
            log::info!("auto play: stable_m1_armour tick={} type={} floor={} remaining={}",
                obs.tick(),wanted.map_or("?",|(ty,_)|ty.id.as_str()),floor,budget.free);
        } else if !brain.director.under_attack_now() && !hard_emergency {
            // Hold only a legal next tank's actual price. The ordinary
            // purchase loop cannot turn this saved slot into a miner.
            let hold=floor.min(budget.free.max(0));
            budget=budget.reserving(hold);
            vehicle_claimed=true;
            if obs.tick()%600==0 {
                log::info!("auto play: stable_m1_armour_wait tick={} floor={} free={}",
                    obs.tick(),floor,budget.free);
            }
        }
    }
    // V58: when an additional miner is actually due and affordable, do
    // not let a cheap unit/specialist consume the vehicle line's purchase
    // opportunity first. The V57 income bank covers the unaffordable case
    // when measured income permits it. This is not a second reserve.
    let miner_due = core_floor.is_none() && !hard_emergency && !vehicle_claimed
        && !brain.director.under_attack_now() && brain.census.refineries>0
        && !brain.census.line(ProductionCategory::Vehicle).busy()
        && !brain.census.harvesters_served()
        && build::harvester(rules,obs).is_some_and(|(ty,_)|
            obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty)
            && budget.free>=obs.cost_of(rules,ty));
    if miner_due {
        if let Some(wanted)=build::harvester(rules,obs) {
            if queue_unit(rules,obs,&mut budget,out,Some(wanted)) {
                vehicle_claimed=true;
                log::info!("auto play: v58_miner_purchase tick={} type={} free={}",
                    obs.tick(),wanted.0.id,budget.free);
            }
        }
    }
    // A finite campaign treasury with a fielded screen should not drain
    // into unrelated specialists and aircraft while the ore chain is weak.
    // Keep the cost of the next miner and two line vehicles for actual
    // recovery/reinforcement. Genuine current raids retain full discretion.
    if brain.census.yards>0 && brain.census.refineries>0
        && brain.census.harvesters>0 && !hard_emergency
        && !brain.director.under_attack_now() && !brain.director.field_operation()
        && brain.census.available_ground_fighters(rules,obs)>=4
        && budget.income.is_none_or(|rate|rate<1200)
    {
        let truck=build::harvester(rules,obs).filter(|(ty,_)|
            obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty))
            .map_or(0,|(ty,_)|obs.cost_of(rules,ty).max(0));
        let armour=super::economy::line_vehicle_floor(rules,obs).unwrap_or(0);
        let hold=truck.saturating_add(armour.saturating_mul(2)).min(budget.free.max(0));
        budget=budget.reserving(hold);
    }
    // A concrete neutral-asset opportunity gets its exact engineer before
    // ordinary composition or a speculative counter. The budget has already
    // protected essential building/last-miner commitments.
    let mut capture_target=None;
    // A paid, safe strategic capture is a way to acquire capital equipment
    // and permanent income for much less than building a new one. Once
    // a mobile force actually exists, allow this bounded specialist choice
    // to compete for the discretionary quality reserve. Essential
    // construction/last-miner debt is already removed from budget.free.
    let low_power=obs.power_balance()<0 && !obs.power_blackout_active();
    let power_recoverable=low_power && power_recovery_available(brain,rules,obs);
    let engineering_allowed=engineering_procurement_allowed(
        brain.director.under_attack_now(),brain.director.recovery_spending(),
        low_power,power_recoverable);
    let capture_free=if engineering_allowed
        && !brain.director.recovering_income() && brain.census.available_fighters()>=8 {
        budget.free
    } else {budget.free.saturating_sub(prior_quality_hold)};
    let capture_line_open=!air_claimed.contains(&ProductionCategory::Infantry)
        && !brain.census.line(ProductionCategory::Infantry).busy()
        && !super::plan::line_proposed(rules,obs,out,ProductionCategory::Infantry);
    // Same valuable-asset selector for both game modes. Scenario cover
    // repair and other native engineer tasks remain the fallback, not
    // a competing strategic purchase policy.
    let capture_purchase=if capture_line_open && engineering_allowed
        && !brain.director.recovering_income() {
        asset_engineer_choice(brain,rules,obs,capture_free,true)
            .map(|(ty,id,site)|{capture_target=Some(site);(ty,id)})
    }else{None};
    let capture_purchase=capture_purchase.or_else(||{
        if capture_line_open && engineering_allowed {
            engineering_demand(brain,rules,obs,capture_free)
                .map(|(ty,id,site)|{capture_target=site;(ty,id)})
        }else{None}
    });
    let capture_purchase=capture_purchase.or_else(||
        (capture_line_open && engineering_allowed)
            .then(||initial_map_engineer(brain,rules,obs,capture_free)).flatten());
    if obs.tick()%600==0 && low_power {
        let (field,idle)=capture_engineer_stock(brain,obs);
        log::info!("auto play: stable_u2_engineering tick={} power={} recoverable={} allowed={} line_open={} field={} idle={} free={} selected={}",
            obs.tick(),obs.power_balance(),power_recoverable,engineering_allowed,
            capture_line_open,field,idle,capture_free,capture_purchase.is_some());
    }
    let capture_claimed = queue_unit(rules,obs,&mut budget,out,capture_purchase);
    if capture_claimed {
        let proposal=capture_purchase.is_some_and(|(_,id)|brain.engineers.propose(id,obs.tick()));
        if let Some(site)=capture_target.filter(|_|proposal) {
            brain.tracked.begin_capture_proposal();
            let producer=capture_purchase.and_then(|(ty,id)|{
                let visible:Vec<_>=obs.visible_enemy_entities().collect();
                let producer=super::regional_production::engineer_producer(
                    brain,rules,obs,ty,&site,&visible).or_else(||obs.current_producer(rules,ty))?;
                super::regional_production::hint(brain,obs.tick(),id,producer);
                Some(producer)
            });
            let origin=producer.and_then(|id|obs.observed_object_cell(id)).unwrap_or(site.cell);
            let distance=super::advance::cell_distance(origin,site.cell).max(0) as u64;
            let window=900u64.saturating_add(distance.saturating_mul(12));
            brain.tracked.reserve_capture_purchase(obs.tick(),site.entity_id,window);
            // The old V41 policy could spare an abandoned base before an
            // engineer arrived; the V55+ policy protected only the assigned
            // actor's building. Preserve at most two additional, currently
            // safe neighboring prizes during this real paid operation.
            if obs.is_hostile(site.entity_id) {
                if let Some((engineer,_))=capture_purchase {
                    let visible:Vec<_>=obs.visible_enemy_entities().collect();
                    let mut related:Vec<_>=obs.capturable_buildings(rules).filter(|e|
                        e.entity_id!=site.entity_id && obs.is_hostile(e.entity_id)
                        && obs.visible_enemy_same_owner(e.entity_id,site.entity_id)
                        && obs.is_cell_visible(e.cell.0,e.cell.1)
                        && super::advance::cell_distance(e.cell,site.cell)<=16
                        && obs.object_type(rules,e.type_id).is_some_and(|ty|
                            ty.build_const_eligible() || ty.factory_type().is_some()
                            || rules.build_tech_types.iter().any(|name|*name==ty.id)
                            || super::orders::strategic_public_asset(ty))
                        && super::asset_ops::capture_opportunity(brain,rules,obs,e,&visible)
                        && producer.is_some_and(|id|super::regional_production::ground_route(
                            rules,obs,engineer,id,e.cell,Some(e.entity_id),&visible,true)))
                        .collect();
                    related.sort_by_key(|e|(std::cmp::Reverse(
                        super::asset_ops::capture_priority(rules,obs,e,origin,brain.census.refineries<2)),
                        e.entity_id));
                    for e in related.into_iter().take(2) {
                        brain.tracked.reserve_related_prize(obs.tick(),e.entity_id,window);
                    }
                }
            }
            log::info!("auto play: v61_asset_purchase tick={} target={} cell={:?} window={window}",
                obs.tick(),site.entity_id,site.cell);
        }
        log::info!("auto play: neutral_asset_purchase tick={} free={}",obs.tick(),budget.free);
        log::info!("auto play: stable_u2_engineer_purchase tick={} type={} target={:?} free={}",
            obs.tick(),capture_purchase.map_or("?",|(ty,_)|ty.id.as_str()),
            capture_target.map(|site|site.entity_id),budget.free);
    }
    let mut counter_line = None;
    if !hard_emergency && !vehicle_claimed && air_claimed.is_empty()
        && brain.yard_reserve==0 && prior_quality_hold==0 && !miner_due
        && let Some((category,ty,id)) = super::siege_counter::procurement(
            brain,rules,obs,budget.free,budget.income)
    {
        // V53 recovery: never freeze every production line for a speculative
        // expensive counter. Buy it when affordable from the shared ledger.
        let price=obs.cost_of(rules,ty);
        if price<=budget.free && queue_unit(rules,obs,&mut budget,out,Some((ty,id))) {
            counter_line=Some(category);
            vehicle_claimed |= category==ProductionCategory::Vehicle;
            log::info!("auto play: counter_committed tick={} type={} price={}",
                obs.tick(),ty.id,price);
        }
    }
    // The first locally needed siege, emergency counter, engineering and
    // ordinary core floor already had first refusal. A strong repeatable
    // assault type now has a real surplus slot BEFORE per-enemy mix churn.
    if !hard_emergency&&!vehicle_claimed&&!miner_due&&counter_line.is_none()
        &&air_claimed.is_empty()&&brain.yard_reserve==0
        &&!brain.census.line(ProductionCategory::Vehicle).busy()
        &&let Some((ty,id,held,goal))=mass_assault(brain,rules,obs,budget.free){
        if queue_unit(rules,obs,&mut budget,out,Some((ty,id))){
            vehicle_claimed=true;
            brain.quality_bank.clear();
            log::info!("auto play: ap012_mass_assault tick={} type={} held={held} goal={goal}",obs.tick(),ty.id);
        }
    }
    // A single strategic capability gap can compete for an optional
    // production cycle, after concrete capture/recovery/local siege work.
    // The ordinary quality reserve and actual committed wallet stay ahead.
    if !hard_emergency&&!brain.director.under_attack_now()
        &&!brain.director.recovering_income()&&!brain.mobilization.active()
        &&!miner_due&&counter_line.is_none()&&air_claimed.is_empty()
        &&brain.yard_reserve==0&&prior_quality_hold==0
        &&obs.tick()>=brain.investment.matchup.next_review
        &&obs.tick()>=brain.investment.matchup.next_proposal
    {
        brain.investment.matchup.next_review=obs.tick().saturating_add(MATCHUP_TERM);
        if let Some((category,ty,id,kind))=matchup_purchase(brain,rules,obs,out,
            &budget,vehicle_claimed,capture_claimed,infantry_ceiling,vehicle_floor){
            if queue_unit(rules,obs,&mut budget,out,Some((ty,id))){
                counter_line=Some(category);
                vehicle_claimed|=category==ProductionCategory::Vehicle;
                brain.investment.matchup.next_proposal=obs.tick().saturating_add(MATCHUP_TERM);
                log::info!("auto play: ap008_matchup_proposal tick={} kind={kind:?} type={}",obs.tick(),ty.id);
            }
        }
    }
    // Select one genuinely useful unlocked unit *before* cheap line purchases
    // exhaust the wallet. No additional budget or production queue is created.
    if !hard_emergency && !vehicle_claimed && !miner_due && counter_line.is_none()
        && air_claimed.is_empty() && brain.yard_reserve==0
        && !brain.census.line(ProductionCategory::Vehicle).busy()
    {
        if let Some((ty,id,reason))=quality_vehicle(brain,rules,obs,vehicle_floor,&budget) {
            let price=obs.cost_of(rules,ty);
            if queue_unit(rules,obs,&mut budget,out,Some((ty,id))) {
                brain.quality_bank.clear();
                vehicle_claimed=true;
                log::info!("auto play: v56_quality_purchase tick={} type={} price={} reason={reason}",obs.tick(),ty.id,price);
            } else {
                let held=brain.quality_bank.hold(obs.tick(),id,budget.free,price,budget.income);
                if held>0 {
                    brain.quality_reserve=held;
                    budget=budget.reserving(held);
                    vehicle_claimed=true;
                    if obs.tick()%150==0 { log::info!("auto play: v56_quality_saving tick={} type={} price={} bank={} reason={reason}",obs.tick(),ty.id,price,held); }
                }
            }
        } else { brain.quality_bank.interrupt(obs.tick()); }
    } else { brain.quality_bank.interrupt(obs.tick()); }
    // Whether the barracks stops this frame.
    //
    // Two failure modes meet here, and the arm has to avoid both:
    //
    // - Gating the ceiling on `budget.free >= vehicle_floor` is a self-lock. A
    //   soldier costs a tenth of a tank, so a barracks willing to spend 200
    //   while the tank costs 700 keeps the wallet under 700 forever, and the
    //   ceiling that exists to make the wallet reach the tank never fires.
    //   Measured on Arena.mmx seed 0x5EED at 24000 ticks: `roster=[E1:48,
    //   MGTK:8, CAOILD:6]` — 48 riflemen, no tanks, war factory standing.
    // - Stopping unconditionally when the wallet is below the tank's price is
    //   the opposite failure: the barracks waits out its ceiling, the war
    //   factory waits out the price, and the base produces nothing at all.
    //
    // The arm that avoids both: past the ceiling the barracks stops *only*
    // when what it would spend is standing between the wallet and the tank.
    // One soldier under the price is a soldier that resets the saving; a
    // wallet that already holds the price is the war factory's turn and the
    // barracks stops regardless.
    let infantry_full = infantry_above_share(&brain.census, infantry_ceiling);
    let saving_for_the_tank = budget.free < vehicle_floor;
    let a_soldier_would_reset_the_saving =
        saving_for_the_tank && budget.free >= vehicle_floor - INFANTRY_MIN_CREDITS;
    // A house holding many vehicles' worth of credits is not saving for a
    // vehicle; it may recruit a useful infantry screen in parallel. The old
    // policy exempted *every* rich barracks cycle from the infantry ceiling,
    // however, and long rich games accumulated an army of mostly riflemen.
    // After a small screen and a reasonable infantry share, prioritise the
    // armoured line, advanced technology and specialist recruitment instead.
    //
    // Measured at `--credits 100000`, Arena.mmx seed 0x5EED, 30000 ticks:
    // `infantry=72 / fighters=87` — 83% of the army was infantry, so the
    // 55% ceiling had stopped the barracks long before; the vehicle line was
    // one factory building one unit at a time; and 38306 credits sat unspent
    // at the end of the match while income ran at 180 a minute. The army the
    // money could have bought was never bought.
    //
    // `RICH_VEHICLES` is the same intent the fixed `RICH_CREDITS` above
    // carries, read against the price that matters instead of a constant: six
    // line vehicles in hand. At 2000 credits of free cash (the ordinary match)
    // this is false, so the ceiling keeps its documented behaviour; at 100000
    // it is true from the first frame; the infantry mix still gets a cap.
    let rich = budget.free >= vehicle_floor.saturating_mul(RICH_VEHICLES);
    let infantry: usize = brain.census.tiers[Slot::Infantry.index()].iter().sum();
    let vehicles: usize = brain.census.tiers[Slot::Vehicle.index()].iter().sum();
    // More money means we can build both branches, not that an unchecked
    // barracks may swamp every future tank with low-cost infantry. At least
    // six infantry may always form the first screen; after that hold if the
    // line armour is still less than half the infantry count.
    let rich_needs_armour = !brain.director.under_attack_now() && rich
        && (infantry >= 6 && infantry_full && vehicles.saturating_mul(2) < infantry
            || (infantry>=8&&infantry.saturating_mul(100)>=
                brain.census.fighters.max(1).saturating_mul(infantry_ceiling)));
    // During the opening, preserve cash for the first armored wave and the
    // lab. Percentages alone permit an army of twenty cheap infantry while
    // the war factory and research queue cannot be funded. Keep a small
    // home screen, but stop mass production until the mining economy works.
    let infantry: usize = brain.census.tiers[Slot::Infantry.index()].iter().sum();
    let fragile_opening = brain.census.refineries <= 1
        && infantry >= 5 && budget.free < vehicle_floor.saturating_mul(3)
        && !brain.director.under_attack_now();
    let barracks_holds=ground_line_available && (fragile_opening || rich_needs_armour
        || (infantry_full && !rich
            && (budget.free>=vehicle_floor || a_soldier_would_reset_the_saving)));
    // Why the infantry line kept running: the ceiling is only as good as the
    // three numbers it reads. Traced like the build list's own line, so a
    // roster that is four fifths infantry can be attributed instead of guessed.
    if super::trace_enabled("AUTOPLAY_TRACE_COMPOSITION") && obs.tick() % 1800 == 0 {
        let infantry: usize = brain.census.tiers[Slot::Infantry.index()].iter().sum();
        log::info!(
            "composition trace: infantry={} fighters={} free={} vehicle_floor={} rich={} full={} below={} holds={} resetting={}",
            infantry,
            brain.census.fighters,
            budget.free,
            vehicle_floor,
            rich,
            infantry_full,
            infantry_short,
            barracks_holds,
            a_soldier_would_reset_the_saving,
        );
    }
    let (pads,aircraft_count)=super::investment::air_capacity(rules,obs);
    let establish_air_cover=brain.safety.air_purchase_due(obs.tick())
        &&pads>0&&vehicles>=4&&aircraft_count<pads.div_ceil(2)
        &&!brain.director.recovering_income()&&brain.census.refineries>0
        &&brain.census.harvesters>0;
    let order = if (!brain.maritime.contacts.is_empty()||!brain.maritime.unexplained.is_empty())
        && !last_miner_needed {
        [ProductionCategory::Ship,ProductionCategory::Vehicle,
         ProductionCategory::Infantry,ProductionCategory::Aircraft]
    } else if last_miner_needed || brain.mobilization.floor().is_some()
        || (brain.director.initialized() && !brain.director.under_attack_now()
            && budget.free < vehicle_floor.saturating_mul(3)) {
        [
            ProductionCategory::Vehicle,
            ProductionCategory::Infantry,
            ProductionCategory::Aircraft,
            ProductionCategory::Ship,
        ]
    } else if establish_air_cover && budget.free >= COMBAT_MIN_CREDITS {
        // Fill at most two aircraft per airfield before resuming the usual
        // tank-first spending. This is a one-time investment in air coverage,
        // not a permanent rule that starves the ground army.
        [
            ProductionCategory::Aircraft,
            ProductionCategory::Vehicle,
            ProductionCategory::Infantry,
            ProductionCategory::Ship,
        ]
    } else if infantry_short {
        [
            ProductionCategory::Infantry,
            ProductionCategory::Vehicle,
            ProductionCategory::Aircraft,
            ProductionCategory::Ship,
        ]
    } else {
        [
            ProductionCategory::Vehicle,
            ProductionCategory::Infantry,
            ProductionCategory::Aircraft,
            ProductionCategory::Ship,
        ]
    };
    let mut wave_funded = vehicle_claimed || brain.census.line(ProductionCategory::Vehicle).busy();
    for category in order {
        if air_claimed.contains(&category) || counter_line==Some(category)
            || (category == ProductionCategory::Vehicle && vehicle_claimed)
            || (category == ProductionCategory::Infantry && capture_claimed) {
            continue;
        }
        if brain.census.line(category).busy() {
            continue;
        }
        // An actual maritime contact is a capability requirement, not a
        // generic extra ship quota. Never let emergency/mobilization fall
        // through to an incompatible generic Ship purchase.
        if category==ProductionCategory::Ship
            && (!brain.maritime.contacts.is_empty()||!brain.maritime.unexplained.is_empty()
                ||!super::naval::landing_threats(brain,rules,obs).is_empty()) {
            let wanted=naval_combat(brain,rules,obs,budget.free);
            if queue_unit(rules,obs,&mut budget,out,wanted) {
                log::info!("auto play: stable_u9_naval_purchase tick={} type={}",
                    obs.tick(),wanted.map_or("?",|(ty,_)|ty.id.as_str()));
                continue;
            }
            // No real counter deficit: later ferry procurement can use this
            // strip, but the generic emergency fighter cannot.
            if hard_emergency || brain.mobilization.active(){continue;}
            let ferry=expedition_carrier(brain,rules,obs,category,budget.free);
            let _=queue_unit(rules,obs,&mut budget,out,ferry);
            continue;
        }
        // Proactive composition is independent of the enemy's current roster.
        // The first two hulls can still be tanks; a functioning line must not
        // build its tenth tank while it has no real mobile AA or support gun.
        if category == ProductionCategory::Vehicle && !hard_emergency && !miner_due
            && !brain.director.under_attack_now()
        {
            if let Some((ty,id,reason)) = reserve_vehicle(brain,rules,obs,budget.free) {
                if queue_unit(rules,obs,&mut budget,out,Some((ty,id))) {
                    wave_funded = true;
                    log::info!("auto play: v56_mix_purchase tick={} type={} reason={reason}",obs.tick(),ty.id);
                    continue;
                }
            }
        }
        if hard_emergency {
            let (class, naval) = match category {
                ProductionCategory::Infantry => (ObjectCategory::Infantry, None),
                ProductionCategory::Vehicle => (ObjectCategory::Vehicle, Some(false)),
                ProductionCategory::Aircraft => (ObjectCategory::Aircraft, None),
                ProductionCategory::Ship => (ObjectCategory::Vehicle, Some(true)),
                _ => continue,
            };
            if !brain.director.under_attack_now() && brain.director.initialized()
                && (matches!(category, ProductionCategory::Aircraft | ProductionCategory::Ship)
                    || (category == ProductionCategory::Infantry && (infantry >= 5 ||
                        (ground_line_available && budget.free < vehicle_floor.saturating_add(INFANTRY_MIN_CREDITS))))) { continue; }
            let product = fighter(brain, rules, obs, &budget, class, naval, infantry_short);
            queue_unit(rules, obs, &mut budget, out, product);
            continue;
        }
        // Opening first-wave procurement bypasses optional technology banks,
        // native team suggestions and speculative specialists. It still
        // protects the income chain and can answer an actual home raid.
        if let Some(floor) = brain.mobilization.floor() {
            if category == ProductionCategory::Vehicle {
                let second_miner = brain.census.harvesters == 1
                    && !brain.census.harvesters_served()
                    && !brain.director.under_attack_now();
                let additional_miner = if second_miner {
                    build::harvester(rules, obs).filter(|(ty, _)|
                        obs.can_build(rules, ty, true) == CanBuild::Yes
                        && obs.has_producer(rules, ty)
                        && budget.free >= obs.cost_of(rules, ty))
                } else { None };
                let wanted = if additional_miner.is_some() { additional_miner }
                    else if brain.director.under_attack_now() || budget.free >= floor {
                        fighter(brain, rules, obs, &budget, ObjectCategory::Vehicle, Some(false), infantry_short)
                    } else { None };
                wave_funded = queue_unit(rules, obs, &mut budget, out, wanted);
                if wave_funded && let Some((ty, _)) = wanted {
                    log::info!("auto play: mobilization_purchase tick={} type={} free={} floor={}",
                        obs.tick(), ty.id, budget.free, floor);
                }
                continue;
            }
            if !brain.director.under_attack_now() {
                if matches!(category, ProductionCategory::Aircraft | ProductionCategory::Ship) { continue; }
                // A small screen and confirmed income/capture specialists are
                // useful; mass infantry must not repeatedly reset tank savings.
                if category == ProductionCategory::Infantry && !wave_funded
                    && infantry >= 3 && budget.free < floor.saturating_add(INFANTRY_MIN_CREDITS)
                { continue; }
            }
        }
        // An army that already holds its share of infantry stops buying it,
        // so the wallet can reach a vehicle — unless the wallet is so far under
        // that price that one soldier would not set the saving back. Then the
        // barracks keeps turning rather than leaving both lines idle.
        // Savings forbid another mass rifleman purchase, not a single spy
        // against an actually observed infiltration opportunity. Otherwise
        // the opening's five-infantry cap silently blocks every spy when a
        // one-refinery house most needs enemy cash.
        // Select the actual specialist once. A boolean exception must not
        // bypass the bank and then fall through into an unrelated rifleman.
        let capture = if category == ProductionCategory::Infantry {
            neutral_asset_engineer(brain,rules,obs,budget.free)
                .or_else(|| early_oil_engineer(brain,rules,obs,budget.free))
                .or_else(|| urgent_engineer(brain,rules,obs,budget.free))
                .or_else(|| maintenance_engineer(brain,rules,obs,budget.free))
        } else { None };
        let infiltration = if category==ProductionCategory::Infantry
            && !brain.director.under_attack_now() && !brain.director.recovering_income()
        { early_spy_infiltration(brain,rules,obs,budget.free) } else { None };
        // A previously paid, available engineer can serve the next legal
        // capture while the same single infantry line buys a *spy* for a
        // separate visible infiltration opportunity. This is not a licence
        // to interrupt a repair or another active specialist assignment;
        // without a free engineer, procurement keeps its old capture-first
        // ordering. The spy still uses native Spyable/CanTakeBuilding.
        let free_engineer=brain.census.units.iter().any(|unit|
            unit.traits.engineer && unit.controllable() && !unit.in_service()
                && brain.tracked.tasks.get(unit.entity_id).is_none()
                && super::safety::native_capture_target(obs,unit).is_none()
                && !brain.tracked.held(obs.tick(),unit.entity_id)
                && !brain.specialist_shuttles.values().any(|job|
                    job.has_passenger(unit.entity_id)));
        let specialist=choose_specialist_purchase(capture,infiltration,free_engineer);
        if let Some((ty,id))=specialist {
            if queue_unit(rules,obs,&mut budget,out,Some((ty,id))) {
                let traits=census::Traits::of(rules,ty);
                if traits.engineer {let _=brain.engineers.propose(id,obs.tick());}
                else if traits.spy {
                    log::info!("auto play: rc12_spy_purchase_proposed tick={} available_engineer={free_engineer}",obs.tick());
                    brain.next_spy_purchase=obs.tick().saturating_add(
                        if obs.credits()>=5_000 {450} else {900});
                }
                continue;
            }
        }
        if category==ProductionCategory::Infantry && obs.forces_enabled()
            && obs.tick()>=brain.next_garrison_purchase_scan && !brain.mobilization.active()
            && !brain.director.recovering_under_fire() && !brain.director.under_attack_now()
            && !brain.director.recovering_income()
            && brain.census.available_fighters()>=3
            && (budget.free>=2800 || budget.free>=1500
                && budget.income.is_some_and(|rate|rate>=900))
            && brain.census.units.iter().filter(|u|u.traits.occupier
                && !u.in_service() && !u.hand
                && brain.tracked.tasks.get(u.entity_id).is_none()
                && obs.inside_transport(u.entity_id).is_none()
                && obs.attack_target(u.entity_id).is_none()).count()<3
        {
            brain.next_garrison_purchase_scan=obs.tick().saturating_add(30);
            // Spend only the remainder after the current vehicle/technology
            // reserve. A safe oil/ore cover opportunity is not mass infantry.
            let spare=budget.free.saturating_sub(if ground_line_available && !wave_funded {
                vehicle_floor
            } else {0}).saturating_sub(500);
            let mut candidates:Vec<_>=build::class_types(rules,obs,ObjectCategory::Infantry)
                .filter(|(ty,_)|ty.occupier && !ty.engineer && !ty.agent
                    && ty.build_limit!=1 && ty.build_limit != -1
                    && obs.cost_of(rules,ty)<=spare && obs.can_build(rules,ty,true)==CanBuild::Yes
                    && obs.has_producer(rules,ty)).collect();
            candidates.sort_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id));
            if let Some((ty,id,target))=candidates.into_iter().take(5).find_map(|(ty,id)|
                super::orders::garrison_recruitment_site(brain,rules,obs,ty)
                    .map(|target|(ty,id,target))) {
                if queue_unit(rules,obs,&mut budget,out,Some((ty,id))) {
                    log::info!("auto play: v66_garrison_purchase tick={} type={} site={target}",obs.tick(),ty.id);
                    continue;
                }
            }
        }
        // The construction reserve was deducted at function entry. Do not
        // suppress affordable purchases from the remaining cash a second time.
        // Expensive optional vehicles are still ranked by product_for when
        // affordable, but no longer monopolize all idle lines while saving.
        let combo_due = category == ProductionCategory::Infantry
            && combo_passenger_purchase(brain, rules, obs, budget.free).is_some();
        if barracks_holds && category == ProductionCategory::Infantry
            && !combo_due
        { continue; }
        // V49 stopgap: discretionary local counters cannot bypass savings,
        // barracks caps, opening/recovery ownership or a real specialist job.
        let optional_hold = if brain.director.initialized() && !brain.director.under_attack_now()
            && category != ProductionCategory::Vehicle && ground_line_available
            && !brain.census.line(ProductionCategory::Vehicle).busy() && !wave_funded {
            super::economy::discretionary_floor(budget.free,budget.income,vehicle_floor)
        } else { 0 };
        let line_budget = budget.reserving(optional_hold);
        if line_budget.free <= 0 { continue; }
        if category == ProductionCategory::Infantry && brain.director.initialized()
            && !brain.director.under_attack_now() && ground_line_available
            && infantry >= 5 && infantry_full && !combo_due { continue; }
        if !combo_due && !brain.mobilization.active()
            && !(barracks_holds && category == ProductionCategory::Infantry)
            && let Some(counter) = local_counter_purchase(brain,rules,obs,category,line_budget.free)
        {
            if obs.cost_of(rules,counter.0) <= line_budget.free
                && queue_unit(rules,obs,&mut budget,out,Some(counter)) {
                if category == ProductionCategory::Vehicle { wave_funded = true; }
                log::info!("auto play: local_counter_purchase tick={} type={}", obs.tick(),counter.0.id);
                continue;
            }
        }
        // A line holding a product, a queue or a finished object is working and
        // is not given another request; a line with nothing in it — including
        // one the house has not used yet — can be started. Whether the house
        // can make any type of this category at all is `CanBuild`'s answer, and
        // the candidate list below is already filtered by it.
        // A line the house does not own is not idle, it is absent: an aircraft
        // type the prerequisites allow but no airfield can make answers `Yes`
        // to `CanBuild` and is refused at the queue, every frame, for as long
        // as the wallet stays above its price. The plant is read off the rules
        // (`Factory=AircraftType`), which is the same owner the build list uses.
        if category == ProductionCategory::Aircraft && !has_aircraft_factory(rules, obs) {
            continue;
        }
        if category == ProductionCategory::Ship && !has_naval_factory(rules, obs) {
            continue;
        }
        let wanted = product_for(
            brain,
            rules,
            obs,
            &line_budget,
            category,
            infantry_short,
            vehicle_floor,
        ).filter(|(ty,_)| obs.cost_of(rules,ty) <= line_budget.free);
        // Only a request the shared ledger accepted counts as purchased.
        // The local budget is mutable: each category sees the credits already
        // promised to every earlier category *and* to the yard this frame.
        let queued = queue_unit(rules, obs, &mut budget, out, wanted);
        if queued && category == ProductionCategory::Vehicle { wave_funded = true; }
        if queued && let Some((ty,id))=wanted{
            let traits=census::Traits::of(rules,ty);
            if traits.engineer{
                let _=brain.engineers.propose(id,obs.tick());
            } else if traits.spy {
                // Infiltration is neither an engineer purchase nor an
                // immediate capture. The ledger for failed captures must not
                // silence the spy line, and spies need their own pacing.
                brain.next_spy_purchase = obs.tick().saturating_add(
                    if obs.credits() >= 5_000 { 450 } else { 900 });
            }
        }
    }
    budget
}

/// Restart income when it is the affordable dependency of a future MCV.
fn prefer_last_miner(free: i32, yard: i32, miner: i32) -> bool {
    free < yard.saturating_add(miner) && (miner <= free || yard > free)
}

/// Whether the army is short of its infantry share.
fn infantry_below_floor(census: &Census) -> bool {
    infantry_below_share(census, INFANTRY_SHARE_PERCENT)
}

fn infantry_above_ceiling(census: &Census) -> bool {
    infantry_above_share(census, INFANTRY_CEILING_PERCENT)
}

/// The common 40/55 infantry band overproduces cheap Soviet infantry while
/// its war factory waits for Rhino/Apocalypse money. Yuri's mind-control
/// infantry is more valuable than a conscript, so its ceiling remains higher.
/// The side numbers come from the rules' country side index, not unit names.
/// Wealth does not make low-tier riflemen infinitely useful. Once a screen
/// exists, leave the next barracks cycle to armour, tech and specialist tools
/// instead of treating a six-vehicle wallet as unlimited infantry permission.
#[cfg(all(test,tests_sim_p_s))]
fn rich_infantry_saturated(infantry: usize, fighters: usize) -> bool {
    infantry >= 8 && infantry.saturating_mul(100) >= fighters.max(1).saturating_mul(35)
}

fn infantry_targets(census:&Census)->(usize,usize) {
    if census.investment.infantry_floor>0 {
        (census.investment.infantry_floor,census.investment.infantry_ceiling)
    }else{(INFANTRY_SHARE_PERCENT,INFANTRY_CEILING_PERCENT)}
}

/// Production and replenishment are independent of the scenario name.
/// "NoLegalLine" is a current observation, not a claim that a future
/// capture, scripted reinforcement, or new prerequisite is impossible.
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub(super) enum Sustainment {
    #[default]
    NoLegalLine,
    FiniteWallet,
    IncomeBacked,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
enum MatchupKind { Controller, Air, Battery, Standoff, Armour, Infantry }

#[derive(Debug,Clone,Copy)]
struct MatchupContact {
    enemy:crate::sim::control::observation::EnemyEntity,
    kind:MatchupKind,
    air:bool,
    reach:i32,
    near:usize,
    far:usize,
}

#[derive(Debug,Clone,Copy)]
struct MatchupGap {
    contact:MatchupContact,
    need:usize,
    covered:usize,
}

#[derive(Debug,Default)]
pub(super) struct MatchupSurvey {
    sampled:Option<u64>,
    pub(super) sustainment:Sustainment,
    pub(super) mix:Option<(usize,usize)>,
    gaps:Vec<MatchupGap>,
    // This is proposal pacing, never an assumption that it was admitted
    // or that the purchased unit has arrived.
    pub(super) next_proposal:u64,
    next_review:u64,
}

const MATCHUP_TERM:u64=120;
const MATCHUP_MAX_ROWS:usize=8;

fn matchup_contact(rules:&RuleSet,obs:&Observation<'_>,
    e:crate::sim::control::observation::EnemyEntity)->Option<MatchupContact>{
    let ty=obs.object_type(rules,e.type_id)?;
    if !obs.naval_contact_visible(e.entity_id)||ty.naval{return None;}
    if ty.category==ObjectCategory::Building
        &&!obs.visible_enemy_building_operational(rules,e.entity_id){return None;}
    let (reach,control)=obs.observed_weapon_ranges(rules,e.entity_id);
    let air=super::siege_counter::combat_air_actor(rules,obs,e.entity_id);
    let kind=if control.is_some(){MatchupKind::Controller}
        else if air&&(reach>0||super::orders::is_combat_unit(rules,ty)){MatchupKind::Air}
        else if ty.category==ObjectCategory::Building{
            if reach<=0&&obs.observed_occupied_reach(rules,e.entity_id).is_none(){return None;}
            MatchupKind::Battery
        }else{
            if !super::orders::is_combat_unit(rules,ty){return None;}
            if reach>=7{MatchupKind::Standoff}
            else if ty.category==ObjectCategory::Vehicle{MatchupKind::Armour}
            else if ty.category==ObjectCategory::Infantry{MatchupKind::Infantry}
            else{return None;}
        };
    let reach=if kind==MatchupKind::Controller{control.unwrap_or(reach)}
        else{obs.observed_occupied_reach(rules,e.entity_id).unwrap_or(reach).max(reach)};
    Some(MatchupContact{enemy:e,kind,air,reach,near:0,far:0})
}

/// A remote observation is preparation evidence, not an immediate raid.
/// Limit each stock floor and never multiply it by the number of houses.
fn matchup_need(near:usize,far:usize,fighters:usize)->usize{
    if near==0{return far.min(2);}
    let cap=(fighters/3+2).clamp(2,8);
    near.saturating_mul(2).clamp(2,cap)
}

fn matchup_weapon_quality(rules:&RuleSet,weapon:&crate::rules::weapon_type::WeaponType,
    enemy:&ObjectType,contact:MatchupContact,immune:bool)->i32{
    use crate::rules::combat_capability::{WeaponMatch,weapon_match};
    let WeaponMatch::Direct(fire)=weapon_match(rules,weapon,enemy,contact.air)
        else{return 0;};
    let reach=fire.range_cells();
    let output=fire.output90();
    if output<8||reach<=0||weapon.minimum_range_leptons>=weapon.range_leptons{return 0;}
    // No speculative damage credit for parasites, mind control, spawn
    // weapons, repair, or unmodeled effects; their existing owners remain.
    if contact.kind==MatchupKind::Controller&&!immune
        &&reach<=contact.reach.saturating_add(1){return 0;}
    if contact.kind==MatchupKind::Battery&&reach<=contact.reach{return 0;}
    if contact.kind==MatchupKind::Standoff
        &&reach.saturating_add(2)<contact.reach{return 0;}
    output.saturating_add(reach.saturating_mul(4))
}

fn matchup_fresh_quality(rules:&RuleSet,ty:&ObjectType,enemy:&ObjectType,
    contact:MatchupContact)->i32{
    // Empty gunner, not all hypothetical passenger modes. A prospective
    // deployable gun is a stock capability, not a guaranteed ready shot.
    let slots=if ty.gunner{1}else{ty.weapon_record_count()};
    (0..slots).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .map(|w|matchup_weapon_quality(rules,w,enemy,contact,ty.immune_to_psionics))
        .max().unwrap_or(0)
}

fn matchup_live_quality(rules:&RuleSet,obs:&Observation<'_>,u:&census::Unit,
    enemy:&ObjectType,contact:MatchupContact)->i32{
    let Some(ty)=obs.object_type(rules,u.type_id)else{return 0;};
    if ty.naval{return 0;}
    let immune=obs.own_control_immune(rules,u.entity_id);
    let slots=if ty.gunner{1}else{ty.weapon_record_count()};
    let deployed=obs.is_deployed(u.entity_id);
    (0..slots).filter(|&slot|u.traits.deploy_slot.is_none_or(|deploy|
            if deployed{slot==deploy}else{slot!=deploy}))
        .filter_map(|slot|obs.observed_actor_weapon(rules,u.entity_id,slot))
        .map(|w|matchup_weapon_quality(rules,w,enemy,contact,immune))
        .max().unwrap_or(0)
}

pub(super) fn refresh_matchup(survey:&mut MatchupSurvey,brain:&AssistBrain,
    rules:&RuleSet,obs:&Observation<'_>,income:Option<i32>){
    use std::collections::BTreeMap;
    let now=obs.tick();
    if survey.sampled.is_some_and(|at|now.saturating_sub(at)<MATCHUP_TERM){return;}
    survey.sampled=Some(now);
    let roster=|category|build::all_class_types(rules,obs,category)
        .filter(|(ty,_)|!ty.naval&&super::orders::is_combat_unit(rules,ty)
            &&obs.can_build(rules,ty,true)==CanBuild::Yes&&obs.has_producer(rules,ty))
        .filter_map(|(ty,id)|{
            let cost=obs.cost_of(rules,ty);
            (cost>0).then_some((ty,id,cost))
        }).collect::<Vec<_>>();
    let infantry=roster(ObjectCategory::Infantry);
    let vehicles=roster(ObjectCategory::Vehicle);
    let aircraft=roster(ObjectCategory::Aircraft);
    // A currently buildable ship is a production capability even if this
    // land/air matchup survey deliberately leaves naval choice to its owner.
    let sea_line=has_naval_factory(rules,obs)
        &&build::all_class_types(rules,obs,ObjectCategory::Vehicle).any(|(ty,_)|
            ty.naval&&super::orders::is_combat_unit(rules,ty)
            &&obs.can_build(rules,ty,true)==CanBuild::Yes&&obs.has_producer(rules,ty));
    survey.sustainment=if infantry.is_empty()&&vehicles.is_empty()&&aircraft.is_empty()&&!sea_line{
        Sustainment::NoLegalLine
    }else if income.is_some_and(|rate|rate>0)
        ||(income.is_none()&&brain.census.harvesters>0&&brain.census.refineries>0){
        Sustainment::IncomeBacked}
    else{Sustainment::FiniteWallet};
    let mut groups=BTreeMap::<(MatchupKind,InternedId,bool,i32),MatchupContact>::new();
    // One current-visibility pass. Keep actual active gunner/controller
    // modes separate even when their base type IDs are equal.
    for e in obs.visible_enemy_entities(){
        let Some(mut contact)=matchup_contact(rules,obs,e)else{continue;};
        let local=brain.census.base_cell.is_some_and(|home|
            super::advance::cell_distance(home,e.cell)<=44)
            ||brain.push_target.is_some_and(|(_,_,front)|
                super::advance::cell_distance(front,e.cell)<=24)
            ||brain.census.near_controllable_combat(e.cell,16);
        if local{contact.near=1;}else{contact.far=1;}
        let key=(contact.kind,e.type_id,contact.air,contact.reach);
        groups.entry(key).and_modify(|old|{
            let replace=(local&&old.near==0)
                ||(local==(old.near>0)&&e.entity_id<old.enemy.entity_id);
            if replace{old.enemy=e;}
            old.near=old.near.saturating_add(contact.near).min(32);
            old.far=old.far.saturating_add(contact.far).min(32);
        }).or_insert(contact);
    }
    let mut contacts:Vec<_>=groups.into_values().collect();
    contacts.sort_by_key(|c|(c.near==0,c.kind,std::cmp::Reverse(c.near),
        std::cmp::Reverse(c.far),c.enemy.entity_id));
    let mut class_rows=BTreeMap::<MatchupKind,usize>::new();
    let mut i=0u64;let mut v=0u64;
    survey.gaps.clear();
    for c in contacts{
        if survey.gaps.len()>=MATCHUP_MAX_ROWS{break;}
        let n=class_rows.entry(c.kind).or_default();
        if *n>=2{continue;}
        *n+=1;
        let Some(enemy)=obs.object_type(rules,c.enemy.type_id)else{continue;};
        let quality=|list:&[(&ObjectType,InternedId,i32)]|list.iter()
            .map(|(ty,_,price)|i64::from(matchup_fresh_quality(rules,ty,enemy,c))
                *1000/i64::from(*price)).max().unwrap_or(0).max(0) as u64;
        // Limit remote mass and count each row once. This mix is a soft
        // wallet hint, not a replacement for the ordinary line floors.
        let weight=(c.near.min(6)*2+c.far.min(2)).max(1) as u64;
        i=i.saturating_add(quality(&infantry).saturating_mul(weight));
        v=v.saturating_add(quality(&vehicles).saturating_mul(weight));
        let need=matchup_need(c.near,c.far,brain.census.fighters);
        // Each body contributes at most one stock unit per row. Different
        // rows are evaluated separately and are NOT summed into a claim
        // that one multipurpose body can fight on every front at once.
        let mut covered=brain.census.units.iter().filter(|u|
            brain.census.available(u)&&u.health_permille>=500
                &&!brain.census.detached.contains(&u.entity_id)
                &&!brain.tracked.held(now,u.entity_id)
                &&!u.traits.irreplaceable&&!u.traits.suicide
                &&!obs.own_warp_in_progress(u.entity_id)
                &&!obs.own_repair_service(rules,u.entity_id))
            .filter(|u|matchup_live_quality(rules,obs,u,enemy,c)>0)
            .take(need).count();
        for line in [ProductionCategory::Infantry,ProductionCategory::Vehicle,ProductionCategory::Aircraft]{
            if brain.census.line(line).product.or(brain.census.line(line).ready)
                .and_then(|id|obs.object_type(rules,id))
                .is_some_and(|ty|!ty.naval&&matchup_fresh_quality(rules,ty,enemy,c)>0){
                covered=covered.saturating_add(1);
            }
        }
        survey.gaps.push(MatchupGap{contact:c,need,covered});
    }
    let wanted=if infantry.is_empty()||vehicles.is_empty(){
        (INFANTRY_SHARE_PERCENT,INFANTRY_CEILING_PERCENT)
    }else{mix_band(i,v)};
    let old=survey.mix.map_or(wanted.0,|m|m.0);
    let floor=wanted.0.clamp(old.saturating_sub(5),old.saturating_add(5));
    survey.mix=Some((floor,floor+15));
    if now%600==0{
        let gaps:Vec<_>=survey.gaps.iter().map(|g|(g.contact.kind,g.contact.enemy.type_id,
            g.contact.near,g.contact.far,g.need,g.covered)).collect();
        log::info!("auto play: ap008_matchup tick={now} supply={:?} mix={:?} gaps={gaps:?}",
            survey.sustainment,survey.mix);
    }
}

/// One discretionary, affordable purchase from the existing budget. A
/// live producer and the actual observed representative are revalidated.
/// No new saving promise and no separate queue/command issuer.
fn matchup_purchase<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    out:&Outbox,budget:&Budget,vehicle_claimed:bool,capture_claimed:bool,
    infantry_ceiling:usize,vehicle_floor:i32)
    ->Option<(ProductionCategory,&'r ObjectType,InternedId,MatchupKind)>{
    let survey=&brain.investment.matchup;
    let now=obs.tick();
    if now<survey.next_proposal||survey.sampled.is_none_or(|at|now.saturating_sub(at)>=MATCHUP_TERM)
        ||survey.sustainment==Sustainment::NoLegalLine||brain.census.fighters<4
        ||!survey.gaps.iter().any(|g|g.need>g.covered){return None;}
    let mut legal=Vec::new();
    for category in [ProductionCategory::Infantry,ProductionCategory::Vehicle,ProductionCategory::Aircraft]{
        if brain.census.line(category).busy()
            ||super::plan::line_proposed(rules,obs,out,category)
            ||(category==ProductionCategory::Vehicle&&vehicle_claimed)
            ||(category==ProductionCategory::Infantry&&(capture_claimed
                ||infantry_above_share(&brain.census,infantry_ceiling))){continue;}
        let reserve=if category!=ProductionCategory::Vehicle&&!vehicle_claimed
            &&has_ground_line(rules,obs)&&!brain.census.line(ProductionCategory::Vehicle).busy(){
            vehicle_floor.max(0)
        }else{0};
        let free=budget.free.saturating_sub(reserve);
        if free<=0{continue;}
        for (ty,id) in build::all_class_types(rules,obs,category.object_category()){
            if ty.naval||!super::orders::is_combat_unit(rules,ty){continue;}
            let price=obs.cost_of(rules,ty);
            if price<=0||price>free
                ||obs.can_build(rules,ty,true)!=CanBuild::Yes||!obs.has_producer(rules,ty)
                ||!super::doctrine::may_produce(brain,rules,obs,ty)
                ||!air_stock_allows(rules,obs,ty)
                ||obs.intent_on_cooldown(&Intent::QueueProduction{type_id:id})
                ||(category==ProductionCategory::Aircraft
                    &&(!airship_due(brain,rules,obs,ty)||(ty.airport_bound
                        &&!brain.safety.air_type_purchase_due(id,now)))){continue;}
            legal.push((category,ty,id,price,free));
        }
    }
    if legal.is_empty(){return None;}
    for gap in survey.gaps.iter().filter(|g|g.need>g.covered){
        let c=gap.contact;
        if !obs.visible_enemy_contains(c.enemy.entity_id)||!obs.is_hostile(c.enemy.entity_id){continue;}
        let Some(cell)=obs.observed_object_cell(c.enemy.entity_id)else{continue;};
        let Some(live)=matchup_contact(rules,obs,
            crate::sim::control::observation::EnemyEntity{cell,..c.enemy})else{continue;};
        if live.kind!=c.kind||live.air!=c.air||live.reach!=c.reach{continue;}
        let Some(enemy)=obs.entity_type(rules,c.enemy.entity_id)else{continue;};
        if obs.object_type(rules,c.enemy.type_id).is_none_or(|ty|ty.id!=enemy.id){continue;}
        let mut best:Option<(i64,i32,i32,InternedId,ProductionCategory,&ObjectType)>=None;
        for &(category,ty,id,price,free) in &legal{
            // Do not drain a finite wallet for a speculative remote
            // counter. Local emergencies and ordinary production have
            // their original separate paths.
            if survey.sustainment==Sustainment::FiniteWallet&&c.near==0
                &&price>free/3{continue;}
            let q=matchup_fresh_quality(rules,ty,enemy,c);
            if q<=0{continue;}
            let efficiency=i64::from(q)*1000/i64::from(price);
            if best.as_ref().is_none_or(|b|
                (efficiency,q,-price,std::cmp::Reverse(id))>
                (b.0,b.1,-b.2,std::cmp::Reverse(b.3))){
                best=Some((efficiency,q,price,id,category,ty));
            }
        }
        if let Some((_,_,_,id,category,ty))=best{return Some((category,ty,id,c.kind));}
    }
    None
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap008_matchup_stock_floors_bound_remote_mass_and_local_need(){
    assert_eq!(matchup_need(0,0,100),0);
    assert_eq!(matchup_need(0,119,100),2);
    assert_eq!(matchup_need(1,119,4),2);
    assert_eq!(matchup_need(200,119,4),3);
    assert_eq!(matchup_need(200,119,1000),8);
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap008_matchup_direct_counter_requires_verses_range_or_immunity(){
    let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=TARGET\n1=SHORTY\n2=LONGY\n3=IMMUNE\n4=AAONLY\n\
         [TARGET]\nStrength=600\nArmor=heavy\nSpeed=5\n\
         [SHORTY]\nStrength=300\nPrimary=Short\n\
         [LONGY]\nStrength=300\nPrimary=Long\n\
         [IMMUNE]\nStrength=300\nPrimary=Short\nImmuneToPsionics=yes\n\
         [AAONLY]\nStrength=300\nPrimary=OnlyAir\n\
         [Short]\nDamage=60\nROF=30\nRange=4\nWarhead=Hit\nProjectile=Ground\n\
         [Long]\nDamage=60\nROF=30\nRange=9\nWarhead=Hit\nProjectile=Ground\n\
         [OnlyAir]\nDamage=60\nROF=30\nRange=9\nWarhead=Hit\nProjectile=Air\n\
         [Ground]\nAG=yes\nAA=no\nInviso=yes\n\
         [Air]\nAG=no\nAA=yes\nInviso=yes\n\
         [Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )).expect("matchup rules");
    let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA808);
    sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
    let owner=sim.interner.intern("Americans");
    let obs=Observation::new(&sim,owner);
    let enemy=rules.object("TARGET").unwrap();
    let c=MatchupContact{
        enemy:crate::sim::control::observation::EnemyEntity{
            entity_id:1,type_id:obs.type_id("TARGET").unwrap(),cell:(20,20)},
        kind:MatchupKind::Controller,air:false,reach:6,near:1,far:0};
    let q=|name|matchup_fresh_quality(&rules,rules.object(name).unwrap(),enemy,c);
    assert_eq!(q("SHORTY"),0);
    assert!(q("LONGY")>0);
    assert!(q("IMMUNE")>0);
    assert_eq!(q("AAONLY"),0);
}

fn mix_band(infantry:u64,vehicles:u64)->(usize,usize) {
    let total=infantry.saturating_add(vehicles);
    if total==0{return (INFANTRY_SHARE_PERCENT,INFANTRY_CEILING_PERCENT);}
    let floor=25+(infantry.saturating_mul(20)/total) as usize;
    (floor,floor+15)
}

fn infantry_below_share(census: &Census, percent: usize) -> bool {
    let infantry: usize = census.tiers[Slot::Infantry.index()].iter().sum();
    infantry * 100 < census.fighters.max(1) * percent
}

fn infantry_above_share(census: &Census, percent: usize) -> bool {
    let infantry: usize = census.tiers[Slot::Infantry.index()].iter().sum();
    infantry * 100 > census.fighters.max(1) * percent
}

/// How many engineers the house keeps, and how many spies.
///
/// Two and one. An engineer is spent the moment it walks into a building, so
/// the house wants another behind it — a captured refinery is worth a dozen
/// soldiers, and the second engineer is the one that takes it after the first
/// is gone. A spy is a raid that walks for minutes and is worth exactly one at
/// a time: it does its work in a single building and does not come out.
const ENGINEER_WANT: usize = 2;
// Three, not one. The user's report: "AI 不太会分辨间谍，偷钱几乎成功率很高" —
// the enemy does not screen for a spy, so the walk usually lands. At one the
// house could ever take one infiltration per match, and the veteran classes
// (barracks, war factory, lab) are three separate prizes.
const SPY_WANT: usize = 3;

/// How many attack dogs the house keeps: one for the scan, a second behind it
/// for the dog the enemy sends at the first.
const DOG_WANT: usize = 2;
/// Crates can spawn anywhere. Once the normal scouts and infiltration tools
/// are established, a prosperous house may keep a larger independent crate
/// detail without making the opening starve for dogs.
const CRATE_SCOUT_WANT: usize = 4;

/// Engineers that may come to nothing before the house stops buying them.
///
/// An engineer is consumed by success and by failure alike, so a live count
/// cannot tell the two apart: buy two, take two buildings, and the count reads
/// zero and asks for two more. That is the wishlist's 狂造工程师拖垮经济 — the
/// economy dies of a good idea repeated past the point where there is anything
/// worth taking.
///
/// A capture is worth roughly a refinery, so a house that takes one building
/// every two engineers is doing well and should keep buying. The number here is
/// the point where the errands are not landing: four bought per building taken.
const ENGINEER_WASTE_PATIENCE: u32 = 4;

/// How long the house stops buying engineers after that ratio is passed, in
/// frames: two minutes. Long enough for the front to move and the remaining
/// neutral buildings to be taken or lost, short enough to try again.
const ENGINEER_QUIET_FRAMES: u64 = 1_800;

/// What the engineer line has spent, and what it got for it.
///
/// The one piece of state this file keeps: a count of units produced is not a
/// ledger, and the question "is another engineer worth buying" is a ratio of
/// two totals rather than a reading of the field.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EngineerLedger {
    /// Engineers bought, as the queue saw them. Spies have a separate cooldown.
    pub(super) bought: u32,
    /// Buildings taken: a capture that landed.
    pub(super) captured: u32,
    repaired: u32,
    /// The frame the house stops buying until, once the ratio fails.
    pub(super) quiet_until: u64,
    /// Failures already considered. A living engineer is not yet a loss.
    accounted_failures: u32,
    /// Limit retries in an active siege even when the normal loss ratio cools down.
    last_bought_at: Option<u64>,
    proposed:Option<(InternedId,u64)>,
}

impl EngineerLedger {
    /// Whether the house may buy another engineer this frame.
    ///
    /// The window is the only gate. The ratio decides whether a purchase
    /// *enters* a window, not whether the house may ever buy again: a ratio
    /// that failed stays failed as the count grows, so gating on it directly
    /// would stop the line for the rest of the match after one bad run. What
    /// the house does instead is try one more when the window expires — if that
    /// one lands, the ratio recovers; if not, it waits another window.
    pub(super) fn may_buy(&self, tick: u64) -> bool {
        tick >= self.quiet_until&&self.proposed.is_none()
    }

    /// A locally accepted request is not yet an observed production.
    fn propose(&mut self,type_id:InternedId,tick:u64)->bool{
        if self.proposed.is_some(){return false;}
        self.proposed=Some((type_id,tick));
        true
    }

    pub(super) fn refuse_proposal(&mut self,type_id:InternedId,tick:u64)->bool{
        if self.proposed!=Some((type_id,tick)){return false;}
        self.proposed=None;
        true
    }

    fn settle_proposal(&mut self,confirmed:bool){
        if let Some((_,tick))=self.proposed.take(){
            if confirmed{self.note_bought(tick);}
        }
    }

    /// Record one observed purchase.
    pub(super) fn note_bought(&mut self, tick: u64) {
        self.bought = self.bought.saturating_add(1);
        self.last_bought_at = Some(tick);
    }

    fn siege_retry_ready(&self, tick: u64) -> bool {
        self.proposed.is_none()&&self.last_bought_at.is_none_or(|last|
            tick.saturating_sub(last)>=600)
    }

    /// Only *lost* engineers count as a failed capture. The old buy/capture
    /// ratio punished freshly purchased, still-walking engineers as failures
    /// and could freeze a perfectly safe oil-derrick expansion for two minutes.
    pub(super) fn observe_outcomes(&mut self, tick: u64, alive: usize) {
        let lost = self.bought.saturating_sub(self.captured).saturating_sub(self.repaired)
            .saturating_sub(u32::try_from(alive).unwrap_or(u32::MAX));
        if lost >= ENGINEER_WASTE_PATIENCE
            && lost > self.captured.saturating_mul(2)
            && lost > self.accounted_failures
        {
            self.quiet_until = tick.saturating_add(ENGINEER_QUIET_FRAMES);
            self.accounted_failures = lost;
        }
    }

    /// Record one building taken by a capturer.
    pub(super) fn note_captured(&mut self) {
        self.captured = self.captured.saturating_add(1);
    }

    pub(super) fn note_repaired(&mut self) {
        self.repaired=self.repaired.saturating_add(1);
    }
}

/// Reconcile one proposed engineer against the actual native production
/// line. An absent queue after the result window is unconfirmed, not a lost
/// engineer. Preserve normal purchase/placement ordering.
pub(super) fn observe_engineer_purchase(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let Some((id,at))=brain.engineers.proposed else{return;};
    if obs.tick()<=at{return;}
    let confirmed=obs.in_production(rules,id);
    if !confirmed&&obs.tick().saturating_sub(at)<90{return;}
    if !confirmed&&obs.has_pending_production_commands()
        &&obs.tick().saturating_sub(at)<450{return;}
    brain.engineers.settle_proposal(confirmed);
    brain.tracked.settle_capture_proposal(confirmed);
    log::info!("auto play: stable_u19_engineer_receipt tick={} type={id} proposal={at} observed={confirmed}",obs.tick());
}

/// The tool this line should make, when the house has fewer than it wants and
/// can pay for one.
///
/// Neither an engineer nor a spy is army, and neither was being made: the
/// house's own choice (`chosen_product`) reads the AI's unit choices, which
/// the simulation never fills for a house a human controls, and the army's own
/// ranking refuses both. So the capture and infiltration steps have been
/// running against an empty army — the engineer that was never built.
fn tool<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    credits: i32,
    ledger: &EngineerLedger,
    spy_ready: bool,
    known_spy_site: bool,
    crate_work: bool,
) -> Option<(&'r ObjectType, InternedId)> {
    let engineers = census
        .units
        .iter()
        .filter(|unit| unit.traits.engineer)
        .count();
    let spies = census.units.iter().filter(|unit| unit.traits.spy).count();
    // The attack dog: `NotHuman=yes` with `Natural=yes` is retail's only such
    // pair, and it is the unit the scan role is built on. Nothing else in the
    // infantry list can look at the map — a rifleman walks where it is put and
    // sees only what its gun reaches.
    let dogs = census.units.iter().filter(|unit| unit.traits.scout).count();
    // The live count is what the house has; the ledger is what it has spent.
    // Both are needed: the count says whether there is a hole, the ledger says
    // whether filling it has been working.
    let may_buy_capturers = ledger.may_buy(obs.tick());
    // The opening needs two engineers, but a prosperous house with several
    // *discovered, locally clear* capturable sites may support parallel
    // operations. Unseen enemy technology is never counted as opportunity.
    let clear_sites = obs.capturable_buildings(rules).filter(|target| {
        obs.is_cell_revealed(target.cell.0, target.cell.1)
            && (!obs.is_hostile(target.entity_id)
                || obs.is_cell_visible(target.cell.0, target.cell.1))
            && !obs.visible_enemy_entities().any(|enemy| {
                obs.object_type(rules, enemy.type_id)
                    .is_some_and(|ty| ty.category != ObjectCategory::Building)
                    && super::squared_distance(enemy.cell, target.cell) <= 7 * 7
            })
    }).take(12).count();
    // Generated maps can hold six or more genuinely capturable abandoned
    // factories and yards. A two-engineer ceiling leaves them standing while
    // the opposing side develops. Scale only with *revealed, locally safe*
    // opportunities and cash, never with omniscient hidden neutral sites.
    let engineer_want = if clear_sites >= 6 && credits >= 2_500 { 6 }
        else if clear_sites >= 3 && credits >= 1_500 { 4 }
        else if clear_sites >= 2 && credits >= 900 { 3 }
        else { ENGINEER_WANT };
    let want_engineer = engineers < engineer_want && may_buy_capturers;
    let visible_spy_target = obs.spyable_buildings(rules).any(|target| {
        obs.is_cell_visible(target.cell.0, target.cell.1)
    });
    // An identified infiltration target gets priority, but a wealthy house
    // that already owns its scouting/capture tools can prepare one spy before
    // its first sighting. A hard visibility-only requirement prevented both
    // the existing tool fixture and real fog-of-war anticipation from working.
    let spy_preparation = engineers >= ENGINEER_WANT
        && dogs >= DOG_WANT
        && credits >= 3_000;
    // A dog sighting remains useful for a later spy even after fog closes.
    // The site authorizes *reconnaissance only*, never a blind Capture click.
    let want_spy = spies < SPY_WANT && spy_ready
        && (visible_spy_target || (known_spy_site && credits >= 900)
            || spy_preparation);
    // Once the first scout and engineer are available, a visible infiltration
    // opportunity deserves a slot before another engineer is purchased.
    let urgent_spy = want_spy && dogs >= 1 && engineers >= 1 && spies == 0;
    let want_dog = dogs < DOG_WANT
        || (crate_work && dogs < CRATE_SCOUT_WANT
            && spies >= 1 && credits >= 2_500);
    if !want_engineer && !want_spy && !want_dog {
        return None;
    }
    build::class_types(rules, obs, ObjectCategory::Infantry)
        .map(|(ty, id)| (ty, id, census::Traits::of(rules, ty)))
        .filter(|(_, _, traits)| {
            (traits.engineer && want_engineer)
                || (traits.spy && want_spy)
                || (traits.scout && want_dog)
        })
        .filter(|(ty, _, _)| obs.cost_of(rules, ty) <= credits)
        // The dog first. It is the cheapest pair of eyes the house has, it wins
        // the engineer race against a house that opens without one, and it is
        // the only early answer to an enemy engineer walking into the base —
        // without one the house loses the capture race it never noticed it was
        // in. The engineer second: a spy's work is a raid, an engineer's is the
        // base's own growth. Then the cheaper, then the earlier rule.
        .min_by_key(|(ty, id, traits)| {
            (
                u8::from(!(urgent_spy && traits.spy)),
                u8::from(!traits.scout),
                u8::from(!traits.engineer),
                obs.cost_of(rules, ty),
                *id,
            )
        })
        .map(|(ty, id, _)| (ty, id))
}

/// A visible engineering job may exist before it is safe to approach.
/// Immediate capture and one prepared specialist share the same selector,
/// stock limit, native infantry producer, and wallet in both game modes.
fn engineering_demand<'r>(brain:&mut AssistBrain,rules:&'r RuleSet,
    obs:&Observation<'_>,free:i32)->Option<(&'r ObjectType,InternedId,
        Option<crate::sim::control::observation::EnemyEntity>)> {
    let now=obs.tick();
    if now<brain.engineering_scan_after {return None;}
    brain.engineering_scan_after=now.saturating_add(30);
    if !brain.engineers.may_buy(now) || !brain.engineers.siege_retry_ready(now) {return None;}
    let (field,_)=capture_engineer_stock(brain,obs);
    if field>=4 {return None;}
    // A fresh, not-yet-delivered engineer is already a production result.
    if brain.census.units.iter().any(|u|u.traits.engineer && !u.hand && !u.orderable
        && obs.inside_transport(u.entity_id).is_none()) {return None;}
    let mut legal:Vec<_>=build::all_class_types(rules,obs,ObjectCategory::Infantry)
        .filter(|(ty,_)|ty.engineer && obs.can_build(rules,ty,true)==CanBuild::Yes
            && obs.has_producer(rules,ty) && obs.cost_of(rules,ty)<=free)
        .collect();
    legal.sort_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id));
    if legal.is_empty() {return None;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut sites:Vec<_>=obs.engineering_sites(rules).collect();
    let from=brain.census.base_cell.or(brain.census.rally).unwrap_or((0,0));
    sites.sort_by_key(|(site,repair)|(*repair,
        std::cmp::Reverse(super::asset_ops::capture_priority(rules,obs,site,from,true)),
        site.entity_id));
    // A threatened or temporarily covered target is not a reason to train
    // several idle engineers. With no field stock, retain at most one
    // preparation candidate; actual ready jobs still win this same scan.
    let prepare=field==0 && obs.forces_enabled()
        && brain.census.available_ground_fighters(rules,obs)>=4;
    let mut standby=None;
    for (site,repair) in sites {
        let id=site.entity_id;
        if brain.tracked.tasks.pending_at(super::tasks::JobKind::Engineer,id)>0
            || brain.tracked.pending_captures(now,id).next().is_some()
            || (!repair && !brain.tracked.capture_purchase_due(now,id)) {continue;}
        if repair {
            if !super::orders::campaign_repair_needed(brain,rules,obs,&site,&visible) {continue;}
        } else {
            if !brain.asset_ops.purchase_ready(id)
                || !super::asset_ops::capture_opportunity(brain,rules,obs,&site,&visible)
            {
                if prepare && standby.is_none() {
                    standby=legal.iter().copied().find(|(ty,_)|
                        super::orders::engineer_preparation_route(rules,obs,ty,&site,&visible))
                        .map(|(ty,type_id)|(ty,type_id,id));
                }
                continue;
            }
        }
        // An idle specialist on another island is not stock for this prize.
        let available=brain.census.units.iter().any(|u|{
            let actor=u.entity_id;
            u.traits.engineer && u.controllable() && !u.in_service()
                && !brain.tracked.held(now,actor) && brain.tracked.tasks.get(actor).is_none()
                && !brain.specialist_shuttles.values().any(|trip|trip.has_passenger(actor))
                && obs.can_take_building(rules,actor,id)
                && super::safety::specialist_approach_safe(rules,obs,actor,id)
        });
        if available {continue;}
        if let Some(engineer)=legal.iter().copied().find(|(ty,_)|
            obs.current_producer(rules,ty).and_then(|id|obs.observed_object_cell(id))
                .is_some_and(|from|brain.safety.specialist_route(false,from,site.cell))
            &&super::orders::engineer_recruitment_route(rules,obs,ty,&site,&visible))
        {
            log::info!("auto play: v59_engineer_need tick={now} target={id} repair={repair} field={field}");
            return Some((engineer.0,engineer.1,(!repair).then_some(site)));
        }
        if prepare && !repair && standby.is_none() {
            standby=legal.iter().copied().find(|(ty,_)|
                super::orders::engineer_preparation_route(rules,obs,ty,&site,&visible))
                .map(|(ty,type_id)|(ty,type_id,id));
        }
    }
    if let Some((ty,id,site))=standby {
        log::info!("auto play: stable_u2_engineer_prepare tick={now} type={} site={site}",ty.id);
        // Only produce a standby engineer. No future unsafe capture click
        // and no prize/fire reservation before an actual safe assignment.
        return Some((ty,id,None));
    }
    None
}

/// Buy a small, bounded capture detail for **currently visible** neutral
/// tech, abandoned yards, production plants and public infrastructure. The
/// native engineer click still determines capture legality on arrival. We do
/// not consult shrouded neutral structures to plan spending or navigation.
fn asset_engineer_choice<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>, free: i32,
    regional:bool,
) -> Option<(&'r ObjectType, InternedId, crate::sim::control::observation::EnemyEntity)> {
    if brain.director.under_attack_now() || brain.director.recovering_income()
        || !brain.engineers.may_buy(obs.tick()) { return None; }
    let (field,_)=capture_engineer_stock(brain,obs);
    if field>=4 {return None;}
    // A just-completed product is not an idle engineer, but it is already
    // paid for. Wait for native delivery before buying another one.
    if brain.census.units.iter().any(|u|u.traits.engineer && !u.hand && !u.orderable
        && obs.inside_transport(u.entity_id).is_none()) {return None;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let now=obs.tick();
    let spare_for_ordinary_assets=brain.census.available_fighters()>=4
        && core_armour_floor(brain,rules,obs).is_none();
    let next_vehicle_cost=super::economy::line_vehicle_floor(rules,obs).unwrap_or(900);
    let mut best=None;
    for (engineer,id) in build::all_class_types(rules,obs,ObjectCategory::Infantry)
        .filter(|(ty,_)|ty.engineer && obs.can_build(rules,ty,true)==CanBuild::Yes
            && obs.has_producer(rules,ty) && obs.cost_of(rules,ty)>0 && obs.cost_of(rules,ty)<=free)
    {
        let Some(current)=obs.current_producer(rules,engineer)else{continue;};
        let producers=if regional{super::regional_production::options(brain,rules,obs,engineer)}
            else{vec![current]};
        for site in obs.engineering_sites(rules)
            .filter_map(|(site,repair)|(!repair).then_some(site)) {
            let Some(ty)=obs.object_type(rules,site.type_id) else {continue;};
            let target=site.entity_id;
            let repairable=if rules.ares() {
                ty.building_type_ext().engineer_repairable(ty.repairable)
            }else{ty.repairable};
            let ordinary_neutral=obs.visible_passive_structure(target)
                && !obs.is_hostile(target) && repairable && !ty.can_be_occupied
                && !ty.bridge_repair_hut && !ty.is_1x1_with_undeploy()
                && spare_for_ordinary_assets
                && free>=obs.cost_of(rules,engineer).saturating_add(next_vehicle_cost);
            if !ty.capturable || !(super::asset_ops::strategic_capture_value(rules,ty)
                || ordinary_neutral
                || (obs.is_hostile(target) && obs.easy_capture_candidate(rules,target)
                    && obs.cost_of(rules,ty)>=obs.cost_of(rules,engineer)))
                || !brain.tracked.capture_purchase_due(now,target)
                || !brain.asset_ops.purchase_ready(target)
                || brain.tracked.tasks.pending_at(super::tasks::JobKind::Engineer,target)>0
                || brain.tracked.pending_captures(now,target).next().is_some()
                || super::orders::engineer_claimed(rules,obs,&brain.census,&brain.tracked,site)
                || brain.specialist_shuttles.values().any(|trip|trip.capture_prize(obs)==Some(target))
                || !super::asset_ops::capture_opportunity(brain,rules,obs,&site,&visible)
            {continue;}
            let producer=if regional{
                super::regional_production::engineer_producer_among(rules,obs,engineer,&site,&visible,&producers)
            }else{
                super::orders::engineer_recruitment_route(rules,obs,engineer,&site,&visible)
                    .then_some(current)
            };
            let Some(from)=producer.and_then(|id|obs.observed_object_cell(id))else{continue;};
            if !brain.safety.specialist_route(false,from,site.cell){continue;}
            // Stock on another island, in a repair IFV, or busy with an
            // unrelated capture is not an engineer for this operation.
            if brain.census.units.iter().any(|u|u.traits.engineer && u.controllable()
                && !u.in_service() && !brain.tracked.held(now,u.entity_id)
                && brain.tracked.tasks.get(u.entity_id).is_none()
                && !brain.specialist_shuttles.values().any(|trip|trip.has_passenger(u.entity_id))
                && obs.can_take_building(rules,u.entity_id,target)
                && super::safety::specialist_approach_safe(rules,obs,u.entity_id,target))
            {continue;}
            let risk=super::site_risk::engineer_route_risk(rules,obs,engineer,&visible,from,site.cell);
            let priority=super::asset_ops::capture_priority(rules,obs,&site,from,brain.census.refineries<2);
            let score=(brain.joint_ops.screened_prize()==Some(target),
                obs.is_hostile(target)&&super::asset_ops::strategic_enemy_capital(rules,ty)
                    &&brain.census.near_controllable_combat(site.cell,24),
                priority.saturating_sub(i32::from(risk)*300),std::cmp::Reverse(risk),
                std::cmp::Reverse(obs.cost_of(rules,engineer)),
                std::cmp::Reverse(target),std::cmp::Reverse(id));
            if best.as_ref().is_none_or(|(old,_,_,_)|score>*old) {
                best=Some((score,engineer,id,site));
            }
        }
    }
    best.map(|(_,ty,id,site)|(ty,id,site))
}

/// One spare opening survey engineer may be purchased for a map-file
/// asset, but no target-ID purchase claim or fire-protection is created
/// before real visibility. Existing capture/repair purchases remain first.
fn initial_map_engineer<'r>(
    brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,free:i32,
)->Option<(&'r ObjectType,InternedId)> {
    if obs.tick()>12_000 || brain.director.under_attack_now()
        || brain.director.recovering_income()
        || brain.census.refineries==0 || brain.census.harvesters==0
        || !brain.engineers.may_buy(obs.tick()) {return None;}
    let (field,idle)=capture_engineer_stock(brain,obs);
    if field>=2 || idle>0 {return None;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    build::all_class_types(rules,obs,ObjectCategory::Infantry)
        .filter(|(ty,_)|ty.engineer && obs.can_build(rules,ty,true)==CanBuild::Yes
            && obs.has_producer(rules,ty) && obs.cost_of(rules,ty)>0
            && free>=obs.cost_of(rules,ty).saturating_add(900))
        .filter(|(ty,_)|{
            let Some(from)=obs.current_producer(rules,ty)
                .and_then(|id|obs.observed_object_cell(id))
                .and_then(|at|super::census::rally_near(obs,at,&brain.census.home_cells))
                else{return false;};
            super::asset_ops::initial_public_post(rules,obs,from,ty.movement_zone,56,
                |_,post|brain.safety.specialist_route(false,from,post)
                    &&super::site_risk::prospective_ground_leg(rules,obs,ty,&visible,from,post)).is_some()
        }).min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id))
}

fn neutral_asset_engineer<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>, free: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    asset_engineer_choice(brain,rules,obs,free,false).map(|(ty,id,_)|(ty,id))
}

/// Field count includes a fresh product still awaiting its factory handoff;
/// it is stock, not yet a controllable actor. Passengers cannot serve a second
/// capture, and a tracked proposal may reserve a unit before native Capture.
fn capture_engineer_stock(brain:&AssistBrain,obs:&Observation<'_>)->(usize,usize) {
    let mut field=0;
    let mut free=0;
    for u in brain.census.units.iter().filter(|u|u.traits.engineer && !u.hand) {
        let id=u.entity_id;
        if obs.inside_transport(id).is_some() {continue;}
        field+=1;
        if !u.in_service() && brain.tracked.tasks.get(id).is_none()
            && !brain.specialist_shuttles.values().any(|trip|trip.has_passenger(id))
        {free+=1;}
    }
    (field,free)
}

/// A siege without any engineer can surround a capturable yard for minutes
/// while the ordinary tank/infantry ranking spends the entire wallet.
/// Use only currently visible, *legally capturable* enemy facilities and a
/// real nearby friendly force; a hidden yard never authorizes a purchase.
fn urgent_engineer<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>,
    free: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    if brain.director.recovering_income() || brain.director.under_attack_now()
        || brain.census.refineries == 0 || brain.census.harvesters == 0
    { return None; }
    let live = brain.census.units.iter().filter(|unit|
        unit.traits.engineer && !unit.in_service()).count();
    let target_count = if free >= 3_500 { 2 } else { 1 };
    if !brain.engineers.siege_retry_ready(obs.tick()){return None;}
    if live<target_count {
        if let Some((ty,id,_))=asset_engineer_choice(brain,rules,obs,free,false){
            return Some((ty,id));
        }
    }
    let bridges=super::orders::bridge_objectives(brain,rules,obs);
    if bridges.is_empty(){return None;}
    if brain.census.units.iter().any(|u|u.traits.engineer&&!u.hand&&!u.in_service()
        &&brain.tracked.tasks.get(u.entity_id).is_none()
        &&obs.inside_transport(u.entity_id).is_none()
        &&!brain.specialist_shuttles.values().any(|t|t.has_passenger(u.entity_id))
        &&(brain.census.factory_handoffs.contains_key(&u.entity_id)
            ||(u.controllable()&&bridges.iter().any(|(target,_,_)|
                obs.can_take_building(rules,u.entity_id,*target)
                &&super::safety::specialist_approach_safe(rules,obs,u.entity_id,*target))))){
        return None;
    }
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    build::class_types(rules,obs,ObjectCategory::Infantry)
        .filter(|(ty,_)|census::Traits::of(rules,ty).engineer)
        .filter(|(ty,_)|obs.cost_of(rules,ty)<=free)
        .filter(|(ty,_)|{
            let Some(from)=obs.current_producer(rules,ty)
                .and_then(|id|obs.observed_object_cell(id))
                .and_then(|at|super::census::rally_near(obs,at,&brain.census.home_cells))
                else{return false;};
            bridges.iter().any(|(id,cell,_)|
                super::orders::building_perimeter_reachable(rules,obs,ty.movement_zone,from,*id)
                &&super::site_risk::prospective_ground_leg(rules,obs,ty,&visible,from,*cell))
        }).min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id))
}

/// Engineers are the IFV repair weapon, not regular riflemen. An empty
/// Gunner chassis without a spare engineer must trigger recruitment before
/// the normal infantry composition can consume the wallet. This query uses
/// the actual IFVMode to avoid producing an unsupported mechanic in mods.
fn maintenance_engineer<'r>(
    brain: &AssistBrain, rules: &'r RuleSet,
    obs: &Observation<'_>, free: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    let engineers = brain.census.units.iter()
        .filter(|unit| unit.traits.engineer && !unit.in_service()).count();
    let tanks = brain.census.units.iter().filter(|unit|
        unit.traits.combat && obs.entity_type(rules, unit.entity_id)
            .is_some_and(|ty| ty.category == ObjectCategory::Vehicle && !ty.naval)).count();
    if engineers >= 2 || tanks < 4
        || brain.census.refineries == 0 || brain.census.harvesters == 0
        || !brain.census.units.iter().any(|unit| unit.slot == Slot::Vehicle
            && unit.traits.combat && unit.health_permille < 850)
        || brain.director.recovering_income() || brain.director.under_attack_now()
        || !brain.engineers.siege_retry_ready(obs.tick())
    { return None; }
    let exists_gunner = brain.census.units.iter().any(|unit| {
        unit.controllable() && !unit.in_service()
            && obs.entity_type(rules, unit.entity_id).is_some_and(|ty|
                ty.gunner && ty.passengers > 0)
    });
    if !exists_gunner || brain.census.units.iter().any(|unit|
        super::advanced::repair_ifv_loaded(rules, obs, &brain.census, unit.entity_id)) {
        return None;
    }
    build::class_types(rules, obs, ObjectCategory::Infantry)
        .filter(|(ty, _)| census::Traits::of(rules, ty).engineer)
        .filter(|(ty, _)| obs.cost_of(rules, ty) <= free
            && obs.can_build(rules,ty,true) == CanBuild::Yes && obs.has_producer(rules,ty))
        // A gunner IFV already filled with a GI is still convertible:
        // free_repair_ifv_seat will ask it to Unload once two engineers exist.
        .filter(|(engineer, _)| brain.census.units.iter().any(|unit|
            obs.entity_type(rules, unit.entity_id).is_some_and(|carrier|
                carrier.gunner && super::advanced::gunner_repairs(
                    rules, carrier, engineer.ifv_mode))))
        .min_by_key(|(ty,id)| (obs.cost_of(rules,ty), *id))
}

/// Only a prosperous army with a visible, distant capture objective asks
/// for one specialized carrier. Ordinary combat cannot be starved by a fleet
/// of empty transports; the shuttle state machine remains optional.
pub(super) fn naval_need(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool {
    if !brain.maritime.contacts.is_empty()||!brain.maritime.unexplained.is_empty()
        ||super::naval::has_landing_demand(brain,rules,obs){return true;}
    // Existing shipyards can contribute to a land siege even where tanks
    // have a connected route. No speculative new shipyard for this alone.
    if has_naval_factory(rules,obs)&&!super::naval::shore_support(brain,rules,obs).is_empty(){return true;}
    let enemies:Vec<_>=obs.visible_enemy_entities().collect();
    // A remote visible prize with no walking approach is a possible ferry
    // need, not proof the shipyard will fit or the water route exists.
    let ground:Vec<_>=brain.census.units.iter().filter(|u|u.controllable()
        && !u.in_service() && (u.traits.engineer || brain.census.main_available(u))
        && matches!(u.slot,census::Slot::Infantry|census::Slot::Vehicle)
        && !u.traits.aircraft).collect();
    if ground.is_empty() || !obs.has_zone_grid(){return false;}
    let coast=|cell:(u16,u16)|[0i32,4,8,12].into_iter().any(|r|
        [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)]
            .into_iter().any(|(dx,dy)|{
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(cell.0)+dx),
                    u16::try_from(i32::from(cell.1)+dy)) else{return false;};
                obs.known_water_cell(x,y)
            }));
    obs.capturable_buildings(rules).filter(|e|obs.is_cell_visible(e.cell.0,e.cell.1)
        && obs.object_type(rules,e.type_id).is_some_and(super::orders::strategic_public_asset))
        .any(|site|coast(site.cell) && ground.iter().all(|u|obs.object_type(rules,u.type_id).is_none_or(|ty|
                !super::orders::building_approachable(obs,ty.movement_zone,u.cell,site.cell))))
        || enemies.iter().filter(|e|obs.object_type(rules,e.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Building)).any(|site|coast(site.cell) && ground.iter().all(|u|obs.object_type(rules,u.type_id).is_none_or(|ty|
                !super::orders::building_approachable(obs,ty.movement_zone,u.cell,site.cell))))
}

/// A carrier is bought for a visible, feasible class of delivery. Land
/// transports need a long walk and a speed advantage; island targets need
/// amphibious or flying movement. The exact trip is selected after delivery.
fn expedition_carrier<'r>(
    brain:&mut AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    category:ProductionCategory,free:i32,
)->Option<(&'r ObjectType,InternedId)> {
    if brain.director.under_attack_now() || brain.director.recovering_income()
        || brain.mobilization.active(){return None;}
    let (class,naval,slot)=match category {
        ProductionCategory::Aircraft=>(ObjectCategory::Aircraft,false,0),
        ProductionCategory::Ship=>(ObjectCategory::Vehicle,true,1),
        ProductionCategory::Vehicle=>(ObjectCategory::Vehicle,false,2),
        _=>return None,
    };
    if obs.tick()<brain.ferry_buy_after[slot]{return None;}
    brain.ferry_buy_after[slot]=obs.tick().saturating_add(120);
    let reserve=super::economy::line_vehicle_floor(rules,obs).unwrap_or(700).max(600);
    let mut candidates:Vec<_>=build::class_types(rules,obs,class).filter(|(ty,_)|ty.naval==naval
        && crate::sim::production::category_for_object(ty)==category
        && super::orders::ferry_mode(rules,ty).is_some()
        && obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty)
        && obs.cost_of(rules,ty)>0 && obs.cost_of(rules,ty)<=free.saturating_sub(reserve)).collect();
    if candidates.is_empty(){return None;}
    let mut passengers:Vec<_>=brain.census.units.iter().filter(|u|
        u.controllable()&&!u.in_service()&&u.health_permille>=700
        && !u.traits.harvester&&!u.traits.yard_maker&&!u.traits.aircraft
        && !u.traits.irreplaceable&&!u.traits.carries&&!u.traits.suicide
        && (u.traits.engineer||brain.census.main_available(u)
            && !brain.census.mobile_aa.contains(&u.entity_id))
        && !brain.specialist_shuttles.values().any(|t|t.has_passenger(u.entity_id))
        && brain.tracked.tasks.get(u.entity_id).is_none()
        && !brain.joint_ops.reserves(u.entity_id)
        && !super::advance::siege_member(brain,obs.tick(),u.entity_id)
        && obs.inside_transport(u.entity_id).is_none()
        && obs.attack_target(u.entity_id).is_none()).collect();
    if passengers.is_empty(){return None;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let objectives=super::orders::ferry_probe_objectives(
        super::orders::ferry_objectives(brain,rules,obs,&visible),obs.tick()/120);
    if objectives.is_empty(){return None;}
    passengers.sort_by_key(|u|(!u.traits.engineer,u.entity_id));
    let n=passengers.len();
    passengers.rotate_left((obs.tick()/120) as usize%n);
    let idle:Vec<_>=brain.census.units.iter().filter(|u|u.controllable()
        && u.health_permille>=700 && !u.in_service()
        && !brain.specialist_shuttles.contains_key(&u.entity_id)
        && !brain.ferry_retry.contains_key(&u.entity_id)
        && obs.passengers(u.entity_id)==0
        && obs.object_type(rules,u.type_id).and_then(|ty|super::orders::ferry_mode(rules,ty)).is_some()
        ).collect();
    let mut best=None;
    let count=candidates.len();
    candidates.rotate_left((obs.tick()/120) as usize%count);
    let mut existing=std::collections::BTreeMap::<(u64,u64,bool),bool>::new();
    // Expensive route work is bounded across all candidate types/producers.
    // The rotating passenger/goal sample changes on the next review.
    let mut probes=0usize;
    'types:for (ty,id) in candidates{
        let mut producers=super::regional_production::options(brain,rules,obs,ty);
        let count=producers.len();
        if count>0{producers.rotate_left((obs.tick()/120) as usize%count);}
        for producer in producers{
            let Some(from)=obs.observed_object_cell(producer)else{continue;};
            let mut local_probes=0usize;
            'pairs:for u in passengers.iter().take(12){
                let Some(person)=obs.object_type(rules,u.type_id)else{continue;};
                if !person.size.is_finite()||(ty.size_limit>0.0&&person.size>ty.size_limit)
                    ||person.size.ceil().max(1.0)>f64::from(ty.passengers){continue;}
                for &(site,capture) in &objectives{
                    if !super::orders::ferry_passenger_for(brain,rules,obs,u,site,capture)
                        ||(capture&&brain.census.ferry_capture_prizes.contains(&site.entity_id))
                    {continue;}
                    if probes>=48{break 'types;}
                    if local_probes>=8{break 'pairs;}
                    probes+=1;local_probes+=1;
                    // Reuse the actual existing-carrier check for all
                    // prospective producers and carrier types this review.
                    let already=*existing.entry((u.entity_id,site.entity_id,capture))
                        .or_insert_with(||idle.iter().any(|carrier|
                            obs.can_enter_transport(rules,u.entity_id,carrier.entity_id)
                            &&super::orders::ferry_destination(brain,rules,obs,u.entity_id,
                                carrier.entity_id,carrier.cell,site,capture,&visible).is_some()));
                    if already{continue;}
                    let Some(eta)=super::orders::prospective_ferry_eta(rules,obs,ty,person,
                        from,u.cell,site,capture,&visible)else{continue;};
                    let mandatory=!super::orders::building_approachable(obs,person.movement_zone,u.cell,site.cell);
                    let score=(!mandatory,!capture,eta.saturating_add(i64::from(obs.cost_of(rules,ty))/10),
                        std::cmp::Reverse(ty.passengers),id,producer);
                    if best.is_none_or(|(old,_,_,_)|score<old){best=Some((score,ty,id,producer));}
                }
            }
        }
    }
    if let Some((_,ty,id,producer))=best{
        super::regional_production::hint(brain,obs.tick(),id,producer);
        return Some((ty,id));
    }
    None
}

fn naval_combat<'r>(brain:&mut AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,free:i32)
    ->Option<(&'r ObjectType,InternedId)> {
    super::naval::purchase(brain,rules,obs,free)
}


/// Fill one *currently empty* combat carrier by manufacturing a genuine
/// rules-compatible passenger, only after the economy can afford a luxury
/// combined platform. Do not buy a passenger while there is already a
/// suitable, free soldier who can board it. The carrier itself and the
/// soldier are found from actual ownership and current `CanBuild`; this also
/// discovers cross-faction combinations after acquiring another tech tree.
fn combo_passenger_purchase<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>, free: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    if brain.director.under_attack_now() || brain.director.recovering_income()
        || brain.census.refineries < 2 || brain.census.harvesters < 2
        || brain.census.fighters < 12 || free < 4_000
    { return None; }
    let available_defenders = brain.squads.squad(super::squads::Role::Defend)
        .map(|squad| &squad.members);
    let carrier = brain.census.units.iter()
        .filter(|u| u.controllable() && !u.in_service())
        .filter_map(|u| {
            let ty = obs.entity_type(rules, u.entity_id)?;
            ((ty.gunner || ty.open_topped) && ty.passengers > 0
                && obs.passengers(u.entity_id) < ty.passengers as usize
                && !ty.naval
                && brain.census.base_cell.is_some_and(|home|
                    super::squared_distance(home, u.cell) <= 24 * 24))
                .then_some((u, ty))
        })
        .find(|(carrier,ty)| !brain.census.units.iter().any(|soldier| {
            if !soldier.controllable() || soldier.in_service()
                || !available_defenders.is_some_and(|members|
                    members.contains(&soldier.entity_id))
                || soldier.slot != Slot::Infantry || !soldier.traits.combat
                || obs.inside_transport(soldier.entity_id).is_some()
                || super::squared_distance(soldier.cell, carrier.cell) > 24 * 24
                || !obs.can_enter_transport(rules, soldier.entity_id, carrier.entity_id)
            { return false; }
            obs.entity_type(rules, soldier.entity_id).is_some_and(|kind|
                super::combinations::passenger_value(rules,obs,ty,kind,carrier.cell) > 0)
        }))?;
    build::class_types(rules, obs, ObjectCategory::Infantry)
        .filter(|(ty,_)| super::orders::is_combat_unit(rules,ty)
            && !ty.engineer && !ty.agent && !ty.infiltrate
            && !ty.c4 && !ty.naval)
        .filter(|(ty,_)| obs.cost_of(rules,ty) <= free.saturating_sub(2_000))
        .filter_map(|(ty,id)| {
            let value=super::combinations::passenger_value(
                rules,obs,carrier.1,ty,carrier.0.cell);
            (value > 0).then_some((ty,id,value,obs.cost_of(rules,ty)))
        })
        .max_by_key(|(_,id,value,cost)| (
            value.saturating_mul(1_000) / i64::from((*cost).max(1)),
            *value, std::cmp::Reverse(*id),
        ))
        .map(|(ty,id,_,_)| (ty,id))
}

fn foreign_reinforcement<'r>(brain:&AssistBrain,rules:&'r RuleSet,
    obs:&Observation<'_>,category:ProductionCategory,free:i32)
    ->Option<(&'r ObjectType,InternedId)> {
    if !quality_safe(brain,rules,obs) || brain.census.available_fighters()<8
        || brain.census.refineries==0 || brain.census.harvesters==0 {return None;}
    let class=match category {
        ProductionCategory::Vehicle=>ObjectCategory::Vehicle,
        ProductionCategory::Infantry=>ObjectCategory::Infantry,
        _=>return None,
    };
    let foreign_yard=obs.own_entities().any(|e|obs.object_type(rules,e.type_id)
        .is_some_and(|ty|super::build::foreign_yard(rules,obs,ty)));
    if !foreign_yard{return None;}
    let (pool,aa)=boarding_air_stock(brain,rules,obs);
    if category==ProductionCategory::Vehicle && aa<air_stock_target(pool){return None;}
    let current=brain.census.units.iter().filter(|u|u.controllable()
        && u.traits.combat && u.health_permille>=500
        && obs.object_type(rules,u.type_id).is_some_and(|ty|ty.category==class && !ty.naval
            && super::build::foreign_unit(rules,obs,ty))).count();
    let desired=(pool/4).clamp(2,5);
    if current>=desired{return None;}
    let floor=super::economy::line_vehicle_floor(rules,obs).unwrap_or(700);
    build::class_types(rules,obs,class).filter(|(ty,id)|!ty.naval && !ty.spawned
        && !ty.resource_gatherer && ty.speed>0
        && super::build::foreign_unit(rules,obs,ty)
        && super::orders::is_combat_unit(rules,ty)
        && super::doctrine::may_produce(brain,rules,obs,ty)
        && brain.census.type_count(*id)<3
        && obs.cost_of(rules,ty)>0 && obs.cost_of(rules,ty)<=free
        && (category!=ProductionCategory::Infantry || free>=obs.cost_of(rules,ty)+floor))
        .filter_map(|(ty,id)|{
            let reach=siege_range(rules,ty);
            let output=fresh_ground(rules,ty);
            let air=fresh_aa(rules,ty);
            let control=super::tactics::mind_control_reach(rules,ty).unwrap_or(0);
            let quality=super::mobilization::line_quality(rules,ty);
            if output<8 && air<8 && reach<8 && control<=0{return None;}
            let score=i64::from(output.min(150))*3+i64::from(air.min(100))*2
                +i64::from(reach.min(24))*30+i64::from(control.min(16))*30
                +i64::from(quality.max(0).min(200));
            Some((score,std::cmp::Reverse(brain.census.type_count(id)),
                std::cmp::Reverse(obs.cost_of(rules,ty)),std::cmp::Reverse(id),ty,id))
        }).max_by_key(|(a,b,c,d,_,_)|(*a,*b,*c,*d)).map(|(_,_,_,_,ty,id)|(ty,id))
}

#[derive(Debug,Clone,Copy)]
struct CombatSample {
    ty:InternedId, xp:i32, hp:u16, engaged:bool,
}
#[derive(Debug,Default)]
struct CombatResult {
    exposure:u32, gains:u32, experience:u32, damage:u32, recent:u64,
}
#[derive(Debug,Default)]
pub(super) struct CombatFeedback {
    at:Option<u64>,
    previous:std::collections::BTreeMap<u64,CombatSample>,
    results:std::collections::BTreeMap<InternedId,CombatResult>,
    next_buy:[u64;2],
}

fn feedback_score(exposure:u32,gains:u32,experience:u32,damage:u32)->Option<u64> {
    // A lone lucky promotion is not a production doctrine. Use a bounded
    // average and discount samples that accompanied large health losses.
    if exposure<4 || gains<2 || experience<150 {return None;}
    Some(u64::from(experience.min(100_000))*1000
        / (u64::from(exposure)*100+u64::from(damage)*2+200))
}

impl CombatFeedback {
    pub(super) fn observe(&mut self,rules:&RuleSet,obs:&Observation<'_>,census:&Census) {
        let now=obs.tick();
        if self.at.is_some_and(|at|now.saturating_sub(at)<60){return;}
        let continuous=self.at.is_some_and(|at|now.saturating_sub(at)<=180);
        self.at=Some(now);
        if !continuous {self.previous.clear();}
        let visible:std::collections::BTreeSet<_>=obs.visible_enemy_entities()
            .map(|e|e.entity_id).collect();
        let mut current=std::collections::BTreeMap::new();
        for u in census.units.iter().filter(|u|u.traits.combat && u.controllable()
            && !u.in_service() && !u.traits.harvester && !u.traits.irreplaceable
            && !u.traits.suicide && !u.traits.carries && !u.traits.yard_maker) {
            let id=u.entity_id;
            let Some(ty)=obs.object_type(rules,u.type_id) else{continue;};
            if !ty.trainable || ty.gunner || ty.build_limit==1 || ty.build_limit == -1
                || !matches!(ty.category,ObjectCategory::Vehicle|ObjectCategory::Infantry)
                || ty.naval {continue;}
            let Some(xp)=obs.own_combat_experience(id) else{continue;};
            let engaged=obs.attack_target(id).is_some_and(|target|visible.contains(&target)
                && obs.engage(rules,id,target)==crate::sim::control::observation::Engage::Ready
                && obs.can_hurt(rules,id,target));
            let sample=CombatSample{ty:u.type_id,xp,hp:u.health_permille,engaged};
            if let Some(old)=self.previous.get(&id).filter(|s|s.ty==sample.ty) {
                if old.engaged || engaged {
                    let r=self.results.entry(sample.ty).or_default();
                    r.exposure=r.exposure.saturating_add(1);
                    let gain=sample.xp.saturating_sub(old.xp).clamp(0,1000) as u32;
                    if gain>0 && old.engaged {
                        r.gains=r.gains.saturating_add(1);
                        r.experience=r.experience.saturating_add(gain);
                    }
                    r.damage=r.damage.saturating_add(u32::from(old.hp.saturating_sub(sample.hp)));
                    r.recent=now;
                    // Rolling effective memory, bounded even in endless maps.
                    if r.exposure>96 {
                        r.exposure/=2;r.gains/=2;r.experience/=2;r.damage/=2;
                    }
                }
            }
            current.insert(id,sample);
        }
        // Observation::health returns only positive HP. A disappeared
        // actor is not a confirmed death (transport, transform or ownership
        // transfer may explain it). Do not keep an impossible <=0 branch.
        self.previous=current;
        self.results.retain(|_,r|now.saturating_sub(r.recent)<=5400);
    }

    fn score(&self,id:InternedId,now:u64)->Option<u64> {
        let r=self.results.get(&id)?;
        if now.saturating_sub(r.recent)>1800{return None;}
        feedback_score(r.exposure,r.gains,r.experience,r.damage)
    }
}

fn feedback_purchase<'r>(brain:&mut AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    category:ProductionCategory,free:i32)->Option<(&'r ObjectType,InternedId)> {
    let (class,slot)=match category {
        ProductionCategory::Infantry=>(ObjectCategory::Infantry,0),
        ProductionCategory::Vehicle=>(ObjectCategory::Vehicle,1),
        _=>return None,
    };
    let now=obs.tick();
    if now<brain.combat_feedback.next_buy[slot] || brain.director.under_attack_now()
        || brain.director.recovering_income() || brain.mobilization.active()
        || brain.census.available_fighters()<5 {return None;}
    let (hulls,aa)=boarding_air_stock(brain,rules,obs);
    if category==ProductionCategory::Vehicle && aa<air_stock_target(hulls){return None;}
    let pool=brain.census.units.iter().filter(|u|u.traits.combat && u.controllable()
        && obs.object_type(rules,u.type_id).is_some_and(|ty|ty.category==class && !ty.naval)).count();
    let pick=build::class_types(rules,obs,class).filter(|(ty,id)|
        ty.trainable && ty.build_limit!=1 && ty.build_limit != -1
        && !ty.gunner && !ty.naval && !ty.spawned && !ty.resource_gatherer
        && !ty.engineer && !ty.agent && ty.passengers==0
        && super::orders::is_combat_unit(rules,ty)
        && super::doctrine::may_produce(brain,rules,obs,ty)
        && obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty)
        && obs.cost_of(rules,ty)>0 && obs.cost_of(rules,ty)<=free
        && (pool<5 || brain.census.type_count(*id)*5<pool*3))
        .filter_map(|(ty,id)|{
            let score=brain.combat_feedback.score(id,now)?;
            (score>=100).then_some((score,std::cmp::Reverse(brain.census.type_count(id)),
                std::cmp::Reverse(obs.cost_of(rules,ty)),std::cmp::Reverse(id),ty,id))
        }).max_by_key(|(s,n,c,id,_,_)|(*s,*n,*c,*id));
    let (score,_,_,_,ty,id)=pick?;
    brain.combat_feedback.next_buy[slot]=now.saturating_add(450);
    log::info!("auto play: v66_feedback_purchase tick={now} type={} score={score}",ty.id);
    Some((ty,id))
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v66_feedback_needs_repeat_evidence_and_discounts_damage() {
    assert!(feedback_score(1,1,1000,0).is_none());
    assert!(feedback_score(10,2,800,0)>feedback_score(10,2,800,500));
    assert!(feedback_score(10,0,0,0).is_none());
}

/// What one idle line starts next.
fn product_for<'r>(
    brain: &mut AssistBrain,
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    budget: &Budget,
    category: ProductionCategory,
    infantry_short: bool,
    vehicle_floor: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    // The house's own choice first: `HouseClass::Suggest_New_Object
    // 0x004FBD80` is where the native team data reaches production, and a team
    // that asks for an engineer or a spy is answered here — no ranking over
    // combat weights can ask for those at all. It is unchecked (§ the reader),
    // so the wallet is this caller's guard.
    if category == ProductionCategory::Vehicle && brain.census.refineries>0
        && !brain.census.harvesters_served()
        && (brain.census.harvesters==0 || core_armour_floor(brain,rules,obs).is_none())
        && let Some(found) = build::harvester(rules,obs).filter(|(ty,_)|
            obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty)) {
        // The ordinary reserve is already deducted from this wallet.
        // Do not require a second tank's price on top of the miner price.
        let price = obs.cost_of(rules,found.0);
        if brain.census.harvesters == 0 || (!brain.director.under_attack_now() && budget.free >= price) {
            return Some(found);
        }
    }
    // A damaged tank force needs an actual repair IFV chassis, not just an
    // engineer that would board one if it happened to exist. Limit this to
    // *one* Gunner vehicle, and only when a spare engineer's native IFVMode
    // selects a negative-damage repair weapon under the current mod rules.
    if category == ProductionCategory::Vehicle
        && !brain.director.recovering_income()
        && !brain.director.under_attack_now()
        && brain.census.refineries > 0 && brain.census.harvesters >= 2
        && budget.free >= 3_500
        && brain.census.units.iter().filter(|unit| unit.traits.engineer
            && unit.controllable()).count() >= 1
        && brain.census.units.iter().filter(|unit| unit.traits.combat
            && obs.entity_type(rules, unit.entity_id).is_some_and(|ty|
                ty.category == ObjectCategory::Vehicle)).count() >= 4
        && (brain.census.units.iter().any(|unit| unit.health_permille < 850
                && unit.traits.combat
                && obs.entity_type(rules, unit.entity_id).is_some_and(|ty|
                    ty.category == ObjectCategory::Vehicle)) || budget.free >= 6_000)
        && brain.census.units.iter().filter(|unit|
            obs.entity_type(rules,unit.entity_id).is_some_and(|ty| ty.gunner)).count() < 2
        && !brain.census.units.iter().any(|unit|
            super::advanced::repair_ifv_loaded(rules, obs, &brain.census, unit.entity_id))
        && let Some(found) = build::class_types(rules, obs, ObjectCategory::Vehicle)
            .filter(|(ty, _)| ty.gunner && !ty.naval)
            .filter(|(carrier, _)| brain.census.units.iter().any(|unit|
                unit.traits.engineer && obs.entity_type(rules, unit.entity_id)
                    .is_some_and(|engineer| super::advanced::gunner_repairs(
                        rules, carrier, engineer.ifv_mode))))
            .min_by_key(|(ty,_)| (obs.cost_of(rules, ty), ty.id.clone()))
    {
        return Some(found);
    }
    if let Some(transport) = expedition_carrier(brain,rules,obs,category,budget.free) {
        return Some(transport);
    }
    // A revealed, defenseless civilian/abandoned yard or factory is a map
    // objective, not merely a by-product of generic infantry recruitment.
    // Ask before a native team suggestion consumes another barracks cycle.
    if category == ProductionCategory::Infantry
        && !brain.director.under_attack_now()
        && !brain.director.recovering_income()
        && let Some(engineer) = neutral_asset_engineer(brain, rules, obs, budget.free)
    {
        return Some(engineer);
    }
    // Reserve a real engineer for a visible, besieged capturable factory or
    // a repairable bridge. Native team preferences and generic infantry
    // composition cannot answer this specialist shortage.
    if category == ProductionCategory::Infantry
        && let Some(engineer) = urgent_engineer(brain, rules, obs, budget.free)
    {
        log::info!("auto play: specialist engineer requested for siege/bridge at {}", obs.tick());
        return Some(engineer);
    }
    if category == ProductionCategory::Infantry
        && let Some(engineer) = maintenance_engineer(brain, rules, obs, budget.free)
    {
        log::info!("auto play: reserve engineer ordered for repair IFV at {}", obs.tick());
        return Some(engineer);
    }
    // A scout-revealed safe derrick is a time-limited opportunity, not a
    // generic unit shortfall. Buy the *first* engineer before the native unit
    // suggestion, but never send a lone engineer into a known enemy base.
    if category == ProductionCategory::Infantry
        && !brain.director.recovering_income()
        && !brain.director.under_attack_now()
        && let Some(found) = early_oil_engineer(brain, rules, obs, budget.free)
    {
        return Some(found);
    }
    // An identified infiltration window should not be starved by the house's
    // native infantry suggestion: it can keep choosing riflemen every frame.
    // This is just the purchase, not permission to run through hostile fire.
    if category == ProductionCategory::Infantry
        && !brain.director.under_attack_now()
        && !brain.director.recovering_income()
        && let Some(found) = early_spy_infiltration(brain, rules, obs, budget.free)
    {
        return Some(found);
    }
    // This is not a fixed "Shock Trooper + IFV" recipe: for each actual
    // buildable infantry type evaluate IFVMode or OpenTransportWeapon on the
    // empty carrier and buy the best cost-adjusted, legal combat seat.
    if category == ProductionCategory::Infantry
        && let Some(found) = combo_passenger_purchase(brain, rules, obs, budget.free)
    {
        return Some(found);
    }
    if category == ProductionCategory::Aircraft
        && let Some(signature) = national_signature(brain, rules, obs,
            ObjectCategory::Aircraft, budget.free)
        && airship_due(brain, rules, obs, signature.0)
    {
        return Some(signature);
    }
    if category == ProductionCategory::Infantry
        && let Some(signature) = national_signature(brain, rules, obs,
            ObjectCategory::Infantry, budget.free)
    {
        return Some(signature);
    }
    if category == ProductionCategory::Vehicle && budget.free >= vehicle_floor
        && brain.census.harvesters_served()
        && let Some(signature) = national_signature(brain, rules, obs,
            ObjectCategory::Vehicle, budget.free)
    {
        return Some(signature);
    }
    // A control weapon has no ordinary DPS score. Give Yuri a small real
    // control corps *before* the native generic infantry/tank suggestion,
    // otherwise this capability may never reach the factory at all.
    if matches!(category, ProductionCategory::Infantry | ProductionCategory::Vehicle)
        && let Some(specialist) = mind_control_purchase(brain, rules, obs,
            if category == ProductionCategory::Vehicle {
                ObjectCategory::Vehicle
            } else { ObjectCategory::Infantry }, budget.free)
    {
        return Some(specialist);
    }
    if category==ProductionCategory::Ship {
        return naval_combat(brain,rules,obs,budget.free);
    }
    if let Some(found)=feedback_purchase(brain,rules,obs,category,budget.free) {
        return Some(found);
    }
    if let Some(found)=foreign_reinforcement(brain,rules,obs,category,budget.free) {
        log::debug!("auto play: v65_foreign_candidate tick={} type={}",obs.tick(),found.0.id);
        return Some(found);
    }
    if let Some(found) = chosen_product(brain, rules, obs, category, budget.free)
        && (category != ProductionCategory::Aircraft
            || airship_due(brain, rules, obs, found.0))
    {
        let traits = census::Traits::of(rules, found.0);
        if !(brain.director.protecting_base() || brain.director.recovering_income())
            || !(traits.engineer || traits.spy)
        {
            return Some(found);
        }
    }

    if category == ProductionCategory::Vehicle {
        // The war factory waits for the price of one line vehicle, not a heavy
        // one: below it there is nothing it could start, and above it the
        // barracks has stopped spending the wallet it is waiting for
        // (`fill_lines`).
        if budget.free < vehicle_floor {
            return None;
        }
        // A naval type is a `Vehicle` in the rules, so the war factory has to
        // ask for the land ones: a destroyer queued at the war factory is a
        // request the simulation refuses every frame.
        return fighter(
            brain,
            rules,
            obs,
            budget,
            ObjectCategory::Vehicle,
            Some(false),
            infantry_short,
        );
    }

    // A tool before an army: the buildings are taken with an engineer and a
    // spy, and neither is made by the army's own line — `fighter` ranks by
    // combat weight and asks `is_combat_unit`, which refuses an engineer
    // outright and refuses a spy for carrying no weapon. Correctly: neither is
    // what the fist is made of. So the want is stated here, in numbers.
    if category == ProductionCategory::Infantry
        && !brain.director.under_attack_now()
        && !brain.director.recovering_income()
        && let Some(found) = tool(rules, obs, &brain.census, budget.free, &brain.engineers,
            obs.tick() >= brain.next_spy_purchase,
            !brain.spy_sites.is_empty(), !brain.crate_sightings.is_empty())
    {
        return Some(found);
    }

    if budget.free < INFANTRY_MIN_CREDITS {
        return None;
    }
    match category {
        ProductionCategory::Infantry => fighter(
            brain,
            rules,
            obs,
            budget,
            ObjectCategory::Infantry,
            None,
            infantry_short,
        ),
        ProductionCategory::Aircraft => {
            // The aircraft line uses actual rules prices, not the tank's
            // 2,000-credit threshold. Harriers often cost more than the
            // ordinary 1,000-credit unit band but less than 2,000; the old
            // floor + fighter's generic ceiling made an airfield idle even
            // with enough cash to buy its plane.
            fighter(
                brain,
                rules,
                obs,
                budget,
                ObjectCategory::Aircraft,
                None,
                infantry_short,
            )
        }
        ProductionCategory::Ship => naval_combat(brain,rules,obs,budget.free),
        // The vehicle line answered above, and the two structure lines are
        // `build`'s.
        ProductionCategory::Vehicle
        | ProductionCategory::Building
        | ProductionCategory::Defense => None,
    }
}

/// Invest in an *already discovered and currently unguarded* income point.
/// Acquiring the unit is not an order to capture: `orders::captures` still
/// checks the entire approach and escort safety before risking its life.
fn early_oil_engineer<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>, credits: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    if brain.director.under_attack_now() || brain.director.recovering_income()
        || !brain.engineers.may_buy(obs.tick()) {
        return None;
    }
    let (field,free)=capture_engineer_stock(brain,obs);
    if field>=3 || free>0 {return None;}
    let engineer=build::class_types(rules,obs,ObjectCategory::Infantry)
        .filter(|(ty,_)|census::Traits::of(rules,ty).engineer)
        .filter(|(ty,_)|obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty)
            && obs.cost_of(rules,ty)<=credits)
        .min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id))?;
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let safe_oil=obs.capturable_buildings(rules).any(|target|
        obs.is_cell_visible(target.cell.0,target.cell.1)
        && obs.object_type(rules,target.type_id).is_some_and(|ty|ty.produce_cash_amount>0)
        && brain.tracked.capture_purchase_due(obs.tick(),target.entity_id)
        && brain.asset_ops.purchase_ready(target.entity_id)
        && brain.tracked.tasks.pending_at(super::tasks::JobKind::Engineer,target.entity_id)==0
        && super::asset_ops::capture_opportunity(brain,rules,obs,&target,&visible)
        && super::orders::engineer_recruitment_route(rules,obs,engineer.0,&target,&visible));
    safe_oil.then_some(engineer)
}

/// Buy one spy when scouting has found a *currently visible* infiltratable
/// building. Do not rely on the native infantry suggestion being absent: it
/// often continuously recommends basic infantry. A separate 900-frame clock
/// and a one-spy limit keep this from turning into an infiltration spam loop.
fn early_spy_infiltration<'r>(
    brain: &AssistBrain,
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    credits: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    if credits < 900 || brain.census.refineries == 0
        || brain.census.harvesters == 0
        || obs.tick() < brain.next_spy_purchase
        || brain.census.units.iter().any(|unit| unit.traits.spy)
    {
        return None;
    }
    // Spyable is not a licence to deploy a spy across an impassable sea.
    // A coastal land building remains a normal ground objective if the
    // producer exits and a real visible building entrance share a zone.
    // For fogged *remembered* sightings we only authorize production and
    // eventual scouting; no hidden entity is targeted or clicked here.
    let visible_sites:Vec<_>=obs.spyable_buildings(rules)
        .filter(|building|obs.is_cell_visible(building.cell.0,building.cell.1)
            &&obs.object_type(rules,building.type_id).is_some_and(|ty|
                super::orders::useful_spy_site(rules,obs,ty))
            &&!brain.spy_target_retry.contains_key(&building.entity_id))
        .collect();
    let remembered=brain.spy_sites.keys().any(|at|!obs.is_cell_visible(at.0,at.1));
    if visible_sites.is_empty()&&!remembered {return None;}
    let seen_guns:Vec<_>=obs.visible_enemy_entities().collect();
    build::class_types(rules, obs, ObjectCategory::Infantry)
        .filter(|(ty, _)| census::Traits::of(rules, ty).spy)
        .filter(|(ty, _)| obs.cost_of(rules, ty) <= credits)
        .filter(|(spy,_)| {
            let producers=super::regional_production::options(brain,rules,obs,spy);
            if producers.is_empty(){return false;}
            if remembered {return true;} // actual path/visibility evaluated by spy scout later
            if !obs.has_zone_grid(){return false;}
            let safe=super::site_risk::ProspectiveLegs::read(rules,obs,spy,&seen_guns);
            producers.iter().any(|producer|
                super::orders::building_perimeter(rules,obs,*producer).into_iter()
                    .filter(|from|safe.safe(*from,*from))
                    .any(|from|visible_sites.iter().any(|site|
                        super::orders::building_perimeter_reachable(rules,obs,
                            spy.movement_zone,from,site.entity_id))))
        })
        .min_by_key(|(ty, id)| (obs.cost_of(rules, ty), *id))
}

/// Buy a rule-driven country-exclusive unit instead of letting the generic
/// side AI choose the same line tank forever. The roster band is bounded, so
/// the signature unit never replaces all of the ordinary front line. Korean
/// aircraft receive the first opportunity, because an empty airfield has no
/// aircraft pool with which to satisfy a normal ratio.
fn national_signature<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>,
    category: ObjectCategory, credits: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    if brain.director.recovering_income() || brain.director.protecting_base()
        || brain.push_gate == "need-siege"
        || brain.census.refineries == 0 || brain.census.harvesters == 0
        || credits < 1_500 || obs.side_index() == Some(2)
    { return None; }
    let country = obs.country()?;
    let pool: usize = brain.census.tiers[slot_category(category).index()].iter().sum();
    let signatures = brain.census.units.iter()
        .filter(|unit| obs.object_type(rules, unit.type_id).is_some_and(|ty|
            ty.category == category && build::country_special(ty, &country)))
        .count();
    if !signature_due(category, pool, signatures) { return None; }
    build::class_types(rules, obs, category)
        .filter(|(ty,_)| category != ObjectCategory::Vehicle || !ty.naval)
        .filter(|(ty,_)| super::orders::is_combat_unit(rules, ty))
        .filter(|(ty,_)| build::country_special(ty, &country))
        .filter(|(ty,_)| super::doctrine::may_produce(brain,rules,obs,ty))
        .filter(|(ty,_)| obs.cost_of(rules, ty) <= credits)
        .min_by_key(|(ty,id)| (
            brain.census.type_count(*id),
            std::cmp::Reverse(obs.cost_of(rules,ty)), *id,
        ))
}

fn signature_due(category: ObjectCategory, pool: usize, signatures: usize) -> bool {
    if category == ObjectCategory::Aircraft {
        signatures.saturating_mul(2) <= pool
    } else {
        pool >= 4 && signatures.saturating_mul(5) < pool
    }
}

/// Mind-control is a strategic capability, not a damage-per-second role.
/// Keep at most roughly one control unit per eight fighters, and let normal
/// production resume while any existing controller can still do its work.
fn mind_control_purchase<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>,
    category: ObjectCategory, credits: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    if obs.side_index() != Some(2) || credits < 2_000
        || brain.census.fighters < 6
        || brain.director.recovering_income() || brain.director.protecting_base()
        || brain.census.refineries == 0 || brain.census.harvesters == 0
    { return None; }
    let existing = brain.census.units.iter().filter(|unit| {
        obs.object_type(rules, unit.type_id).is_some_and(|ty|
            crate::rules::capabilities::Capabilities::of(rules, ty)
                .has(crate::rules::capabilities::Tag::MindControl))
    }).count();
    if !control_specialist_due(brain.census.fighters, existing) { return None; }
    build::class_types(rules, obs, category)
        .filter(|(ty,_)| !ty.naval && super::orders::is_combat_unit(rules,ty))
        .filter(|(ty,_)| crate::rules::capabilities::Capabilities::of(rules, ty)
            .has(crate::rules::capabilities::Tag::MindControl))
        .filter(|(ty,_)| super::doctrine::may_produce(brain,rules,obs,ty))
        .filter(|(ty,_)| obs.cost_of(rules, ty) <= credits)
        .min_by_key(|(ty,id)| (brain.census.type_count(*id),
            obs.cost_of(rules,ty), *id))
}

fn control_specialist_due(fighters: usize, controllers: usize) -> bool {
    fighters >= 6 && controllers.saturating_mul(8) < fighters
}

/// The type the house's own choice has this factory make, when the house may
/// still build it and pay for it: `Suggest_New_Object 0x004FBD80`.
///
/// Two guards, both the caller's, because the native reader is unchecked: the
/// type must still be buildable (a choice can outlive its factory or its
/// prerequisite) and affordable. A harvester is skipped too — the harvester
/// count above is the economy's own owner, and the slot can still name one
/// after the count is met.
fn chosen_product<'r>(
    brain: &AssistBrain,
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    category: ProductionCategory,
    credits: i32,
) -> Option<(&'r ObjectType, InternedId)> {
    let object_category = match category {
        ProductionCategory::Infantry => ObjectCategory::Infantry,
        ProductionCategory::Vehicle | ProductionCategory::Ship => ObjectCategory::Vehicle,
        ProductionCategory::Aircraft => ObjectCategory::Aircraft,
        ProductionCategory::Building | ProductionCategory::Defense => return None,
    };
    let (ty, type_id) = obs.chosen_product(rules, object_category)?;
    if crate::sim::production::category_for_object(ty) != category
        || ty.resource_gatherer || !air_stock_allows(rules,obs,ty)
        || !super::doctrine::may_produce(brain,rules,obs,ty)
        || obs.can_build(rules, ty, true) != CanBuild::Yes
        || !obs.has_producer(rules, ty)
        || credits < obs.cost_of(rules, ty)
    {
        return None;
    }
    Some((ty, type_id))
}

/// Slow, unbound, armoured hover aircraft are strategic siege investments,
/// not airfield filler. A limited ratio to the **ground** army stops a rich
/// house producing nothing but airships while its tanks leave one by one.
/// Tactical identity is derived from rules properties rather than type names.
fn heavy_airship(ty: &ObjectType) -> bool {
    ty.category == ObjectCategory::Aircraft && ty.balloon_hover
        && !ty.airport_bound && ty.strength >= 500
}

fn airship_ratio_allows(ground_vehicles: usize, airships: usize) -> bool {
    ground_vehicles >= 6 && airships < (ground_vehicles / 8).max(1).min(3)
}

fn airship_due(
    brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    candidate: &ObjectType,
) -> bool {
    if !heavy_airship(candidate) { return true; }
    if brain.director.recovering_income() || brain.director.protecting_base()
        || brain.census.refineries < 2 || brain.census.harvesters < 2
    { return false; }
    let ground = brain.census.tiers[Slot::Vehicle.index()].iter().sum();
    let airships = brain.census.units.iter().filter(|unit| {
        obs.object_type(rules, unit.type_id).is_some_and(heavy_airship)
    }).count();
    airship_ratio_allows(ground, airships)
}

/// High-value adversaries are different problems, not one army-points number.
/// Use the live rules: an airship needs a projectile with AA capability, a
/// standoff tank needs a real ground weapon reaching it, and an armoured tank
/// needs positive verses against its armour. A Kirov, Prism or Apocalypse in
/// a mod with a new name retains its tactical properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ThreatClass { Airborne, Saboteur, Explosive, BombPlanter, Parasite, MindControl, Disabler, Standoff, HeavyArmour }

fn threat_class(rules: &RuleSet, ty: &ObjectType) -> Option<ThreatClass> {
    // Most retail bombers including the Kirov are VehicleTypes, not
    // AircraftTypes. Effective flight is a movement rule, not an array slot.
    if (ty.category == ObjectCategory::Aircraft || ty.balloon_hover || ty.jumpjet)
        && ty.strength >= 500 {
        return Some(ThreatClass::Airborne);
    }
    if ty.c4 {return Some(ThreatClass::Saboteur);}
    use super::doctrine::Duty;
    match super::doctrine::duty(rules,ty){
        Duty::BombPlanter=>return Some(ThreatClass::BombPlanter),
        Duty::Parasite=>return Some(ThreatClass::Parasite),
        _=>{}
    }
    if (0..if ty.gunner { 1 } else { ty.weapon_record_count() }).any(|slot|
        ty.weapon_at(slot).and_then(|name| rules.weapon(name))
            .is_some_and(|weapon| weapon.suicide))
        || (ty.explodes && ty.death_weapon.is_some()) {
        return Some(ThreatClass::Explosive);
    }
    if !ty.gunner && super::tactics::mind_control_reach(rules,ty).is_some() {
        return Some(ThreatClass::MindControl);
    }
    if ty.category!=ObjectCategory::Building && (0..if ty.gunner {1}else{ty.weapon_record_count()})
        .filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .any(|w|!w.never_use && w.warhead.as_deref().and_then(|name|rules.warhead(name))
            .is_some_and(|wh|wh.temporal || wh.is_locomotor))
    {return Some(ThreatClass::Disabler);}
    if super::tactics::anti_infantry_standoff(rules,ty) {
        return Some(ThreatClass::Standoff);
    }
    if ty.category != ObjectCategory::Vehicle { return None; }
    let reach = (0..if ty.gunner { 1 } else { ty.weapon_record_count() }).filter_map(|slot| {
        let weapon = ty.weapon_at(slot).and_then(|name| rules.weapon(name))?;
        (!weapon.never_use).then_some(super::advance::weapon_reach_cells(weapon))
    }).max().unwrap_or(0);
    if reach >= 7 { Some(ThreatClass::Standoff) }
    else if ty.strength >= 600 { Some(ThreatClass::HeavyArmour) }
    else { None }
}

fn counter_weapon_quality(
    rules: &RuleSet, candidate: &ObjectType, enemy: &ObjectType,
    kind: ThreatClass, weapon: &crate::rules::weapon_type::WeaponType,
) -> i32 {
    if weapon.never_use || weapon.damage <= 0 || weapon.suicide || weapon.spawner
        || weapon.area_fire { return 0; }
    use crate::rules::combat_capability::{UnitProfile, WeaponMatch, weapon_match};
    let air = UnitProfile::of(enemy).airborne_type;
    let WeaponMatch::Direct(fire) = weapon_match(rules,weapon,enemy,air)
        else { return 0; };
    let reach = super::siege_counter::max_range_cells(weapon);
    let hostile_reach = super::advance::weapon_range_cells(rules, enemy, false);
    let resistant=kind==ThreatClass::Standoff
        && super::tactics::anti_infantry_standoff(rules,enemy)
        && super::tactics::personnel_resistant(rules,enemy,candidate);
    if kind == ThreatClass::Standoff && !resistant && reach + 2 < hostile_reach { return 0; }
    let hazard=matches!(kind,ThreatClass::Explosive|ThreatClass::BombPlanter|ThreatClass::Parasite);
    let clearance=if matches!(kind,ThreatClass::Explosive|ThreatClass::BombPlanter){
        super::doctrine::blast_radius(rules,enemy)
    }else{hostile_reach};
    let hazard_bonus=if hazard{reach.saturating_sub(clearance).max(0).saturating_mul(12)}else{0};
    let parasite_penalty=if kind==ThreatClass::Parasite&&candidate.parasiteable
        &&!UnitProfile::of(candidate).airborne_type&&reach<=hostile_reach{2}else{1};
    if kind==ThreatClass::MindControl && !candidate.immune_to_psionics
        &&!UnitProfile::of(candidate).airborne_type
        &&reach<=super::tactics::mind_control_reach(rules,enemy).unwrap_or(0)+1
    { return 0; }
    if kind==ThreatClass::Disabler && reach+1<hostile_reach {return 0;}
    let output = fire.output90();
    // A token positive Verses is not a useful counter.
    if output < 8 { return 0; }
    output.saturating_add(reach.saturating_mul(4))
        .saturating_add(if resistant {60}else{0})
        .saturating_add(hazard_bonus)/parasite_penalty
}

fn counter_quality(rules: &RuleSet, candidate: &ObjectType,
    enemy: &ObjectType, kind: ThreatClass) -> i32 {
    // A newly bought Gunner is empty: alternate passenger modes are not
    // simultaneously available. Owned gunners use their actual active weapon.
    let count = if candidate.gunner { 1 } else { candidate.weapon_record_count() };
    (0..count).filter_map(|slot| candidate.weapon_at(slot).and_then(|name| rules.weapon(name)))
        .map(|weapon| counter_weapon_quality(rules, candidate, enemy, kind, weapon))
        .max().unwrap_or(0)
}

fn live_counter_quality(rules:&RuleSet,obs:&Observation<'_>,u:&census::Unit,
    enemy:&ObjectType,kind:ThreatClass)->i32 {
    let Some(ty)=obs.object_type(rules,u.type_id) else {return 0;};
    (0..ty.weapon_record_count())
        .filter_map(|slot|obs.observed_actor_weapon(rules,u.entity_id,slot))
        .map(|w|counter_weapon_quality(rules,ty,enemy,kind,w)).max().unwrap_or(0)
}

fn counter_fire_post(rules:&RuleSet,obs:&Observation<'_>,u:&census::Unit,
    at:(u16,u16),reach:i32,visible:&[crate::sim::control::observation::EnemyEntity])
    ->Option<(u16,u16)> {
    if u.traits.aircraft || reach<3 {return None;}
    let guns=super::safety::envelopes(rules,obs,u.entity_id,visible,true);
    let mut best=None;
    let r=(reach-1).min(24);
    for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r*2/3,r*2/3),
        (-r*2/3,r*2/3),(r*2/3,-r*2/3),(-r*2/3,-r*2/3)] {
        let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),
            u16::try_from(i32::from(at.1)+dy)) else{continue;};
        let post=(x,y);
        if !obs.is_cell_in_playfield(x,y) || !obs.is_ground_walkable(x,y)
            || !super::orders::reachable(rules,obs,u.entity_id,post)
            || !super::safety::safe_leg(&guns,u.cell,post,false) {continue;}
        let score=(super::advance::cell_distance(u.cell,post),post);
        if best.is_none_or(|old|score<old){best=Some(score);}
    }
    best.map(|(_,post)|post)
}

/// Existing local guns have first refusal on dangerous observed contacts.
/// Never borrow a healthy tank with no useful weapon to intercept a bomber.
pub(super) fn respond_to_threats(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    use crate::sim::control::{Goal,observation::Engage};
    use super::tracked::TrackedKind;
    let now=obs.tick();
    if now%5!=0 {return;}
    // Psychic response has a persistent owner in attempt_liberation.
    // Procurement still sees this class in local_threats.
    let threats:Vec<_>=local_threats(brain,rules,obs).into_iter()
        .filter(|(_,_,kind)|*kind!=ThreatClass::MindControl).collect();
    if threats.is_empty(){return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let units:Vec<_>=brain.census.units.iter().copied().filter(|u|
        brain.census.available(u) && u.health_permille>=600 && !u.traits.irreplaceable
        && !brain.joint_ops.reserves(u.entity_id)
        && !super::advance::siege_member(brain,now,u.entity_id)
        && !brain.census.factory_handoffs.contains_key(&u.entity_id)
        && !brain.tracked.held(now,u.entity_id)
        && !obs.out_of_ammo(u.entity_id)
        && !obs.is_deployed(u.entity_id)).collect();
    let mut assigned=std::collections::BTreeMap::<u64,usize>::new();
    for u in &units {
        if let Some(target)=obs.attack_target(u.entity_id) {
            if threats.iter().any(|(e,ty,kind)|e.entity_id==target
                && live_counter_quality(rules,obs,u,ty,*kind)>0
                && obs.engage(rules,u.entity_id,target)==Engage::Ready)
            {*assigned.entry(target).or_default()+=1;}
        }
    }
    let mut issued=0;
    for u in units.iter().cycle().skip((now/5) as usize%units.len().max(1)).take(units.len().min(96)) {
        if issued>=6 {break;}
        let id=u.entity_id;
        if out.ordered_this_frame(id) || brain.tracked.tasks.get(id).is_some()
            || brain.specialist_shuttles.contains_key(&id)
            || brain.specialist_shuttles.values().any(|t|t.has_passenger(id))
        {continue;}
        let old=obs.attack_target(id);
        // Preserve current self defence and already-working counter fire.
        if old.is_some_and(|target|visible.iter().any(|e|e.entity_id==target)
            && obs.engage(rules,id,target)==Engage::Ready
            && (obs.attack_target(target)==Some(id)
                || threats.iter().any(|(e,ty,kind)|e.entity_id==target
                    && live_counter_quality(rules,obs,u,ty,*kind)>0))) {continue;}
        let mut options:Vec<_>=threats.iter().filter_map(|(e,ty,kind)|{
            let distance=super::advance::cell_distance(u.cell,e.cell);
            let quality=live_counter_quality(rules,obs,u,ty,*kind);
            if quality==0 || distance>26 || !obs.can_hurt(rules,id,e.entity_id)
                || !super::orders::admits(rules,obs,id,&Goal::Attack{target:e.entity_id})
            {return None;}
            let cap=if *kind==ThreatClass::Airborne {if ty.strength>=1200 {6}else{3}} else {3};
            if assigned.get(&e.entity_id).copied().unwrap_or(0)>=cap {return None;}
            let ready=obs.engage(rules,id,e.entity_id)==Engage::Ready;
            let priority=match kind {ThreatClass::Airborne=>6,ThreatClass::MindControl=>5,
                ThreatClass::Disabler=>4,ThreatClass::Explosive|ThreatClass::BombPlanter=>6,
                ThreatClass::Parasite=>5,ThreatClass::Standoff=>2,_=>1};
            let others:Vec<_>=visible.iter().copied().filter(|v|v.entity_id!=e.entity_id).collect();
            // A supported exchange can stay in range of the chosen mobile
            // victim, but never enter another lethal fixed/controller box.
            if !super::safety::safe_leg(&super::safety::envelopes(rules,obs,id,&others,false),
                u.cell,u.cell,false) {return None;}
            let supported=units.iter().any(|v|v.entity_id!=id
                && super::advance::cell_distance(v.cell,u.cell)<=8
                && obs.can_hurt(rules,v.entity_id,e.entity_id)
                && live_counter_quality(rules,obs,v,ty,*kind)>0);
            let own_range=super::tactics::actual_threat_reach(rules,obs,id,e.entity_id);
            let immune=super::tactics::psychic_immune(rules,obs,id);
            let psychic=if immune {0}else{
                super::tactics::actor_control_reach(rules,obs,e.entity_id).unwrap_or(0)};
            let enemy_range=super::tactics::actual_threat_reach(rules,obs,e.entity_id,id).max(psychic);
            let hazard=matches!(*kind,ThreatClass::Explosive|ThreatClass::BombPlanter|ThreatClass::Parasite);
            let specialist=hazard||super::tactics::anti_infantry_standoff(rules,ty);
            let resistant=obs.object_type(rules,u.type_id).is_some_and(|ours|
                super::tactics::anti_infantry_standoff(rules,ty)
                && super::tactics::personnel_resistant(rules,ty,ours));
            let parasite_risk=if *kind==ThreatClass::Parasite{
                obs.parasite_reach_against(rules,e.entity_id,id)
            }else{0};
            let blast=if matches!(*kind,ThreatClass::Explosive|ThreatClass::BombPlanter){
                super::doctrine::blast_radius(rules,ty)
            }else{0};
            let safe_close=resistant||(*kind==ThreatClass::Parasite
                &&parasite_risk==0&&enemy_range==0);
            // Don't send a counter to an explosive unit's current cell.
            // Shoot from an already legal range or choose a real firing post.
            // A nearby suicide body may already be committed; do not
            // prohibit emergency ready fire on it, which could be the only defense.
            let goal=if ready {
                if psychic>0 && distance<=psychic+1 {return None;}
                Goal::Attack{target:e.entity_id}
            }else if specialist && !safe_close {
                let danger=enemy_range.max(parasite_risk).max(blast);
                if distance>24||own_range<=danger+1{return None;}
                let post=counter_fire_post(rules,obs,u,e.cell,own_range,&visible)?;
                if super::advance::cell_distance(post,e.cell)<=danger{return None;}
                Goal::Move{cell:post}
            }else if distance<=18 && (safe_close || own_range>enemy_range+1)
                && super::orders::reachable(rules,obs,id,e.cell)
                && super::safety::safe_leg(&super::safety::envelopes(rules,obs,id,&others,true),
                    u.cell,e.cell,false) {
                Goal::Attack{target:e.entity_id}
            }else {return None;};
            if *kind!=ThreatClass::Airborne && !safe_close && !supported && own_range<=enemy_range+1
                && obs.attack_target(e.entity_id)!=Some(id) {return None;}
            let priority=if specialist {priority.max(5)}else{priority};
            Some((!ready,std::cmp::Reverse(priority),distance,std::cmp::Reverse(quality),e.entity_id,e.cell,goal))
        }).collect();
        options.sort_unstable_by_key(|(ready,priority,distance,quality,target,cell,_)|
            (*ready,*priority,*distance,*quality,*target,*cell));
        for (_,_,_,_,target,cell,goal) in options {
            let (kind,target_id,post)=match goal {
                Goal::Move{cell}=>(TrackedKind::Move,None,cell),
                _=>(TrackedKind::Engage,Some(target),cell),
            };
            if matches!(goal,Goal::Attack{..}) && old==Some(target) {break;}
            if matches!(goal,Goal::Move{cell} if obs.destination(id)==Some(cell)) {break;}
            if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                kind,target_id,Some(post),goal) {
                *assigned.entry(target).or_default()+=1;
                issued+=1;
                log::debug!("auto play: v60_threat_response tick={now} actor={id} target={target}");
                break;
            }
        }
    }
}

fn local_threats<'r>(brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>)
    -> Vec<(crate::sim::control::observation::EnemyEntity, &'r ObjectType, ThreatClass)>
{
    // Current visibility, not the coordinates of a stale census sighting.
    obs.visible_enemy_entities().filter(|enemy| {
        brain.census.base_cell.is_some_and(|base|
            super::advance::cell_distance(enemy.cell,base) <= 44)
        || brain.census.yard_cells.iter().chain(brain.census.refinery_cells.iter())
            .any(|home|super::advance::cell_distance(enemy.cell,*home)<=36)
        || brain.census.near_controllable_combat(enemy.cell,16)
        || brain.push_target.is_some_and(|(_,_,front)|
            super::advance::cell_distance(enemy.cell,front) <= 20)
    }).filter_map(|enemy| {
        let ty=obs.entity_type(rules,enemy.entity_id)?;
        // A powered-down controller cannot acquire victims right now;
        // the asset clearance owner still handles its prospective risk.
        if ty.category==ObjectCategory::Building
            &&!obs.visible_enemy_building_operational(rules,enemy.entity_id){return None;}
        let kind = if ty.gunner {
            match super::doctrine::actor_duty(rules,obs,enemy.entity_id) {
                Some(super::doctrine::Duty::Disposable)=>Some(ThreatClass::Explosive),
                Some(super::doctrine::Duty::BombPlanter)=>Some(ThreatClass::BombPlanter),
                Some(super::doctrine::Duty::Parasite)=>Some(ThreatClass::Parasite),
                Some(super::doctrine::Duty::Controller) => Some(ThreatClass::MindControl),
                _ => threat_class(rules,ty),
            }
        } else { threat_class(rules,ty) }?;
        if kind == ThreatClass::Airborne && ty.jumpjet && obs.is_deployed(enemy.entity_id) {
            return None;
        }
        Some((enemy,ty,kind))
    }).collect()
}

pub(super) fn local_air_emergency(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,free:i32)->bool {
    let airborne:Vec<_>=local_threats(brain,rules,obs).into_iter()
        .filter(|(_,_,kind)|*kind==ThreatClass::Airborne).collect();
    !airborne.is_empty() && [ProductionCategory::Vehicle,ProductionCategory::Infantry,ProductionCategory::Aircraft]
        .into_iter().any(|category|!brain.census.line(category).busy()
            && counter_on_line(brain,rules,obs,category,free,&airborne).is_some())
}

fn emergency_counter<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>,
    candidates: &[(&'r ObjectType, InternedId, i32)],
) -> Option<(&'r ObjectType, InternedId)> {
    if candidates.is_empty() { return None; }
    let threats = local_threats(brain,rules,obs);
    counter_for_threats(brain,rules,obs,candidates,&threats)
}

fn counter_for_threats<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>,
    candidates: &[(&'r ObjectType, InternedId, i32)],
    threats: &[(crate::sim::control::observation::EnemyEntity, &'r ObjectType, ThreatClass)],
) -> Option<(&'r ObjectType, InternedId)> {
    if candidates.is_empty() || threats.is_empty() { return None; }
    // Cover the most urgent unsatisfied class, not the most urgent object
    // forever. A covered demolition truck must not hide an uncovered Kirov.
    let priority = |kind: ThreatClass| match kind {
        ThreatClass::Airborne=>7,ThreatClass::Explosive|ThreatClass::BombPlanter=>6,
        ThreatClass::MindControl|ThreatClass::Parasite=>5,ThreatClass::Disabler=>4,
        ThreatClass::Saboteur => 3, ThreatClass::Standoff => 2, ThreatClass::HeavyArmour => 1,
    };
    let mut ranked = threats.iter().collect::<Vec<_>>();
    ranked.sort_by_key(|(target, ty, kind)| (
        std::cmp::Reverse(if super::tactics::anti_infantry_standoff(rules,ty) {
            priority(*kind).max(5)
        }else{priority(*kind)}),
        brain.census.base_cell.map_or(i32::MAX, |home|
            super::advance::cell_distance(target.cell, home)),
        std::cmp::Reverse(ty.strength), target.entity_id));
    let mut considered = Vec::new();
    for &(target, enemy, kind) in ranked {
        // Same type in the same local fight shares its counter budget.
        if considered.iter().any(|(id, cell)| *id == target.type_id
            && super::advance::cell_distance(*cell, target.cell) <= 24) { continue; }
        if considered.len() >= 6 { break; }
        considered.push((target.type_id, target.cell));
        let attackers = threats.iter().filter(|(other,ty,k)| *k == kind
            && ty.id == enemy.id && super::advance::cell_distance(other.cell,target.cell) <= 24).count();
        let needed = if kind == ThreatClass::Airborne {
            // Heavy bombers require more than two token AA weapons. This is
            // a bounded stock target, not a claim that those guns guarantee a kill.
            attackers.saturating_mul(if enemy.strength >= 1_200 { 3 } else { 2 }).clamp(2,8)
        } else { attackers.saturating_mul(2).clamp(2, 6) };
        let protected = brain.census.units.iter().filter(|unit|
            unit.traits.combat && unit.controllable() && !unit.in_service()
            && unit.points>0 && unit.health_permille>=500
            && !unit.traits.harvester && !unit.traits.yard_maker
            && !brain.census.factory_handoffs.contains_key(&unit.entity_id)
            && !brain.crate_claims.contains_key(&unit.entity_id)
            && !brain.tracked.held(obs.tick(),unit.entity_id)
            && obs.inside_transport(unit.entity_id).is_none()
            && !obs.own_repair_service(rules,unit.entity_id)
            && super::advance::cell_distance(unit.cell,target.cell)<=32
            && (obs.engage(rules,unit.entity_id,target.entity_id)
                    ==crate::sim::control::observation::Engage::Ready
                || obs.object_type(rules,unit.type_id).is_some_and(|ty|
                    ty.jumpjet || ty.balloon_hover || ty.category==ObjectCategory::Aircraft
                    || super::orders::reachable(rules,obs,unit.entity_id,target.cell))))
            .filter(|unit| {
                let quality=live_counter_quality(rules,obs,unit,enemy,kind);
                quality>0 && obs.can_contribute_attack(rules,unit.entity_id,target.entity_id)
                    && (kind!=ThreatClass::MindControl
                        || (obs.engage(rules,unit.entity_id,target.entity_id)
                                ==crate::sim::control::observation::Engage::Ready
                            && obs.attack_target(unit.entity_id)==Some(target.entity_id))
                        || brain.tracked.tasks.get(unit.entity_id).is_some_and(|job|
                            job.kind==super::tasks::JobKind::Counter&&job.target==Some(target.entity_id)
                            &&obs.tick().saturating_sub(job.last_progress)<240
                            &&obs.destination(unit.entity_id)==job.cell))
            }).take(needed).count();
        let producing=[ProductionCategory::Vehicle,ProductionCategory::Infantry,ProductionCategory::Aircraft]
            .into_iter().filter(|category|brain.census.line(*category).product
                .and_then(|id|obs.object_type(rules,id)).is_some_and(|ty|
                    counter_quality(rules,ty,enemy,kind)>0
                    && obs.current_producer(rules,ty).and_then(|id|obs.observed_object_cell(id))
                        .is_some_and(|cell|super::advance::cell_distance(cell,target.cell)<=32)))
            .count();
        if protected.saturating_add(producing) >= needed { continue; }
        let chosen = candidates.iter().copied().filter_map(|(ty,id,cost)| {
            let quality = counter_quality(rules,ty,enemy,kind);
            (quality > 0 && cost > 0).then_some((quality,ty,id,cost))
        }).max_by_key(|(quality,ty,id,cost)| (
            i64::from(*quality) * 1_000 / i64::from(*cost), *quality, ty.strength,
            std::cmp::Reverse(*id)))
            .map(|(_,ty,id,_)| (ty,id));
        if chosen.is_some() { return chosen; }
    }
    None
}

/// Bring visible local threats ahead of native team suggestions. Keep the
/// ordinary specialist quotas and the shared budget; no omniscient roster.
fn local_counter_purchase<'r>(brain: &AssistBrain, rules: &'r RuleSet,
    obs: &Observation<'_>, category: ProductionCategory, free: i32)
    -> Option<(&'r ObjectType, InternedId)>
{
    if free <= 0 || !matches!(category, ProductionCategory::Infantry | ProductionCategory::Vehicle
        | ProductionCategory::Aircraft) || brain.census.enemies.is_empty() { return None; }
    let threats = local_threats(brain,rules,obs);
    counter_on_line(brain,rules,obs,category,free,&threats)
}

fn counter_on_line<'r>(brain: &AssistBrain, rules: &'r RuleSet,
    obs: &Observation<'_>, category: ProductionCategory, free: i32,
    threats: &[(crate::sim::control::observation::EnemyEntity, &'r ObjectType, ThreatClass)],
) -> Option<(&'r ObjectType, InternedId)> {
    if free <= 0 || threats.is_empty() { return None; }
    let class = category.object_category();
    let candidates: Vec<_> = build::all_class_types(rules,obs,class)
        .filter(|(ty,_)| !ty.naval && super::orders::is_combat_unit(rules,ty)
            && super::doctrine::may_produce(brain,rules,obs,ty)
            && obs.can_build(rules,ty,true) == CanBuild::Yes && obs.has_producer(rules,ty)
            && air_stock_allows(rules,obs,ty)
            && (class != ObjectCategory::Aircraft || airship_due(brain,rules,obs,ty)))
        .filter_map(|(ty,id)| {
            let cost = obs.cost_of(rules,ty);
            (cost > 0 && cost <= free).then_some((ty,id,cost))
        }).collect();
    counter_for_threats(brain,rules,obs,&candidates,threats)
}

/// Persistent capability stock, not an additional factory or task owner.
/// Rule-derived quality uses the actual empty/loaded gunner slot, never all
/// hypothetical passenger weapons. Ground fire must actually hurt at least
/// one standard ground armour; air fire must hurt medium/heavy armour.
fn ground_hull(rules: &RuleSet, ty: &ObjectType) -> bool {
    ty.category == ObjectCategory::Vehicle && !ty.naval && !ty.balloon_hover
        && !ty.jumpjet && ty.movement_zone != crate::rules::locomotor_type::MovementZone::Fly
        && !ty.resource_gatherer && !ty.spawned && ty.speed > 0
        && super::orders::is_combat_unit(rules,ty)
        && super::doctrine::duty(rules,ty) == super::doctrine::Duty::Line
}

fn weapon_output(rules: &RuleSet, weapon: &crate::rules::weapon_type::WeaponType,
    air: bool, armours: &[&str]) -> i32 {
    use crate::rules::combat_capability::{WeaponMatch, weapon_match_armor};
    armours.iter().filter_map(|name| {
        match weapon_match_armor(rules,weapon,crate::rules::armor::armor_index(name),air,false) {
            WeaponMatch::Direct(fire) => Some(fire.output90()),
            _ => None,
        }
    }).max().unwrap_or(0)
}

pub(super) fn aa_output(rules: &RuleSet, weapon: &crate::rules::weapon_type::WeaponType) -> i32 {
    weapon_output(rules,weapon,true,&["light","medium","heavy"])
}

pub(super) fn fresh_aa(rules: &RuleSet, ty: &ObjectType) -> i32 {
    (0..if ty.gunner { 1 } else { ty.weapon_record_count() })
        .filter_map(|slot| rules.weapon(ty.weapon_at(slot)?))
        .map(|w| aa_output(rules,w)).max().unwrap_or(0)
}

fn live_aa(rules: &RuleSet, obs: &Observation<'_>, unit: &census::Unit) -> i32 {
    let Some(ty) = obs.object_type(rules,unit.type_id) else { return 0; };
    if ty.gunner { obs.active_gunner_weapon(rules,unit.entity_id).map_or(0,|w|aa_output(rules,w)) }
    else { fresh_aa(rules,ty) }
}

fn air_stock_target(hulls: usize) -> usize {
    match hulls { 0..=1 => 0, 2..=3 => 1, n => (2+(n-4)/5).min(6) }
}

fn mobile_aa_ready(rules:&RuleSet,obs:&Observation<'_>,u:&census::Unit)->bool {
    u.controllable() && !u.in_service() && u.health_permille>=500
        && !obs.own_repair_service(rules,u.entity_id)
        && obs.object_type(rules,u.type_id).is_some_and(|ty|ground_hull(rules,ty))
        && live_aa(rules,obs,u)>=8
}

pub(super) fn ground_stock(brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>) -> (usize,usize) {
    let hulls = brain.census.units.iter().filter(|u| !u.hand && u.health_permille > 0
        && obs.object_type(rules,u.type_id).is_some_and(|ty|ground_hull(rules,ty))).count();
    let aa = brain.census.units.iter().filter(|u|mobile_aa_ready(rules,obs,u)).count();
    (hulls,aa)
}

/// Pending conversions have not changed the real weapon yet, but their
/// promised seats must not be counted as spare AA when assigning another
/// passenger. Keep the real observation separate for diagnostics.
pub(super) fn boarding_air_stock(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->(usize,usize) {
    let (hulls,aa)=ground_stock(brain,rules,obs);
    let pending=brain.census.units.iter().filter(|u| {
        let id=u.entity_id;
        let Some(ty)=obs.object_type(rules,u.type_id) else {return false;};
        if !ty.gunner || !mobile_aa_ready(rules,obs,u) {return false;}
        if brain.repair_ifv_pending.get(&id).is_some_and(|until|obs.tick()<*until)
            ||brain.specialist_shuttles.contains_key(&id){return true;}
        brain.tracked.pending_enterers(obs.tick(),id).any(|passenger|
            obs.owns_object(passenger) && obs.inside_transport(passenger)!=Some(id)
            && obs.entity_type(rules,passenger).is_none_or(|kind|
                usize::try_from(kind.ifv_mode).ok().and_then(|slot|ty.weapon_at(slot))
                    .and_then(|name|rules.weapon(name)).is_none_or(|gun|aa_output(rules,gun)<8)))
    }).count();
    (hulls,aa.saturating_sub(pending))
}

fn aa_conversion_preserves_floor(hulls:usize,aa:usize,already_reserved:bool)->bool {
    if already_reserved { aa>=air_stock_target(hulls) }
    else { aa>air_stock_target(hulls) }
}

pub(super) fn repair_carrier_allowed(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,unit:&census::Unit,(hulls,aa):(usize,usize))->bool {
    live_aa(rules,obs,unit)<8 || aa_conversion_preserves_floor(hulls,aa,
        brain.repair_ifv_pending.get(&unit.entity_id).is_some_and(|until|obs.tick()<*until))
}

/// Do not consume the existing mobile AA floor by boarding a non-AA passenger.
/// Callers can still use a spare chassis, or a currently non-AA mode, normally.
pub(super) fn preserve_air_carrier(rules: &RuleSet,
    obs: &Observation<'_>, unit: &census::Unit, (hulls,aa): (usize,usize)) -> bool {
    if live_aa(rules,obs,unit) < 8 { return false; }
    !aa_conversion_preserves_floor(hulls,aa,false)
}

pub(super) fn siege_range(rules: &RuleSet, ty: &ObjectType) -> i32 {
    if ty.gunner { return 0; }
    (0..ty.weapon_record_count()).filter_map(|slot| {
        let gun = rules.weapon(ty.weapon_at(slot)?)?;
        if gun.never_use || gun.suicide || gun.minimum_range_leptons >= gun.range_leptons
            || !rules.weapon_projectile(gun).is_some_and(|p|p.ag) { return None; }
        let direct=gun.damage>0 && gun.warhead.as_deref().and_then(|name|rules.warhead(name))
            .is_some_and(|head|!head.mind_control && !head.is_locomotor && !head.ivan_bomb
                && !head.parasite && ["steel","concrete","wood"].into_iter().any(|armor|{
                    let interaction=head.interaction(crate::rules::armor::armor_index(armor));
                    let mult=f64::from_bits(interaction.multiplier().bits());
                    interaction.can_fire() && mult.is_finite() && mult>0.0
                        && f64::from(gun.damage)*mult*f64::from(gun.burst.max(1))*90.0
                            / f64::from(gun.rof.max(15))>=8.0
                }));
        let missile = gun.spawner && ty.spawns.as_deref()
            .and_then(|name|rules.missile_spawn.family_of(name)).is_some_and(|family| {
                let rocket = rules.missile_spawn.params(family);
                rocket.damage > 0 && rules.warhead(&rocket.warhead).is_some_and(|head|
                    ["steel","concrete"].into_iter().any(|name| {
                        let interaction = head.interaction(crate::rules::armor::armor_index(name));
                        interaction.can_fire() && f64::from_bits(interaction.multiplier().bits()) > 0.0
                    }))
            });
        (direct || missile).then_some(super::siege_counter::max_range_cells(gun))
    }).max().unwrap_or(0)
}

/// Ground artillery stock is not naval or airborne fire support.
pub(super) fn ground_siege_type(rules:&RuleSet,ty:&ObjectType)->bool {
    ty.category==ObjectCategory::Vehicle && !ty.naval && !ty.jumpjet
        && !ty.balloon_hover && !ty.spawned && !ty.resource_gatherer
        && ty.speed>0 && ty.movement_zone!=crate::rules::locomotor_type::MovementZone::Fly
        && siege_range(rules,ty)>=8
}

pub(super) fn has_ground_siege(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool {
    brain.census.units.iter().any(|u|brain.census.available(u)&&u.health_permille>=500
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|ground_siege_type(rules,ty)))
}

/// Buy the first useful standoff answer ahead of optional replenishment,
/// only after essential recovery and with a real ground screen. This is
/// a purchase from the existing free wallet, not a new savings promise.
fn obstruction_siege<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,free:i32)
    ->Option<(&'r ObjectType,InternedId)> {
    if brain.director.emergency_spending(obs)||brain.director.under_attack_now()
        ||brain.director.recovering_income()||brain.director.recovering_under_fire()
        ||obs.power_blackout_active()||brain.census.refineries==0||brain.census.harvesters==0
        ||healthy_ground_hulls(brain,rules,obs)<2
        ||brain.census.available_ground_fighters(rules,obs)<4
        ||has_ground_siege(brain,rules,obs){return None;}
    let (enemy,reach)=super::siege_counter::local_obstruction(brain,rules,obs)?;
    let target=obs.object_type(rules,enemy.type_id)?;
    build::all_class_types(rules,obs,ObjectCategory::Vehicle)
        .filter(|(ty,id)|ground_siege_type(rules,ty)
            &&super::siege_counter::valid_ground_reach(rules,ty,target)>reach.saturating_add(1)
            &&obs.can_build(rules,ty,true)==CanBuild::Yes&&obs.has_producer(rules,ty)
            &&!obs.in_production(rules,*id)&&super::doctrine::may_produce(brain,rules,obs,ty)
            &&obs.cost_of(rules,ty)>0&&obs.cost_of(rules,ty)<=free)
        .max_by_key(|(ty,id)|(super::siege_counter::valid_ground_reach(rules,ty,target),
            std::cmp::Reverse(obs.cost_of(rules,ty)),std::cmp::Reverse(*id)))
}

fn fresh_ground(rules: &RuleSet, ty: &ObjectType) -> i32 {
    (0..if ty.gunner { 1 } else { ty.weapon_record_count() })
        .filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .map(|w|weapon_output(rules,w,false,&["none","flak","light","medium","heavy","steel"]))
        .max().unwrap_or(0)
}

fn dominant_due(pool: usize, held: usize) -> bool {
    pool >= TYPE_SHARE_MIN_POOL && held.saturating_mul(100) >= pool.saturating_mul(TYPE_SHARE_PERCENT)
}

pub(super) fn healthy_ground_hulls(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->usize {
    brain.census.units.iter().filter(|u| brain.census.available(u) && u.health_permille>=700
        && !u.traits.irreplaceable
        && obs.object_type(rules,u.type_id).is_some_and(|ty|ground_hull(rules,ty))).count()
}

fn quality_safe(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool {
    !brain.mobilization.active() && !brain.director.emergency_spending(obs)
        && !brain.director.under_attack_now() && !brain.director.recovering_income()
        && !obs.power_blackout_active() && brain.census.refineries>0 && brain.census.yards>0
        && brain.census.harvesters>0 && healthy_ground_hulls(brain,rules,obs)>=4
        && brain.census.available_fighters()>=6
}

fn quality_candidate(rules:&RuleSet,ty:&ObjectType,cost:i32,floor:i32,baseline:i32)->Option<(bool,i32)> {
    if ty.gunner || cost<=0 || ty.category!=ObjectCategory::Vehicle
        || ty.naval || ty.jumpjet || ty.balloon_hover || ty.spawned || ty.resource_gatherer
        || ty.speed<=0 {return None;}
    let reach=siege_range(rules,ty);
    if reach>=8 {return Some((true,reach*12+fresh_ground(rules,ty).min(150)));}
    if !ground_hull(rules,ty) {return None;}
    let direct=super::mobilization::line_quality(rules,ty);
    // Do not buy a costly chassis merely for its price band. Demand a real
    // anti-armour improvement over the current cheap native options.
    if cost>=floor.saturating_mul(5)/4 && direct>=baseline.max(12).saturating_mul(5)/4 {
        return Some((false,direct.saturating_add(ty.strength/8)));
    }
    None
}

/// The advanced-vehicle budget must not turn a healthy tank screen into
/// an artillery-heavy force. Keep the first siege gun exempt; later guns
/// need real usable line hulls, not wounded/limbo/transported units.
fn siege_screen_sufficient(screen:usize,guns:usize)->bool {
    guns==0 || screen>=guns.saturating_mul(2)
}

fn siege_screen_stock(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->(usize,usize) {
    let mut screen=0;
    let mut guns=0;
    for u in brain.census.units.iter().filter(|u|!u.hand && u.health_permille>=500) {
        let Some(ty)=obs.object_type(rules,u.type_id) else{continue;};
        if ty.category!=ObjectCategory::Vehicle || ty.naval || ty.jumpjet
            || ty.balloon_hover || ty.spawned || ty.resource_gatherer {continue;}
        if ground_siege_type(rules,ty) {guns+=1;}
        else if ground_hull(rules,ty) && fresh_ground(rules,ty)>0
            && brain.census.available(u) {screen+=1;}
    }
    (screen,guns)
}

fn assault_mass_goal(hulls:usize,free:i32,price:i32)->usize{
    if hulls<4||price<=0||free<price.saturating_mul(2){return 0;}
    if hulls>=12&&free>=price.saturating_mul(6){20}else{10}
}

fn assault_mass_score(rules:&RuleSet,ty:&ObjectType)->Option<i64>{
    if ty.gunner||ty.naval||ty.jumpjet||ty.balloon_hover||ty.spawned
        ||ty.resource_gatherer||ty.speed<=0||ty.category!=ObjectCategory::Vehicle
        ||ty.movement_zone==crate::rules::locomotor_type::MovementZone::Fly
        ||super::doctrine::duty(rules,ty)!=super::doctrine::Duty::Line{return None;}
    let output=|armours:&[&str]|(0..ty.weapon_record_count())
        .filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .map(|gun|weapon_output(rules,gun,false,armours)).max().unwrap_or(0);
    let structure=output(&["steel","concrete","wood"]);
    let armour=output(&["heavy","medium"]);
    let soft=output(&["none","flak","plate"]);
    if structure<20||armour<12||soft<4{return None;}
    let reach=siege_range(rules,ty);
    // Strong standoff or unusually durable, broad-purpose direct armour.
    // Excludes a costly but unarmed/one-target gimmick.
    if reach<8&&ty.strength<600{return None;}
    Some(i64::from(structure.min(400))*3+i64::from(armour.min(400))*2
        +i64::from(soft.min(250))+i64::from(reach.max(0))*24
        +i64::from(ty.strength.max(0).min(1600))/8)
}

/// A funded, already fielded ground force can convert surplus into a
/// coherent powerful group. Continue operating existing units while buying.
/// No quota at all if tech/cash/screen/AA/recovery makes it inappropriate.
fn mass_assault<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,free:i32)
    ->Option<(&'r ObjectType,InternedId,usize,usize)>{
    if !quality_safe(brain,rules,obs)||brain.director.recovering_under_fire()
        ||super::composition::local_air_emergency(brain,rules,obs,free){return None;}
    let (hulls,aa)=boarding_air_stock(brain,rules,obs);
    let (screen,guns)=siege_screen_stock(brain,rules,obs);
    let legal:Vec<_>=build::all_class_types(rules,obs,ObjectCategory::Vehicle)
        .filter(|(ty,id)|!ty.naval&&obs.can_build(rules,ty,true)==CanBuild::Yes
            &&obs.has_producer(rules,ty)&&super::doctrine::may_produce(brain,rules,obs,ty)
            &&!obs.intent_on_cooldown(&Intent::QueueProduction{type_id:*id}))
        .collect();
    let obstruction=super::siege_counter::local_obstruction(brain,rules,obs);
    let (ty,id,price,_,held)=legal.iter().filter_map(|&(ty,id)|{
        let score=assault_mass_score(rules,ty)?;
        if let Some((enemy,reach))=obstruction{
            if super::tactics::actor_control_reach(rules,obs,enemy.entity_id).is_some()
                &&!ty.immune_to_psionics
                &&obs.object_type(rules,enemy.type_id).is_some_and(|target|
                    super::siege_counter::valid_ground_reach(rules,ty,target)<=reach.saturating_add(1)){
                return None;
            }
        }
        let price=obs.cost_of(rules,ty);
        let held=brain.census.type_count(id);
        if price<=0||price>free{return None;}
        Some((ty,id,price,score,held))
    }).max_by_key(|(_,id,price,score,held)|
        ((*held).min(4),*score,std::cmp::Reverse(*price),std::cmp::Reverse(*id)))?;
    let goal=assault_mass_goal(hulls,free,price);
    if goal==0||held>=goal{return None;}
    // A minimum mobile screen grows slowly with standoff mass rather than
    // two ordinary tanks for every single gun (which starved the main guns).
    if ground_siege_type(rules,ty)&&screen<2+guns/5{return None;}
    let aa_goal=air_stock_target(hulls);
    if aa<aa_goal{
        let candidate=legal.iter().filter_map(|&(aa_ty,aa_id)|{
            let price=obs.cost_of(rules,aa_ty);
            let output=fresh_aa(rules,aa_ty);
            (ground_hull(rules,aa_ty)&&output>=8&&price>0&&price<=free)
                .then_some((aa_ty,aa_id,i64::from(output)*1000/i64::from(price.max(1))))
        }).max_by_key(|(_,id,quality)|(*quality,std::cmp::Reverse(*id)));
        if let Some((aa_ty,aa_id,_))=candidate{return Some((aa_ty,aa_id,aa,aa_goal));}
        // No legal affordable mobile AA right now: do not impose a
        // permanent production lock on tech-less campaign forces.
        if legal.iter().any(|(aa_ty,_)|ground_hull(rules,aa_ty)&&fresh_aa(rules,aa_ty)>=8){return None;}
    }
    Some((ty,id,held,goal))
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap012_mass_goal_requires_funds_and_fielded_screen(){
    assert_eq!(assault_mass_goal(3,100000,1000),0);
    assert_eq!(assault_mass_goal(12,1999,1000),0);
    assert_eq!(assault_mass_goal(4,2000,1000),10);
    assert_eq!(assault_mass_goal(12,6000,1000),20);
    assert_eq!(assault_mass_goal(50,10000,0),0);
}

fn quality_due(pool:usize,held:usize,siege:bool)->bool {
    // Four useful hulls can support the first gun. Mature forces aim for
    // roughly a third standoff and a third upgraded line combat, not only
    // cheap hulls. These are floors, not hard caps on a useful type.
    pool>=4 && if siege {held < (pool+2)/3} else {pool>=6 && held < (pool+2)/3}
}

fn quality_vehicle<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,floor:i32,budget:&Budget)
    ->Option<(&'r ObjectType,InternedId,&'static str)> {
    if !quality_safe(brain,rules,obs) {
        if !brain.director.emergency_spending(obs) && !brain.director.under_attack_now()
            && !brain.director.recovering_income() && !obs.power_blackout_active()
            && brain.census.refineries>0 && brain.census.harvesters>0
            && brain.census.available_fighters()>=4
            && healthy_ground_hulls(brain,rules,obs)>=2
            && (super::siege_counter::focus(brain,rules,obs).is_some()
                || obs.visible_enemy_entities().any(|e|
                    obs.object_type(rules,e.type_id).is_some_and(|ty|
                        ty.category==ObjectCategory::Building)
                    && brain.census.units.iter().any(|u|brain.census.available(u)
                        && super::advance::cell_distance(u.cell,e.cell)<=30)))
            && !has_ground_siege(brain,rules,obs)
        {
            return build::all_class_types(rules,obs,ObjectCategory::Vehicle)
                .filter(|(ty,id)|ground_siege_type(rules,ty) && obs.can_build(rules,ty,true)==CanBuild::Yes
                    && obs.has_producer(rules,ty) && !obs.in_production(rules,*id)
                    && obs.cost_of(rules,ty)>0 && obs.cost_of(rules,ty)<=budget.free)
                .max_by_key(|(ty,id)|(siege_range(rules,ty),std::cmp::Reverse(obs.cost_of(rules,ty)),
                    std::cmp::Reverse(*id))).map(|(ty,id)|(ty,id,"first-siege"));
        }
        return None;
    }
    let (pool,aa)=boarding_air_stock(brain,rules,obs);
    // Never trade away the existing defensive screen for the technology bank.
    // If a faction cannot build mobile AA, the quality path is not blocked.
    let legal:Vec<_>=build::all_class_types(rules,obs,ObjectCategory::Vehicle)
        .filter(|(ty,_)|(ground_hull(rules,ty)||siege_range(rules,ty)>=8)
            && obs.can_build(rules,ty,true)==CanBuild::Yes
            && obs.has_producer(rules,ty) && super::doctrine::may_produce(brain,rules,obs,ty))
        .map(|(ty,id)|(ty,id,obs.cost_of(rules,ty))).collect();
    if aa<air_stock_target(pool) && legal.iter().any(|(ty,_,_)|fresh_aa(rules,ty)>=8) {return None;}
    let baseline=legal.iter().filter(|(_,_,cost)|*cost<=floor.saturating_mul(5)/4)
        .map(|(ty,_,_)|super::mobilization::line_quality(rules,ty)).max().unwrap_or(0);
    let class=|ty:&ObjectType|quality_candidate(rules,ty,obs.cost_of(rules,ty),floor,baseline);
    let mut siege_count=0;let mut upgraded_count=0;
    for u in brain.census.units.iter().filter(|u|!u.hand && u.health_permille>=500) {
        if let Some((siege,_))=obs.object_type(rules,u.type_id).and_then(&class) {
            if siege {siege_count+=1;}else{upgraded_count+=1;}
        }
    }
    let (screen,guns)=siege_screen_stock(brain,rules,obs);
    let can_replace_screen=legal.iter().any(|(ty,_,_)|
        ground_hull(rules,ty) && fresh_ground(rules,ty)>0 && siege_range(rules,ty)<8);
    let wanted=legal.into_iter().filter_map(|(ty,id,cost)| {
        let (siege,score)=class(ty)?;
        if siege && can_replace_screen && !siege_screen_sufficient(screen,guns) {return None;}
        if obs.in_production(rules,id) || !(budget.free>=cost
            || budget.income.is_some_and(|rate|rate>0
                && i64::from(cost)-i64::from(budget.free)<=i64::from(rate))) {return None;}
        let cohort_due=siege && brain.campaign.preparation()
            .is_some_and(|p|siege_count<p.guns_wanted);
        if !cohort_due && !quality_due(pool,if siege {siege_count}else{upgraded_count},siege) {return None;}
        // Preserve the target of a live bank. Otherwise field a first gun,
        // then prefer real range/firepower and rotate within equivalent roles.
        let priority=(brain.quality_bank.active(obs.tick())==Some(id),cohort_due || siege && siege_count==0,
            if siege {pool.saturating_sub(siege_count*3)}else{pool.saturating_sub(upgraded_count*3)},
            score, std::cmp::Reverse(brain.census.type_count(id)), std::cmp::Reverse(cost),std::cmp::Reverse(id));
        Some((priority,ty,id,if siege {"standoff"}else{"upgraded-line"}))
    }).max_by_key(|(priority,_,_,_)|*priority)?;
    Some((wanted.1,wanted.2,wanted.3))
}

/// Previous frame's bank, revalidated before optional yard spending. Emergency
/// actions may always spend the real wallet; the new shared ledger rechecks it.
pub(super) fn prior_quality_reserve(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->i32 {
    let Some(id)=brain.quality_bank.active(obs.tick()) else {return 0;};
    let Some(ty)=obs.object_type(rules,id) else {return 0;};
    if !quality_safe(brain,rules,obs) || brain.census.line(ProductionCategory::Vehicle).busy()
        || obs.can_build(rules,ty,true)!=CanBuild::Yes || !obs.has_producer(rules,ty) {return 0;}
    if siege_range(rules,ty)>=8 {
        let (screen,guns)=siege_screen_stock(brain,rules,obs);
        if !siege_screen_sufficient(screen,guns)
            && build::all_class_types(rules,obs,ObjectCategory::Vehicle).any(|(kind,_)|
                ground_hull(rules,kind) && fresh_ground(rules,kind)>0 && siege_range(rules,kind)<8
                    && obs.can_build(rules,kind,true)==CanBuild::Yes && obs.has_producer(rules,kind)
                    && super::doctrine::may_produce(brain,rules,obs,kind)) {return 0;}
    }
    obs.cost_of(rules,ty).max(0)
}

/// Start one affordable capability purchase. If no legal useful alternative
/// exists, the established selector continues; never save indefinitely for
/// a nonexistent IFV, artillery unit or research prerequisite.
fn reserve_vehicle<'r>(brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>, free: i32)
    -> Option<(&'r ObjectType,InternedId,&'static str)> {
    if free <= 0 || brain.census.yards == 0 || brain.census.refineries == 0
        || brain.census.harvesters == 0 || brain.director.recovering_income() { return None; }
    let (pool,aa) = boarding_air_stock(brain,rules,obs);
    if pool < 2 { return None; }
    let options: Vec<_> = build::all_class_types(rules,obs,ObjectCategory::Vehicle)
        .filter(|(ty,_)|(ground_hull(rules,ty) || siege_range(rules,ty)>=8)
            && ty.category==ObjectCategory::Vehicle && !ty.naval
            && !ty.jumpjet && !ty.balloon_hover && !ty.spawned
            && !ty.resource_gatherer && ty.speed>0 && obs.can_build(rules,ty,true)==CanBuild::Yes
            && obs.has_producer(rules,ty) && super::doctrine::may_produce(brain,rules,obs,ty))
        .filter_map(|(ty,id)| {
            let cost=obs.cost_of(rules,ty);
            (cost>0 && cost<=free).then_some((ty,id,cost))
        }).collect();
    if aa < air_stock_target(pool) {
        if let Some((ty,id,_)) = options.iter().copied().filter(|(ty,_,_)|fresh_aa(rules,ty)>=8)
            .max_by_key(|(ty,id,cost)|(i64::from(fresh_aa(rules,ty))*1_000/i64::from(*cost),
                std::cmp::Reverse(brain.census.type_count(*id)),std::cmp::Reverse(*id))) {
            return Some((ty,id,"air-reserve"));
        }
    }
    // Keep a real long-range gun in a developed ground army, if it is
    // already legal and affordable. Do not force a tech lab or a saving lock.
    if pool >= 6 && !has_ground_siege(brain,rules,obs)
    {
        if let Some((ty,id,_)) = options.iter().copied().filter(|(ty,_,_)|siege_range(rules,ty)>=8)
            .max_by_key(|(ty,id,cost)|(siege_range(rules,ty),std::cmp::Reverse(*cost),std::cmp::Reverse(*id))) {
            return Some((ty,id,"standoff-reserve"));
        }
    }
    // A damaged vehicle force needs a spare mechanic chassis, not the last
    // existing AA vehicle converted into a repair truck. Limit speculative
    // stock to one compatible spare and retain the actual engineer-mode check.
    if pool >= 4 && !brain.mobilization.active()
        && brain.census.units.iter().any(|u|u.slot==Slot::Vehicle && u.traits.combat && u.health_permille<850)
        && !brain.census.units.iter().any(|u|super::advanced::repair_ifv_loaded(rules,obs,&brain.census,u.entity_id))
        && !brain.repair_ifv_pending.iter().any(|(id,until)|obs.tick()<*until && obs.owns_object(*id))
        && !brain.census.units.iter().any(|u|u.controllable() && !u.in_service()
            && obs.object_type(rules,u.type_id).is_some_and(|ty|ty.gunner && ty.passengers>0)
            && !preserve_air_carrier(rules,obs,u,(pool,aa)))
    {
        // Buy only if the compatible engineer is also legal and affordable
        // after the chassis; a single shared wallet is used by the caller.
        if let Some((ty,id,_)) = options.iter().copied().filter(|(ty,_,cost)|ty.gunner && ty.passengers>0
            && build::class_types(rules,obs,ObjectCategory::Infantry).any(|(eng,_)|
                census::Traits::of(rules,eng).engineer && super::advanced::gunner_repairs(rules,ty,eng.ifv_mode)
                    && obs.can_build(rules,eng,true)==CanBuild::Yes && obs.has_producer(rules,eng)
                    && obs.cost_of(rules,eng)<=free.saturating_sub(*cost)))
            .min_by_key(|(_,id,cost)|(*cost,*id)) {
            return Some((ty,id,"repair-chassis"));
        }
    }
    // Unlike the former gap-only cap, allow a meaningful different weapon
    // even when the current visible enemy has no corresponding shortfall.
    // Keep AA and artillery minorities and skip cheap disposable specialists.
    if pool >= TYPE_SHARE_MIN_POOL && brain.census.by_type.iter().any(|(id,held)|
        dominant_due(pool,*held) && obs.object_type(rules,*id).is_some_and(|ty|ground_hull(rules,ty)))
    {
        if let Some((ty,id,_)) = options.iter().copied().filter(|(ty,id,_)| {
            let held=brain.census.type_count(*id);
            !dominant_due(pool,held) && held.saturating_mul(4)<pool
                && (fresh_ground(rules,ty)>=8 || siege_range(rules,ty)>=8 || fresh_aa(rules,ty)>=8)
                && (fresh_aa(rules,ty)<8 || aa.saturating_mul(3)<pool)
                && (siege_range(rules,ty)<8 || held.saturating_mul(5)<pool)
        }).min_by_key(|(ty,id,cost)|(brain.census.type_count(*id),
            std::cmp::Reverse(i64::from(fresh_ground(rules,ty).max(fresh_aa(rules,ty)))*1_000/i64::from(*cost)),*cost,*id)) {
            return Some((ty,id,"diversity"));
        }
    }
    None
}

/// The fighting type of `category` the line should start next.
///
/// The gap closes first: a type is what it brings to a job the army cannot
/// already answer. Only when nothing is short does the price band decide, and
/// then the type the house holds fewest of — so a mixed army forms instead of
/// one type forever.
fn fighter<'r>(
    brain: &mut AssistBrain,
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    budget: &Budget,
    category: ObjectCategory,
    naval: Option<bool>,
    infantry_short: bool,
) -> Option<(&'r ObjectType, InternedId)> {
    let can_field_advanced = matches!(category, ObjectCategory::Vehicle | ObjectCategory::Infantry)
        && brain.census.refineries >= 1
        && brain.census.harvesters >= 1
        && brain.census.fighters >= 10
        && (budget.free >= 6_000
            || (brain.census.refineries >= 2 && budget.free >= 3_000))
        && !brain.director.recovering_income()
        && !brain.director.protecting_base();
    let ceiling = if category == ObjectCategory::Aircraft || can_field_advanced
        || (category==ObjectCategory::Vehicle && naval==Some(false) && quality_safe(brain,rules,obs)) {
        budget.free
    } else {
        unit_ceiling(budget.free)
    };
    let emergency = brain.director.emergency_spending(obs);
    let affordable: Vec<(&ObjectType, InternedId, i32)> = build::class_types(rules, obs, category)
        .filter(|(ty, _)| naval.is_none_or(|wanted| ty.naval == wanted))
        .filter(|(ty, _)| super::orders::is_combat_unit(rules, ty))
        .filter(|(ty, _)| obs.can_build(rules, ty, true) == CanBuild::Yes && obs.has_producer(rules, ty))
        .filter(|(ty, _)| super::doctrine::may_produce(brain,rules,obs,ty))
        .filter(|(ty, _)| air_stock_allows(rules,obs,ty))
        .filter(|(ty,_)|category!=ObjectCategory::Aircraft||!ty.airport_bound
            ||emergency||obs.type_id(&ty.id).is_some_and(|id|
                brain.safety.air_type_purchase_due(id,obs.tick())))
        .filter(|(ty, _)| category != ObjectCategory::Aircraft
            || airship_due(brain, rules, obs, ty))
        .filter_map(|(ty, type_id)| {
            let cost = obs.cost_of(rules, ty);
            (cost <= ceiling).then_some((ty, type_id, cost))
        })
        .filter(|(ty, _, _)| !emergency || (obs.has_producer(rules, ty)
            && !matches!(super::doctrine::duty(rules, ty),
                super::doctrine::Duty::BombPlanter | super::doctrine::Duty::Disposable)))
        .collect();
    // Hard threats demand a matching weapon, not simply more army points.
    // This runs before the normal price/role scorer but yields once two real
    // counter-capable units exist per visible high-threat attacker.
    if brain.director.under_attack_now()
        && let Some((ty,id)) = emergency_counter(brain, rules, obs, &affordable) {
        return Some((ty,id));
    }
    if category == ObjectCategory::Vehicle && naval == Some(false)
        && brain.mobilization.floor().is_some()
    {
        if let Some(line) = super::mobilization::vehicle(rules, obs, budget.free) { return Some(line); }
        if !brain.director.under_attack_now() { return None; }
    }
    if affordable.is_empty() { return None; }

    // Specific anti-battery procurement has one owner in fill_lines.
    // Do not reopen an uncapped siege-only purchase path here.

    // A campaign which has already secured income converts surplus into
    // endgame strength. This reads the live rule-derived role weights and the
    // current legal production choices: a mod's best siege/armour unit may
    // have a completely different type name, weapon and cost band.
    if category == ObjectCategory::Vehicle && brain.campaign.prefer_quality()
        && can_field_advanced
    {
        let pool: usize = brain.census.tiers[slot_category(category).index()].iter().sum();
        let line_price = super::economy::line_vehicle_floor(rules, obs)
            .unwrap_or(COMBAT_MIN_CREDITS).max(1);
        let heavy: Vec<(&ObjectType, InternedId, i32)> = affordable.iter().copied()
            .filter(|(_,_,cost)| *cost >= line_price.saturating_mul(3) / 2)
            .collect();
        let heavy_held: usize = brain.census.by_type.iter().filter_map(|(id,count)| {
            obs.object_type(rules, *id).filter(|ty| {
                ty.category == ObjectCategory::Vehicle
                    && obs.cost_of(rules, ty) >= line_price.saturating_mul(3) / 2
            }).map(|_| *count)
        }).sum();
        if !heavy.is_empty() && pool >= 6 && heavy_held.saturating_mul(5) < pool.saturating_mul(2) {
            let scored: Vec<_> = {
                let roles = brain.roles(rules);
                heavy.iter().copied().map(|(ty,id,cost)| {
                    let weight = roles.weights(&ty.id);
                    // Structure-busting and stand-off fire matter for the
                    // final assault; armoured duels and AA remain valuable.
                    let score = 0.45 * weight.get(Role::AntiStructure)
                        + 0.4 * weight.get(Role::Artillery)
                        + 0.25 * weight.get(Role::AntiVehicle)
                        + 0.10 * weight.get(Role::AntiAir);
                    (ty,id,cost,score)
                }).collect()
            };
            if let Some((ty,id,_,_)) = scored.into_iter()
                .filter(|(_,_,_,score)| *score > 0.0)
                .max_by(|a,b| a.3.total_cmp(&b.3)
                    .then_with(|| brain.census.type_count(b.1).cmp(&brain.census.type_count(a.1)))
                    .then_with(|| b.2.cmp(&a.2)))
            { return Some((ty,id)); }
        }
    }

    // Reserve a bounded share for unlocked advanced weapons. Without this,
    // the shortfall scorer's preference for cheaper answers can buy line
    // tanks forever even after a tech lab unlocks Prism/Mirage/Apocalypse.
    // Keep the quota small: expensive units cannot erase the line army.
    if can_field_advanced {
        let slot = slot_category(category).index();
        let pool: usize = brain.census.tiers[slot].iter().sum();
        let advanced = brain.census.tiers[slot][2];
        if advanced_due(pool, advanced) {
            if let Some((ty, id, _)) = affordable.iter().copied()
                .filter(|(_, _, cost)| price_tier(*cost) == 2)
                .min_by_key(|(_, id, cost)| (brain.census.type_count(*id), -cost, *id))
            {
                return Some((ty, id));
            }
        }
    }

    // The infantry floor outranks the ranking: below the share, the barracks
    // buys the cheapest soldier it can pay for and the line keeps firing.
    if category == ObjectCategory::Infantry && infantry_short {
        return affordable
            .iter()
            .copied()
            .min_by_key(|(_, _, cost)| *cost)
            .map(|(ty, type_id, _)| (ty, type_id));
    }

    let need = brain.census.shortfall();
    let tiers = brain.census.tiers;
    if let Some(need) = need {
        // The table is borrowed for the scoring pass only: the fallback below
        // reads the ledger, and one `&mut brain` cannot be both.
        // How many of each candidate the house already holds, read before the
        // role table is borrowed: `brain.roles` takes `&mut brain`, and the
        // ledger is one of its fields.
        let held: Vec<i32> = affordable
            .iter()
            .map(|(_, type_id, _)| {
                i32::try_from(brain.census.type_count(*type_id)).unwrap_or(i32::MAX)
            })
            .collect();
        let mut best: Option<(f64, i32, i32, &ObjectType, InternedId)> = None;
        // Whether each candidate closes any gap at all: read with the role
        // table, and kept for the cap below, which runs after the borrow.
        let mut closes: Vec<bool> = vec![false; affordable.len()];
        {
            let roles = brain.roles(rules);
            for (index, (ty, type_id, cost)) in affordable.iter().copied().enumerate() {
                let weights = roles.weights(&ty.id);
                // **The biggest gap it closes**, not the sum of all of them: a
                // type that answers four jobs a little is not four units, and
                // summing let one multi-role vehicle outrank every specialist
                // — which is what a play test sees as "still the IFV thing".
                let score = ROLES
                    .iter()
                    .map(|role| weights.get(*role) * f64::from(need[role.index()].min(GAP_CAP)))
                    .fold(0.0f64, f64::max);
                closes[index] = score > 0.0;
                // Between two types that close the same gap, the one the house
                // holds fewest of. One gap, one answer, and the answer with the
                // best score won every cycle for as long as the gap lasted —
                // the war factory made twenty of the same tank while the gap
                // that made it the answer was still there. The count is what
                // the fallback below ranks by; using it here too is what makes
                // the line rotate between the types that answer the job.
                let held = held[index];
                // Within the same answer, the cheaper type: a gap is closed by
                // one unit whether it costs 200 or 900.
                if best.is_none_or(|(held_score, held_held, held_cost, _, _)| {
                    (score, -held, -cost) > (held_score, held_held, held_cost)
                }) {
                    best = Some((score, -held, -cost, ty, type_id));
                }
            }
        }
        // A gap is a reason for the first answer, not for the tenth. Once a
        // type is most of the pool the gap it closes is covered by what the
        // house already has, and every further one is the line making the same
        // unit again — the play test's "it still only makes IFVs" while the
        // operator's real problem is that the pool has one shape. The next
        // type that closes any gap takes the cycle instead; with nothing else
        // scoring, the capped type still answers, because a line that makes
        // nothing is worse than a line that repeats.
        let pool: usize = tiers[slot_category(category).index()].iter().sum();
        if let Some((score, _, _, ty, type_id)) = best
            && score > 0.0
        {
            let cap = pool.max(1) * TYPE_SHARE_PERCENT;
            let over = pool >= TYPE_SHARE_MIN_POOL && brain.census.type_count(type_id) * 100 >= cap;
            if over {
                let alternative = affordable
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(index, (_, id, _))| *id != type_id && closes[*index])
                    .filter(|(_, (_, id, _))| brain.census.type_count(*id) * 100 < cap)
                    .min_by_key(|(_, (_, id, cost))| (brain.census.type_count(*id), -cost, *id));
                if let Some((_, (candidate, id, _))) = alternative {
                    return Some((candidate, id));
                }
            }
            return Some((ty, type_id));
        }
    }

    // Nothing is short: the thinnest price band that has anything the house can
    // pay for, and inside it the type the house holds fewest of. The dearest
    // breaks ties, because a band is a price and not a preference.
    //
    // The bands are tried in order rather than picking one and hoping: the
    // cheapest band often holds no fighting type at all (a band under 500 is
    // soldiers and the odd light vehicle), and returning "nothing" there is
    // what kept the war factory idle while the house was rich.
    let present = tiers[slot_category(category).index()];
    let mut bands: Vec<usize> = (0..3).collect();
    bands.sort_by_key(|tier| (present[*tier], *tier));
    for band in bands {
        let pick = affordable
            .iter()
            .copied()
            .filter(|(_, _, cost)| price_tier(*cost) == band)
            .min_by_key(|(_, type_id, cost)| (brain.census.type_count(*type_id), -cost));
        if let Some((ty, type_id, _)) = pick {
            return Some((ty, type_id));
        }
    }
    None
}

/// At most one in five combat units should come from the expensive tier.
/// Test it without any retail unit names so modded rules obey the same quota.
fn advanced_due(pool: usize, advanced: usize) -> bool {
    pool >= 5 && advanced.saturating_mul(5) < pool
}

/// The pool a rules category's fighting units are counted in. Naval units are
/// their own pool, which the rules express as `Naval=yes` on a `Vehicle`; a
/// naval build reaches this function through the `Ship` line instead.
fn slot_category(category: ObjectCategory) -> Slot {
    match category {
        ObjectCategory::Infantry => Slot::Infantry,
        ObjectCategory::Vehicle => Slot::Vehicle,
        ObjectCategory::Aircraft => Slot::Aircraft,
        ObjectCategory::Building => Slot::Building,
    }
}

/// How dear a unit the wallet may reach for: cheap while the base is short,
/// the middle while it is solvent, anything once it is rich — and never more
/// than it holds.
fn unit_ceiling(credits: i32) -> i32 {
    // One band under the rich one, not two. The cheap band is the price of a
    // soldier, and a wallet holding one line tank's price was read as "not
    // enough for a vehicle" — the war factory answered nothing while the
    // credits for exactly the tank it should have made sat in the wallet.
    let band = if credits < RICH_CREDITS {
        census::MID_UNIT_CREDITS
    } else {
        i32::MAX
    };
    band.min(credits)
}

/// Whether a building of the house answers `Factory=AircraftType`: the line
/// exists only when one does, and an aircraft type whose prerequisites are met
/// answers `CanBuild` yes without it — the queue refuses the order every frame
/// it is retried.
fn has_naval_factory(rules: &RuleSet, obs: &Observation<'_>) -> bool {
    obs.own_entities().any(|entity| obs.object_type(rules,entity.type_id)
        .is_some_and(|ty| ty.category == ObjectCategory::Building
            && ty.factory_type() == Some(
                crate::rules::object_type::FactoryType::UnitType)
            && (ty.naval || rules.shipyard_types.iter().any(|name| name == &ty.id))))
}

fn has_aircraft_factory(rules: &RuleSet, obs: &Observation<'_>) -> bool {
    obs.own_entities().any(|entity| {
        obs.object_type(rules, entity.type_id).is_some_and(|ty| {
            ty.factory_type() == Some(crate::rules::object_type::FactoryType::AircraftType)
        })
    })
}

fn has_ground_line(rules: &RuleSet, obs: &Observation<'_>) -> bool {
    build::class_types(rules,obs,ObjectCategory::Vehicle).any(|(ty,_)|
        !ty.naval && super::orders::is_combat_unit(rules,ty)
        && obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty))
}

pub(super) fn air_stock_allows(rules: &RuleSet, obs: &Observation<'_>, ty: &ObjectType) -> bool {
    if !ty.airport_bound { return true; }
    let (pads,stock)=super::investment::air_capacity(rules,obs);
    // With a mod's unknown pad layout defer to native CanBuild rather than
    // invent a zero capacity. Existing docked/servicing aircraft are stock.
    pads == 0 || stock < pads
}

pub(super) fn queue_unit(
    rules: &RuleSet,
    obs: &Observation<'_>,
    budget: &mut Budget,
    out: &mut Outbox,
    wanted: Option<(&ObjectType, InternedId)>,
) -> bool {
    let Some((ty, type_id)) = wanted else {
        return false;
    };
    // A duplicate the board will suppress must not reserve money, report a
    // new purchase, or claim the production line. Retry on the same existing
    // admission term; an unaccepted request never enters recent_intents.
    let request = Intent::QueueProduction { type_id };
    if obs.intent_on_cooldown(&request) { return false; }
    if obs.can_build(rules, ty, true) != CanBuild::Yes || !obs.has_producer(rules, ty)
        || !air_stock_allows(rules,obs,ty)
        || super::plan::line_proposed(rules,obs,out,
            crate::sim::production::category_for_object(ty)) { return false; }
    let cost = obs.cost_of(rules, ty);
    if !budget.try_commit(cost) {
        return false;
    }
    log::debug!(
        "auto play: unit {} at {} (credits remaining {})",
        ty.id,
        cost,
        budget.free
    );
    if super::trace_enabled("AUTOPLAY_V56_TRACE") {
        log::info!("auto play: v56_purchase_proposal tick={} type={} cost={} free={}",
            obs.tick(),ty.id,cost,budget.free);
    }
    out.intent(request);
    true
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    use crate::sim::world::Simulation;

    /// The retail rival arena, needed to field real object types. The rules
    /// come from the repository's own `ini/` snapshot, so the lines' choices are
    /// regression tested without a retail install.
    fn arena(seed: u64) -> Option<(Simulation, RuleSet)> {
        let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules()?;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        Some((sim, rules))
    }

    fn ledger(rules: &RuleSet, sim: &Simulation, owner: InternedId) -> Census {
        let mut census = Census::default();
        census.refresh(
            &crate::rules::unit_role::RoleTable::build(rules),
            rules,
            &Observation::new(sim, owner),
        );
        census
    }

    #[test]
    fn same_frame_unit_proposals_share_the_native_line_without_double_charging() {
        let Some((mut sim, rules)) = arena(0xA17) else { return; };
        let owner = sim.interner.intern("Americans");
        for (name, x, y) in [("GACNST",8,8),("GAPOWR",12,8),
            ("GAPILE",16,8),("GAREFN",8,16),("GAWEAP",16,16)] {
            sim.spawn_object(name,"Americans",x,y,255,&rules).expect(name);
        }
        sim.houses.get_mut(&owner).unwrap().economy_mut().set_credits_for_test(10_000);
        let obs=Observation::new(&sim,owner);
        let e1=sim.interner().get("E1").expect("GI");
        let engineer=sim.interner().get("ENGINEER").expect("engineer");
        let tank=sim.interner().get("MTNK").expect("Grizzly");
        let pick=|id| Some((obs.object_type(&rules,id).expect("retail type"),id));
        let mut budget=Budget { free:10_000,committed:0,income:Some(1200) };
        let mut out=Outbox::default();
        assert!(queue_unit(&rules,&obs,&mut budget,&mut out,pick(engineer)));
        let after=budget;
        assert!(!queue_unit(&rules,&obs,&mut budget,&mut out,pick(e1)));
        assert_eq!(budget,after);
        assert!(queue_unit(&rules,&obs,&mut budget,&mut out,pick(tank)));
        assert_eq!(out.intents.len(),2);
    }

    /// The production line must really obey the strategic income-recovery
    /// directive, not only show it in the log. A cheap soldier may not take
    /// the credits reserved for the house's *last* miner.
    #[test]
    fn the_last_miner_is_queued_before_any_new_soldier() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (8_u16, 8_u16)),
            ("GAPOWR", (12, 8)),
            ("GAREFN", (16, 8)),
            ("GAWEAP", (8, 16)),
            ("GAPILE", (16, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("spawn {name}"));
        }
        sim.houses.get_mut(&owner).unwrap().economy_mut()
            .set_credits_for_test(3_000);
        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        assert_eq!(brain.census.harvesters, 0);
        let obs = Observation::new(&sim, owner);
        brain.director.observe(obs.tick(), super::super::strategy::Signals {
            yards: 1, refineries: 1, harvesters: 0, ..Default::default()
        });
        let budget = Budget { free: 3_000, committed: 0, income: None };
        let mut out = Outbox::default();
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);
        let first = out.intents.iter().find_map(|intent| match intent {
            Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
            _ => None,
        });
        assert_eq!(first, Some("CMIN"),
            "the war factory buys income before the infantry line spends it: {:?}", out.intents);
    }

    #[test]
    fn a_buildable_replacement_mcv_gets_the_last_three_thousand_credits() {
        let rules = crate::rules::retail_ini_fixture::retail_rulesmd_rules().expect("retail rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        for (name, x, y) in [
            ("GAWEAP", 8, 8), ("GADEPT", 16, 8), ("GAPILE", 16, 16),
        ] {
            sim.spawn_object(name, "Americans", x, y, 255, &rules).expect(name);
        }
        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        brain.director.observe(0, super::super::strategy::Signals::default());
        let obs = Observation::new(&sim, owner);
        let budget = Budget { free: 3_000, committed: 0, income: None };
        let mut out = Outbox::default();
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);
        let type_id = sim.interner.get("AMCV").expect("Allied MCV");
        assert_eq!(out.intents, vec![Intent::QueueProduction { type_id }]);
    }

    #[test]
    fn the_last_miner_saves_money_instead_of_spending_on_infantry() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (8_u16, 8_u16)),
            ("GAPOWR", (12, 8)),
            ("GAREFN", (16, 8)),
            ("GAWEAP", (8, 16)),
            ("GAPILE", (16, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("spawn {name}"));
        }
        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        brain.director.observe(obs.tick(), super::super::strategy::Signals {
            yards: 1, refineries: 1, harvesters: 0, ..Default::default()
        });
        let budget = Budget { free: 250, committed: 0, income: None };
        let mut out = Outbox::default();
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);
        assert!(out.intents.iter().all(|intent| !matches!(intent, Intent::QueueProduction { .. })),
            "when the last miner cannot be bought, retain the wallet instead: {:?}", out.intents);
    }

    /// The barracks is a line that fires. Before the floor, an army with no
    /// infantry counted as short of nothing — the vehicle ranking answered
    /// every job — and the barracks stood idle for the whole match.
    #[test]
    fn a_barracks_below_the_infantry_share_makes_soldiers() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("a yard");
        sim.spawn_object("GAPOWR", "Americans", 20, 16, 255, &rules)
            .expect("a power plant");
        sim.spawn_object("GAPILE", "Americans", 24, 16, 255, &rules)
            .expect("a barracks");
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(3_000);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let mut out = Outbox::default();
        let budget = Budget {
            committed: 0,
            free: obs.credits(),
            income: None,
        };
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

        let queued: Vec<&str> = out
            .intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
                _ => None,
            })
            .collect();
        assert_eq!(queued.len(), 1, "the idle barracks starts one build");
        let ty = rules.object(queued[0]).expect("a rules type");
        assert_eq!(
            ty.category,
            ObjectCategory::Infantry,
            "the barracks makes a soldier, not nothing: {}",
            queued[0]
        );
    }

    /// A house with no factory of a category has nothing to fill: the type
    /// filter is `CanBuild`, and a type with no factory of its category in the
    /// house's hands answers No. Without that, every frame would queue a
    /// request the simulation refuses.
    #[test]
    fn a_house_with_no_factory_queues_nothing() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("a yard");
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(5_000);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let mut out = Outbox::default();
        let budget = Budget {
            committed: 0,
            free: obs.credits(),
            income: None,
        };
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

        assert!(
            out.intents.is_empty(),
            "no barracks, no war factory, nothing to start: {:?}",
            out.intents
        );
    }

    /// A rich house with an idle war factory starts a vehicle. The cheapest
    /// price band holds no fighting vehicle at all, so picking the thinnest band
    /// and giving up when it is empty is how the factory went idle for a whole
    /// match while the wallet filled up.
    #[test]
    fn a_rich_house_with_an_idle_war_factory_starts_a_vehicle() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("a yard");
        sim.spawn_object("GAPOWR", "Americans", 20, 16, 255, &rules)
            .expect("a power plant");
        sim.spawn_object("GAWEAP", "Americans", 24, 16, 255, &rules)
            .expect("a war factory");
        // A bay and the two miners it keeps busy, so the harvester arm of the
        // vehicle line is satisfied and the fighting rank is what is asked.
        sim.spawn_object("GAREFN", "Americans", 16, 24, 255, &rules)
            .expect("a refinery");
        for cell in [(24u16, 24u16), (26, 24)] {
            sim.spawn_object("CMIN", "Americans", cell.0, cell.1, 255, &rules)
                .expect("a Chrono Miner");
        }
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(4_000);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let mut out = Outbox::default();
        let budget = Budget {
            committed: 0,
            free: obs.credits(),
            income: None,
        };
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

        let queued: Vec<&str> = out
            .intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
                _ => None,
            })
            .collect();
        assert_eq!(queued.len(), 1, "one line, one build: {:?}", out.intents);
        let ty = rules.object(queued[0]).expect("a rules type");
        assert!(
            ty.category == ObjectCategory::Vehicle && !ty.naval,
            "the war factory makes a land vehicle: {}",
            queued[0]
        );
        assert!(
            !ty.resource_gatherer,
            "the miners are already at the bays: {}",
            queued[0]
        );
    }

    /// A house that already owns a few of the dearest cheap vehicle does not buy
    /// another: with nothing short, the pick is the type it holds fewest of. One
    /// type forever — the "still the IFV thing" in a play test — is what the old
    /// ranking did, because the dearest type inside the thinnest band always won
    /// the tie against itself.
    #[test]
    fn the_vehicle_line_does_not_buy_one_type_forever() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (8u16, 8u16)),
            ("GAPOWR", (12, 8)),
            ("GAREFN", (16, 8)),
            ("GAWEAP", (8, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        for cell in [(16u16, 16u16), (18, 16)] {
            sim.spawn_object("CMIN", "Americans", cell.0, cell.1, 255, &rules)
                .expect("a Chrono Miner");
        }
        for cell in [(20u16, 16u16), (22, 16), (24, 16)] {
            sim.spawn_object("MTNK", "Americans", cell.0, cell.1, 255, &rules)
                .expect("a Grizzly");
        }
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(6_000);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let mut out = Outbox::default();
        let budget = Budget {
            committed: 0,
            free: obs.credits(),
            income: None,
        };
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

        let queued: Vec<&str> = out
            .intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
                _ => None,
            })
            .collect();
        assert_eq!(queued.len(), 1, "{:?}", out.intents);
        assert_ne!(
            queued[0], "MTNK",
            "three of them already stand, so the line buys something else"
        );
    }

    /// The aircraft line is a line like any other once its plant stands. The
    /// plant is the rules' own `Factory=AircraftType` building —
    /// `build::line_factory`, not a name list — and for the Americans that is
    /// `AMRADR` (`RequiredHouses=Americans`), while `GAAIRC` is refused by
    /// `ForbiddenHouses=Americans` (ini/rulesmd.ini:11822).
    #[test]
    fn an_aircraft_line_makes_an_aircraft_once_the_hangar_stands() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (8u16, 8u16)),
            ("GAPOWR", (12, 8)),
            ("GAREFN", (16, 8)),
            ("GAWEAP", (8, 16)),
            ("AMRADR", (14, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(6_000);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let mut out = Outbox::default();
        let budget = Budget {
            committed: 0,
            free: obs.credits(),
            income: None,
        };
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

        let aircraft: Vec<&str> = out
            .intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::QueueProduction { type_id } => {
                    let ty = obs.object_type(&rules, *type_id)?;
                    (ty.category == ObjectCategory::Aircraft)
                        .then(|| sim.interner().resolve(*type_id))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            aircraft.len(),
            1,
            "an idle air force command HQ starts an aircraft: {:?}",
            out.intents
        );
    }

    /// An army that already holds its share of infantry stops buying it, so
    /// the wallet can reach the price of a tank. A soldier is a tenth of a
    /// tank, so a barracks left to itself spends every credit the house earns
    /// on infantry and the war factory never gets to buy anything — the "only
    /// ever infantry" army.
    #[test]
    fn an_army_past_its_infantry_share_buys_the_vehicle_instead() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (16u16, 16u16)),
            ("GAPOWR", (12, 16)),
            ("GAPILE", (20, 16)),
            ("GAWEAP", (24, 16)),
            // The bays have their harvesters, so the vehicle line is free to
            // spend on the army rather than on income.
            ("CMIN", (28, 16)),
            ("CMIN", (30, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        // Six soldiers and nothing else: past the ceiling, not past the floor.
        for index in 0..6u16 {
            sim.spawn_object("E1", "Americans", 20 + index, 24, 255, &rules)
                .expect("a soldier");
        }
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(3_000);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let mut out = Outbox::default();
        let budget = Budget {
            committed: 0,
            free: obs.credits(),
            income: None,
        };
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

        let queued: Vec<&str> = out
            .intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
                _ => None,
            })
            .collect();
        for name in &queued {
            let ty = rules.object(name).expect("a rules type");
            assert_ne!(
                ty.category,
                ObjectCategory::Infantry,
                "the barracks stops past the ceiling: {name}"
            );
        }
        assert!(
            queued
                .iter()
                .any(|name| rules.object(name).expect("a rules type").category
                    == ObjectCategory::Vehicle),
            "the wallet reaches the war factory: {queued:?}"
        );
    }

    /// The same army with a wallet the war factory cannot reach keeps the
    /// barracks turning.
    ///
    /// The ceiling is there to save the wallet for a tank. Saving it for a
    /// tank the line cannot pay for is a base producing nothing at all: the
    /// barracks waiting out its ceiling and the war factory waiting out the
    /// vehicle's price, both idle. The ceiling only bites at the price of one
    /// line vehicle, and under it the barracks keeps its own line running.
    #[test]
    fn a_barracks_holds_while_the_wallet_is_below_the_war_factory() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (16u16, 16u16)),
            ("GAPOWR", (12, 16)),
            ("GAPILE", (20, 16)),
            ("GAWEAP", (24, 16)),
            ("CMIN", (28, 16)),
            ("CMIN", (30, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        for index in 0..6u16 {
            sim.spawn_object("E1", "Americans", 20 + index, 24, 255, &rules)
                .expect("a soldier");
        }
        let obs = Observation::new(&sim, owner);
        let floor = crate::sim::strategy::assist::economy::line_vehicle_floor(&rules, &obs).expect("the side has a line vehicle");
        let under = floor.saturating_sub(100).max(INFANTRY_MIN_CREDITS);
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(under);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let mut out = Outbox::default();
        let budget = Budget {
            committed: 0,
            free: obs.credits(),
            income: None,
        };
        assert!(
            budget.free < floor,
            "the war factory cannot buy: {budget:?} against {floor}"
        );
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

        let queued: Vec<&str> = out
            .intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
                _ => None,
            })
            .collect();
        assert!(
            !queued
                .iter()
                .any(|name| rules.object(name).expect("a rules type").category
                    == ObjectCategory::Infantry),
            "a soldier here would put the saving back: {queued:?}"
        );
    }

    /// A house with no dog makes one, before it makes anything else.
    ///
    /// The dog is the cheapest pair of eyes the house has and the only early
    /// answer to an enemy engineer walking into the base: a house that opens
    /// with its own engineer instead loses the capture race without noticing it
    /// was in one, and the engineer it paid for walks into a building the other
    /// side already took.
    #[test]
    fn a_barracks_opens_with_the_dog() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (16u16, 16u16)),
            ("GAPOWR", (12, 16)),
            ("GAPILE", (20, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(3_000);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = Budget {
            committed: 0,
            free: obs.credits(),
            income: None,
        };
        let mut out = Outbox::default();
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

        let made: Vec<&str> = out
            .intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
                _ => None,
            })
            .collect();
        assert!(
            made.iter().any(|name| rules
                .object(name)
                .is_some_and(|ty| ty.not_human && ty.natural)),
            "the opening infantry is the dog: {made:?}"
        );
    }

    /// A spy is not an engineer.
    ///
    /// `Infiltrate=` is forced on `Engineer=`, `C4=` and `Agent=` by retail's
    /// own ReadINI postpass, so counting the house's spies with the
    /// infiltrator tag counted its engineers as spies: with both engineers and
    /// both dogs the house already read as holding a spy, the infantry line's
    /// tool picker answered nothing at all, and not one spy was ever built.
    #[test]
    fn a_house_with_its_engineers_and_dogs_still_builds_a_spy() {
        let Some((mut sim, rules)) = arena(0xB17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (16u16, 16u16)),
            ("GAPOWR", (20, 16)),
            ("GAPILE", (24, 16)),
            ("GATECH", (28, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        for (name, cell) in [
            ("ENGINEER", (10u16, 24u16)),
            ("ENGINEER", (11, 24)),
            ("ADOG", (12, 24)),
            ("ADOG", (13, 24)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }

        let census = ledger(&rules, &sim, owner);
        assert_eq!(
            census
                .units
                .iter()
                .filter(|unit| unit.traits.engineer)
                .count(),
            ENGINEER_WANT,
            "both engineers"
        );
        assert_eq!(
            census.units.iter().filter(|unit| unit.traits.scout).count(),
            DOG_WANT,
            "both dogs"
        );
        assert_eq!(
            census.units.iter().filter(|unit| unit.traits.spy).count(),
            0,
            "no spy yet"
        );

        let obs = Observation::new(&sim, owner);
        let (ty, _) = tool(&rules, &obs, &census, 100_000, &EngineerLedger::default(), true,
            false, false)
            .expect("the infantry line still has a tool to make");
        assert!(ty.agent, "the tool is a spy, not {}", ty.id);
    }

    /// A wallet holding one line tank's price starts the war factory.
    ///
    /// Both numbers used to be the heavy unit's: the ceiling answered "cheap
    /// only" under 1,200 and the line waited for 2,000, so the wallet the tank
    /// needed was spent on soldiers a barracks-length earlier and never got
    /// there. The measured match is an army of infantry and dogs, no tank at
    /// all, and a bank that grew while nothing bought vehicles with it.
    #[test]
    fn a_wallet_holding_one_tank_starts_the_war_factory() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (16u16, 16u16)),
            ("GAPILE", (20, 16)),
            ("GAWEAP", (24, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(800);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        // The trucks are not this test's question, and a house short of them
        // is asked for another one before anything else.
        brain.census.harvesters = 2;
        brain.census.refineries = 1;
        let obs = Observation::new(&sim, owner);
        let mut out = Outbox::default();
        let budget = Budget {
            committed: 0,
            free: obs.credits(),
            income: None,
        };
        assert_eq!(budget.free, 800, "one line tank's price, not a heavy one's");
        fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

        let queued: Vec<&str> = out
            .intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
                _ => None,
            })
            .collect();
        assert!(
            queued.iter().any(|name| rules
                .object(name)
                .is_some_and(|ty| ty.category == ObjectCategory::Vehicle)),
            "the war factory has something it can pay for: {queued:?}"
        );
    }

    /// The infantry ceiling does not depend on the wallet already reaching a
    /// tank.
    ///
    /// A soldier costs a tenth of a tank, so a barracks willing to spend 200
    /// while the tank costs 700 keeps the wallet under 700 forever. The ceiling
    /// exists to make the wallet reach the vehicle, and gating it on the wallet
    /// already holding a vehicle's price means it never fires: measured on
    /// Arena.mmx seed 0x5EED at 24000 ticks, `roster=[E1:48, MGTK:8,
    /// CAOILD:6]` — 48 riflemen, no tanks, with a war factory standing.
    ///
    /// This pins the predicate itself rather than a budget, because the bug was
    /// the conjunction, not the numbers.
    #[test]
    fn the_infantry_ceiling_does_not_wait_for_a_tank_the_wallet_can_never_reach() {
        let mut census = Census::default();
        // Sixty fighters, fifty of them infantry: past the 55% ceiling.
        census.fighters = 60;
        census.tiers[Slot::Infantry.index()] = [50, 0, 0];
        assert!(
            infantry_above_ceiling(&census),
            "50 of 60 is over the ceiling whatever the wallet holds"
        );
        // The floor is the other side of the same reading, and it must not
        // also be permanently true: an army past the ceiling is not short.
        assert!(!infantry_below_floor(&census));
    }

    /// V11: a stable tier quota should periodically pay for unlocked heavy
    /// combat types, but never build *only* the expensive tier.
    #[test]
    fn unlocked_advanced_units_receive_a_bounded_share() {
        assert!(!advanced_due(0, 0));
        assert!(!advanced_due(4, 0));
        assert!(advanced_due(5, 0));
        assert!(!advanced_due(5, 1));
        assert!(advanced_due(10, 1));
        assert!(!advanced_due(10, 2));
        assert!(advanced_due(16, 3));
    }

    /// Existing free engineers may handle capture while a distinct real
    /// infiltration opportunity competes for the single infantry queue.
    #[test]
    fn spy_and_engineer_are_distinct_purchases_not_alternative_capture_clicks(){
        let engineer_purchase=Some(1u8);
        let spy_purchase=Some(2u8);
        assert_eq!(choose_specialist_purchase(engineer_purchase,spy_purchase,true),Some(2));
        assert_eq!(choose_specialist_purchase(engineer_purchase,spy_purchase,false),Some(1));
        assert_eq!(choose_specialist_purchase(engineer_purchase,None::<u8>,true),Some(1));
        assert_eq!(choose_specialist_purchase(None::<u8>,spy_purchase,false),Some(2));
    }

    /// A failed engineer rush cannot keep a separate spy expedition idle.
    #[test]
    fn spy_purchase_cooldown_is_not_engineer_failure_debt() {
        let mut brain = AssistBrain::new(42);
        for _ in 0..ENGINEER_WASTE_PATIENCE + 1 {
            brain.engineers.note_bought(100);
        }
        brain.engineers.observe_outcomes(100, 0);
        assert!(!brain.engineers.may_buy(100));
        assert_eq!(brain.next_spy_purchase, 0);
        brain.next_spy_purchase = 100 + 900;
        assert!(!brain.engineers.may_buy(100));
        assert!(1_000 >= brain.next_spy_purchase);
    }

    /// The engineer line stops buying when its errands are not landing.
    ///
    /// An engineer is consumed by success and by failure alike, so the live
    /// count drops to zero after every capture and asks for a replacement the
    /// match has already paid for. The ledger is the ratio that separates the
    /// two, and this pins both halves: a house that keeps taking buildings
    /// keeps buying, and one that spends four engineers per building stops.
    #[test]
    fn the_engineer_ledger_stops_a_line_whose_errands_are_not_landing() {
        let mut ledger = EngineerLedger::default();
        // Nothing bought: the first engineer is the one that opens the line.
        assert!(ledger.may_buy(0));

        // Two taken, then two bought: a good rate, so it keeps buying. The
        // order matters and is the real one — a capture lands before the house
        // knows it may replace the engineer it spent.
        ledger.note_captured();
        ledger.note_captured();
        ledger.note_bought(0);
        ledger.note_bought(0);
        assert!(
            ledger.may_buy(0),
            "two engineers for two buildings is the line working"
        );

        // Eight more bought and none taken: ten bought against two taken
        // passes four per building, so it goes quiet. The boundary is the
        // patience itself, so it is pinned rather than guessed at.
        let mut sunk = ledger;
        for _ in 0..(ENGINEER_WASTE_PATIENCE as usize * 2) {
            sunk.note_bought(0);
        }
        assert_eq!(sunk.bought, 2 + ENGINEER_WASTE_PATIENCE * 2);
        assert_eq!(sunk.captured, 2);
        sunk.observe_outcomes(0, 0);
        assert!(
            !sunk.may_buy(0),
            "ten bought for two taken is 狂造工程师拖垮经济"
        );
        // And quiet is a window, not a death sentence: the front moves.
        assert!(sunk.may_buy(ENGINEER_QUIET_FRAMES));
    }

    #[test]
    fn u19_proposed_engineer_is_not_a_failed_purchase(){
        let mut ledger=EngineerLedger::default();
        let id=InternedId::from_index(1);
        assert!(ledger.propose(id,10));
        assert_eq!(ledger.bought,0);
        assert!(!ledger.may_buy(11));
        assert!(!ledger.refuse_proposal(id,9));
        assert!(ledger.refuse_proposal(id,10));
        assert_eq!(ledger.bought,0);
        assert!(ledger.propose(id,20));
        ledger.settle_proposal(true);
        assert_eq!(ledger.bought,1);
        assert!(ledger.proposed.is_none());
    }

    #[test]
    fn engineers_still_walking_to_capturable_buildings_are_not_failed_purchases() {
        let mut ledger = EngineerLedger::default();
        for _ in 0..5 { ledger.note_bought(10); }
        ledger.observe_outcomes(10, 5);
        assert!(ledger.may_buy(10));
        ledger.observe_outcomes(20, 1);
        assert!(!ledger.may_buy(20));
        assert!(ledger.may_buy(20 + ENGINEER_QUIET_FRAMES));
    }

    /// A rich side with eight riflemen and a balanced army must save its
    /// barracks cycle for high-value technology, not wait until 50 infantry
    /// have accumulated to enforce the original broad percentage ceiling.
    #[test]
    fn rich_mixed_armies_stop_mass_rifleman_recruitment() {
        assert!(!rich_infantry_saturated(7, 10));
        assert!(rich_infantry_saturated(8, 20));
        assert!(!rich_infantry_saturated(8, 30));
        assert!(rich_infantry_saturated(50, 60));
    }

    /// With fifty infantry and only ten tanks, wealth must fund armoured
    /// capacity instead of allowing even more cheap riflemen. Earlier policy
    /// ignored its ratio ceiling at 100K; that drowned the armoured line.
    #[test]
    fn a_rich_wallet_holds_excess_infantry_until_armour_catches_up() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (16u16, 16u16)),
            ("GAPOWR", (12, 16)),
            ("GAPILE", (20, 16)),
            ("GAWEAP", (24, 16)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        // Fifty of sixty fighters are infantry: past the 55% ceiling. Built as
        // a ledger rather than as 50 objects: what the ceiling reads is
        // `census.tiers`, and spawning that many soldiers is a fixture the map
        // does not have room for.
        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        brain.census.fighters = 60;
        brain.census.tiers[Slot::Infantry.index()] = [50, 0, 0];
        brain.census.tiers[Slot::Vehicle.index()] = [10, 0, 0];
        assert!(infantry_above_ceiling(&brain.census), "past the ceiling");

        let obs = Observation::new(&sim, owner);
        let floor = crate::sim::strategy::assist::economy::line_vehicle_floor(&rules, &obs).expect("the side has a line vehicle");
        let queued = |sim: &Simulation, out: &Outbox| -> Vec<String> {
            out.intents
                .iter()
                .filter_map(|intent| match intent {
                    Intent::QueueProduction { type_id } => {
                        Some(sim.interner().resolve(*type_id).to_string())
                    }
                    _ => None,
                })
                .collect()
        };

        // Ordinariness: a wallet that cannot buy several vehicles still holds.
        let ordinary = Budget {
            committed: 0,
            free: floor,
            income: None,
        };
        let mut out = Outbox::default();
        fill_lines(&mut brain, &rules, &obs, &ordinary, &mut out);
        let ordinary_queued = queued(&sim, &out);
        assert!(
            ordinary_queued.iter().all(
                |name| rules.object(name).expect("a type").category != ObjectCategory::Infantry
            ),
            "a wallet of one vehicle's price still saves: {ordinary_queued:?}"
        );

        // Riches: enough to buy many tanks, but not permission to flood
        // a force that is already 83% infantry.
        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        brain.census.fighters = 60;
        brain.census.tiers[Slot::Infantry.index()] = [50, 0, 0];
        brain.census.tiers[Slot::Vehicle.index()] = [10, 0, 0];
        let mut out = Outbox::default();
        let rich = Budget {
            committed: 0,
            free: floor.saturating_mul(RICH_VEHICLES),
            income: None,
        };
        fill_lines(&mut brain, &rules, &obs, &rich, &mut out);
        let rich_queued = queued(&sim, &out);
        assert!(
            rich_queued.iter().all(
                |name| rules.object(name).expect("a type").category != ObjectCategory::Infantry
                    || rules.object(name).is_some_and(|ty| {
                        super::census::Traits::of(&rules, ty).engineer
                            || super::census::Traits::of(&rules, ty).spy
                    })
            ),
            "rich money should not buy more riflemen before tanks: {rich_queued:?}"
        );
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v17_faction_tests {
    use super::*;

    #[test]
    fn airships_require_a_ground_screen_and_remain_a_minority() {
        assert!(!airship_ratio_allows(0, 0));
        assert!(!airship_ratio_allows(5, 0));
        assert!(airship_ratio_allows(6, 0));
        assert!(!airship_ratio_allows(6, 1));
        assert!(airship_ratio_allows(16, 1));
        assert!(!airship_ratio_allows(16, 2));
        assert!(airship_ratio_allows(24, 2));
        assert!(!airship_ratio_allows(80, 3));
    }

    #[test]
    fn the_retail_heavy_airship_is_derived_from_type_data() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        if let Some(zeppelin) = rules.object("ZEP") {
            assert!(heavy_airship(zeppelin));
        }
        if let Some(jet) = rules.object("ORCA") {
            assert!(!heavy_airship(jet));
        }
    }

    #[test]
    fn infantry_budget_follows_available_capabilities() {
        assert_eq!(mix_band(0,0), (40,55));
        assert_eq!(mix_band(0,10), (25,40));
        assert_eq!(mix_band(10,0), (45,60));
        assert_eq!(mix_band(10,10), (35,50));
        assert!(control_specialist_due(8, 0));
        assert!(!control_specialist_due(8, 1));
        assert!(control_specialist_due(16, 1));
    }

    #[test]
    fn national_units_take_a_bounded_share_not_the_entire_factory() {
        assert!(!signature_due(ObjectCategory::Vehicle, 3, 0));
        assert!(signature_due(ObjectCategory::Vehicle, 5, 0));
        assert!(!signature_due(ObjectCategory::Vehicle, 5, 1));
        assert!(signature_due(ObjectCategory::Vehicle, 10, 1));
        assert!(signature_due(ObjectCategory::Aircraft, 0, 0));
        assert!(!signature_due(ObjectCategory::Aircraft, 1, 1));
        assert!(signature_due(ObjectCategory::Aircraft, 2, 1));
    }

    #[test]
    fn retail_country_specials_are_not_generic_allied_actors() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        for (unit, country) in [
            ("TNKD", "Germans"), ("SNIPE", "British"),
            ("BEAG", "Alliance"), ("GTGCAN", "French"),
        ] {
            let ty = rules.object(unit).unwrap_or_else(|| panic!("{unit}"));
            assert!(build::country_special(ty, country),
                "{unit} should be identified as {country}-exclusive");
            assert!(!build::country_special(ty, "Americans"),
                "{unit} is not an American generic unit");
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v30_emergency_counter_tests {
    use super::*;

    #[test]
    fn last_income_vehicle_has_priority_only_when_both_are_unfunded() {
        assert!(prefer_last_miner(3000,3000,1400));
        assert!(!prefer_last_miner(4400,3000,1400));
        assert!(!prefer_last_miner(1000,1000,2000));
    }

    #[test]
    fn retail_controller_requires_immunity_or_safe_weapon_range() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let controller = rules.object("YURI").unwrap();
        let tank = rules.object("MTNK").unwrap();
        let sniper = rules.object("SNIPE").unwrap();
        assert_eq!(threat_class(&rules,controller),Some(ThreatClass::MindControl));
        for name in ["YURIPR","YURICNT","MIND","YAPSYT"] {
            if let Some(ty)=rules.object(name).filter(|ty|
                super::super::tactics::mind_control_reach(&rules,ty).is_some()){
                assert_eq!(threat_class(&rules,ty),Some(ThreatClass::MindControl),"{name}");
            }
        }
        assert_eq!(counter_quality(&rules,tank,controller,ThreatClass::MindControl),0);
        assert!(counter_quality(&rules,sniper,controller,ThreatClass::MindControl)>0);
    }

    #[test]
    fn u16_retail_special_effects_have_distinct_counter_demands(){
        let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules()else{return;};
        for (name,kind) in [("DRON",ThreatClass::Parasite),("SQD",ThreatClass::Parasite),
            ("IVAN",ThreatClass::BombPlanter),("DTRUCK",ThreatClass::Explosive)]{
            if let Some(ty)=rules.object(name){assert_eq!(threat_class(&rules,ty),Some(kind),"{name}");}
        }
    }

    #[test]
    fn retail_vehicle_array_kirov_is_an_airborne_counter_target() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let kirov = rules.object("ZEP").expect("balloon hover bomber");
        assert_eq!(kirov.category, ObjectCategory::Vehicle);
        assert_eq!(threat_class(&rules, kirov), Some(ThreatClass::Airborne));
        let seal = rules.object("GHOST").expect("navy seal");
        assert_eq!(threat_class(&rules, seal), Some(ThreatClass::Saboteur));
        let demo = rules.object("DTRUCK").expect("demolition truck");
        assert_eq!(threat_class(&rules, demo), Some(ThreatClass::Explosive));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v56_mix_tests {
    use super::*;

    #[test]
    fn v61_retail_magnetron_is_considered_through_its_building_weapon() {
        let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules() else {return;};
        let ty=rules.object("TELE").expect("retail Magnetron");
        assert!(siege_range(&rules,ty)>=8,"the building attack must not disappear behind the locomotor weapon");
        assert!(quality_candidate(&rules,ty,ty.cost,700,100).is_some_and(|(siege,_)|siege));
    }
    #[test]
    fn existing_boarding_reservation_does_not_spend_the_same_aa_twice() {
        assert!(aa_conversion_preserves_floor(6,3,false));
        assert!(!aa_conversion_preserves_floor(6,2,false));
        assert!(aa_conversion_preserves_floor(6,2,true));
        assert!(!aa_conversion_preserves_floor(6,1,true));
    }
    #[test]
    fn air_cover_is_proactive_but_bounded() {
        assert_eq!(air_stock_target(1),0);
        assert_eq!(air_stock_target(2),1);
        assert_eq!(air_stock_target(4),2);
        assert_eq!(air_stock_target(9),3);
        assert_eq!(air_stock_target(100),6);
        assert!(dominant_due(6,4));
        assert!(!dominant_due(6,3));
    }
    #[test]
    fn mature_force_reserves_real_standoff_and_quality_roles() {
        assert!(!quality_due(3,0,true));
        assert!(quality_due(4,0,true));
        assert!(!quality_due(4,2,true));
        assert!(!quality_due(5,0,false));
        assert!(quality_due(6,0,false));
        assert!(!quality_due(6,2,false));
        assert!(quality_due(12,3,true));
    }
    #[test]
    fn retail_empty_ifv_and_flak_track_have_real_aa_but_grizzly_does_not() {
        let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules() else { return; };
        for id in ["FV","HTK","YTNK"] {
            assert!(fresh_aa(&rules,rules.object(id).unwrap())>=8,"{id}");
        }
        assert_eq!(fresh_aa(&rules,rules.object("MTNK").unwrap()),0);
        assert!(siege_range(&rules,rules.object("V3").unwrap())>=8);
        assert!(siege_range(&rules,rules.object("SREF").unwrap())>=8);
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v83_extra_siege_guns_need_a_live_screen() {
    assert!(siege_screen_sufficient(0,0));
    assert!(!siege_screen_sufficient(1,1));
    assert!(siege_screen_sufficient(2,1));
    assert!(!siege_screen_sufficient(5,3));
    assert!(siege_screen_sufficient(6,3));
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn u2_independent_engineering_does_not_wait_for_impossible_power_recovery() {
    assert!(engineering_procurement_allowed(false,false,false,false));
    assert!(engineering_procurement_allowed(false,false,true,false));
    assert!(!engineering_procurement_allowed(false,false,true,true));
    assert!(!engineering_procurement_allowed(true,false,true,false));
    assert!(!engineering_procurement_allowed(false,true,true,false));
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap011_naval_range_does_not_satisfy_ground_artillery_stock(){
    let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=LANDGUN\n1=SEAGUN\n[LANDGUN]\nStrength=300\nSpeed=5\nPrimary=Long\n[SEAGUN]\nStrength=300\nSpeed=5\nNaval=yes\nPrimary=Long\n[Long]\nDamage=60\nROF=30\nRange=10\nWarhead=Hit\nProjectile=Ground\n[Ground]\nAG=yes\nAA=no\nInviso=yes\n[Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )).expect("siege stock rules");
    let land=rules.object("LANDGUN").unwrap();
    let sea=rules.object("SEAGUN").unwrap();
    assert_eq!(siege_range(&rules,land),siege_range(&rules,sea));
    assert!(ground_siege_type(&rules,land));
    assert!(!ground_siege_type(&rules,sea));
}
