//! The brain's own economy: what the base builds, and in what order.
//!
//! This is **not** the retail AI's economy. `AI_EconomyStateMachine` and
//! `AI_Manage_Build_Queue` (`sim::ai_base_building`) run their credit cutoff
//! and their team accounting on `HouseClass` fields a human house never
//! fills, and a computer house is allowed money it has not earned. A house
//! this brain drives is a player's house: it earns what its harvesters
//! deliver and it pays what production charges. So the economy here is a
//! budget over the same two answers a player reads — the price
//! ([`Observation::cost_of`]) and whether the house may build it at all
//! ([`Observation::can_build`]) — and nothing is queued the wallet cannot
//! cover.
//!
//! The order is a player's, and it is written as one list rather than as
//! nested conditions, because it is the one thing about this brain a play test
//! can measure: power when the base is short of it, income, the barracks, one
//! war factory, the base's own defense, and only then throughput and tech.
//! Building types come from the `[AI]` lists in the rules (`BuildPower=`,
//! `BuildRefinery=`, `BuildBarracks=`, `BuildWeapons=`, `BuildRadar=`,
//! `BuildTech=`), so a mod's rules change what this builds without touching
//! VERA.
//!
//! The counts behind every question here come from [`super::census`], which
//! walks the house's objects once a frame; this module asks it rather than
//! walking the entity store a second time.
//!
//! Determinism: every count and every choice walks the rules' arrays and the
//! entity store in their own order, and every test is an integer comparison.

use std::collections::BTreeSet;

use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::prerequisite::{Prerequisite,PrerequisiteGroup as Group};
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::behavior::goal::Goal;
use crate::sim::control::brain::Outbox;
use crate::sim::control::intent::Intent;
use crate::sim::control::observation::Observation;
use crate::sim::control::placement::{PLACEMENT_ATTEMPTS, Placement};
use crate::sim::intern::InternedId;
use crate::sim::production::{CanBuild, ProductionCategory};

use super::AssistBrain;
use super::census::Census;
use super::plan::{self, Budget, Item};

/// Directional emplacements should face the enemy we have actually seen,
/// not the emptiest rear sector picked for factories and power plants. Last
/// sightings come only from Perception, never from hidden live enemies.
fn observed_defense_front(
    brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    type_id: InternedId, anchor: Option<(u16, u16)>,
) -> Option<((u16, u16), (u16, u16))> {
    let ty = obs.object_type(rules, type_id)?;
    if ty.wall||!(ty.is_base_defense||ty.bunker||ty.can_be_occupied){return None;}
    let guns=armament(rules,ty);
    let cover=ty.bunker||ty.can_be_occupied;
    if !cover&&!guns.anti_air&&!guns.anti_ground{return None;}
    let home=anchor.or(brain.census.base_cell)?;
    let compatible=|enemy:&ObjectType|{
        let air=crate::rules::combat_capability::UnitProfile::of(enemy).airborne_type;
        if cover&&!air{return true;}
        (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
            .any(|w|matches!(crate::rules::combat_capability::weapon_match(rules,w,enemy,air),
                crate::rules::combat_capability::WeaponMatch::Direct(_)
                    |crate::rules::combat_capability::WeaponMatch::Unmodeled(_)))
    };
    let current=obs.visible_enemy_entities().filter(|enemy|
        enemy.cell!=home&&obs.object_type(rules,enemy.type_id).is_some_and(compatible))
        .min_by_key(|e|(super::squared_distance(home,e.cell),e.entity_id)).map(|e|e.cell);
    let remembered=||brain.perception.enemies().into_iter()
        .filter(|e|e.cell!=home&&obs.object_type(rules,e.type_id).is_some_and(compatible))
        .min_by_key(|e|(super::squared_distance(home,e.cell),e.entity_id)).map(|e|e.cell);
    Some((home,current.or_else(remembered)?))
}

/// Retry after two seconds of movement/search time. A finished structure
/// remains paid for: congestion is not a reason to AbandonProduction.
const SITE_RETRY_FRAMES: u64 = 30;
/// The board suppresses identical intents for 15 frames. Do not advance to
/// the next site every frame while the previous placement has not had time
/// to execute. The next probe is one frame past the board's deduplication.
const SITE_PLACEMENT_SETTLE_FRAMES: u64 =
    crate::sim::control::board::INTENT_ISSUE_COOLDOWN + 1;
/// A congested foundation needs actual movement, not an immediate second
/// placement click. Retry Scatter at a slower cadence; abandon a stalled
/// candidate after twelve seconds, without discarding the completed product.
const SITE_CLEAR_RETRY_FRAMES: u64 = 30;
const SITE_CLEAR_TIMEOUT_FRAMES: u64 = 180;
/// Clear a building site ahead of ordinary movement, but not ahead of
/// dodging, kiting or fighting for the unit's life.
const SITE_CLEAR_RANK: u8 = 5;
/// Re-probe an impossible site after ten seconds, or sooner when normal
/// placement candidates are available again during a ready-product retry.
const SITE_PREFLIGHT_RETRY_FRAMES: u64 = 150;
const WALL_SITE_TIMEOUT_FRAMES: u64 = 450;
const WALL_REORDER_COOLDOWN: u64 = 900;

/// Tracks the native product of a wall requested on an idle Defense strip.
/// Manually queued walls and replacement products have no cancellation lease.
#[derive(Debug)]
pub(super) struct WallBuild {
    pub(super) type_id: InternedId,
    entity_id: Option<u64>,
    ready_since: Option<u64>,
    // Diagnostic only; the original cancellation/lease policy is unchanged.
    release_requested_at: Option<u64>,
}

fn observe_wall_build(brain: &mut AssistBrain, obs: &Observation<'_>) {
    let Some(wall) = brain.wall_build.as_mut() else { return; };
    let line = obs.factory_line(ProductionCategory::Defense);
    let product = line.and_then(|line| {
        (line.product == Some(wall.type_id) && line.queued == 0)
            .then_some(line.product_entity).flatten()
    });
    match product {
        Some(id) if wall.entity_id.is_none_or(|held| held == id) => wall.entity_id = Some(id),
        _ => {
            if let Some(requested_at) = wall.release_requested_at {
                // Lease loss is not necessarily cancellation: a player can
                // queue another item, or the factory can be destroyed. Log the
                // actual held product and line, not an inferred refund.
                let product_departed = wall.entity_id != line.and_then(|line| line.product_entity);
                log::info!("auto play: site_release_observed tick={} requested_at={requested_at} entity={:?} product_departed={product_departed} line={line:?} credits={}",
                    obs.tick(), wall.entity_id, obs.credits());
            }
            brain.wall_build = None;
        }
    }
}

fn release_stalled_wall(
    brain: &mut AssistBrain, obs: &Observation<'_>, type_id: InternedId, out: &mut Outbox,
) -> bool {
    let Some(wall) = brain.wall_build.as_mut().filter(|wall| {
        wall.type_id == type_id && wall.entity_id.is_some()
    }) else { return false; };
    let now = obs.tick();
    let Some(since) = wall.ready_since else { return false; };
    if now.saturating_sub(since) < WALL_SITE_TIMEOUT_FRAMES
        || obs.has_pending_production_commands()
    {
        return false;
    }
    // ABANDON uses the native lifecycle for refunds and releases the strip
    // only when the held object actually goes away (0x004FAA10/0x004C9FF0).
    out.intent(Intent::CancelProduction { type_id, all: false });
    wall.release_requested_at.get_or_insert(now);
    brain.wall_order_after = now.saturating_add(WALL_REORDER_COOLDOWN);
    log::info!("auto play: site_release tick={now} type={type_id} entity={:?} ready_frames={} reason=wall-site-timeout",
        wall.entity_id, now.saturating_sub(since));
    true
}

/// The lifecycle of a *paid-for*, ready building. Waiting, clearing and
/// command delivery are different facts: the world does not move because the
/// brain submitted a click. One per building type, cleaned up when the ready
/// product disappears. This state survives frame boundaries and domain toggles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum SitePhase {
    #[default]
    Search,
    /// A candidate was found but our mobile units must leave its foundation.
    Clearing { cell: (u16, u16), since: u64 },
    /// One placement Intent entered L3; wait for the finished item to vanish
    /// before inferring failure and trying a *different* candidate.
    AwaitingPlacement { cell: (u16, u16) },
    /// No candidate is legal yet. A future MCV, wall removal or unit move can
    /// make an old map buildable; a ready product is never automatically sold.
    WaitingForSpace,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SiteJob {
    attempt: u32,
    retry_at: u64,
    phase: SitePhase,
}

impl SiteJob {
    fn ready(&self, now: u64) -> bool {
        now >= self.retry_at
    }

    fn submitted(&mut self, cell: (u16, u16), now: u64) {
        self.phase = SitePhase::AwaitingPlacement { cell };
        self.retry_at = now.saturating_add(SITE_PLACEMENT_SETTLE_FRAMES);
    }

    /// L2 rejected the click before it reached the simulation: its site has
    /// *not* failed. Repeat that candidate after a short budget backoff.
    pub(super) fn refused(&mut self, cell: (u16, u16), now: u64) {
        if matches!(self.phase, SitePhase::AwaitingPlacement { cell: proposed } if proposed == cell) {
            self.phase = SitePhase::Search;
            self.retry_at = now.saturating_add(SITE_PLACEMENT_SETTLE_FRAMES);
        }
    }

    fn advance(&mut self, now: u64) {
        self.attempt = (self.attempt + 1) % PLACEMENT_ATTEMPTS;
        self.phase = SitePhase::Search;
        self.retry_at = if self.attempt == 0 {
            now.saturating_add(SITE_RETRY_FRAMES)
        } else {
            now
        };
    }

    fn clear(&mut self, cell: (u16, u16), now: u64) {
        self.phase = SitePhase::Clearing { cell, since: now };
        self.retry_at = now.saturating_add(SITE_CLEAR_RETRY_FRAMES);
    }

    fn retried_clear(&mut self, now: u64) {
        self.retry_at = now.saturating_add(SITE_CLEAR_RETRY_FRAMES);
    }

    fn no_space(&mut self, now: u64) {
        self.attempt = 0;
        self.phase = SitePhase::WaitingForSpace;
        self.retry_at = now.saturating_add(SITE_PREFLIGHT_RETRY_FRAMES);
    }
}

/// Native admission belongs in candidate selection, not just in the final
/// queue gate. A temporarily blocked type must not hide the rest of its list.
fn available_structure(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    ty:&ObjectType,id:InternedId)->bool {
    ty.category==ObjectCategory::Building
        && obs.can_build(rules,ty,true)==CanBuild::Yes
        && obs.has_producer(rules,ty)
        && !obs.in_production(rules,id)
        && !obs.intent_on_cooldown(&Intent::QueueProduction{type_id:id})
        && (!ty.power.is_negative()||!obs.power_blackout_active())
        && brain.site_preflight_after.get(&id).is_none_or(|at|obs.tick()>=*at)
        && brain.research_retry_after.get(&id).is_none_or(|at|obs.tick()>=*at)
        && !(ty.power>0&&brain.grid_settle.is_some())
}

fn core_role(rules:&RuleSet,ty:&ObjectType,group:Group)->bool {
    ty.category==ObjectCategory::Building&&match group {
        Group::Power=>ty.power>0,
        Group::Proc=>ty.resource_destination,
        Group::Barracks=>ty.factory_type()==Some(FactoryType::InfantryType),
        Group::Factory=>ty.factory_type()==Some(FactoryType::UnitType)&&!ty.naval
            &&!rules.shipyard_types.iter().any(|name|name==&ty.id),
        Group::Radar|Group::Tech=>true,
    }
}

/// Keep the native [AI] preference order. If those types cannot be bought,
/// inspect the actual resolved prerequisite group's building alternatives.
/// A RADAR provider is not inferred merely from the displayed radar flag.
pub(super) fn available_core<'r>(rules:&'r RuleSet,obs:&Observation<'_>,names:&[String],
    group:Group,available:&impl Fn(&ObjectType,InternedId)->bool)
    ->Option<(&'r ObjectType,InternedId)> {
    let group_names=rules.prerequisite_list(group).iter().filter_map(|entry|{
        let Prerequisite::Building(index)=*entry else{return None;};
        rules.type_array_at(ObjectCategory::Building,index).map(|ty|ty.id.as_str())
    });
    names.iter().map(String::as_str).chain(group_names).find_map(|name|{
        let ty=rules.object(name)?;
        let id=obs.type_id(name)?;
        // A generic prerequisite alternate need not provide the actual
        // production/economic role. Do not buy a token prerequisite as a factory.
        let role_ok=core_role(rules,ty,group);
        (role_ok&&obs.can_build(rules,ty,true)==CanBuild::Yes
            &&obs.has_producer(rules,ty)&&available(ty,id)).then_some((ty,id))
    })
}

pub(super) fn owned_core(rules:&RuleSet,obs:&Observation<'_>,census:&Census,
    names:&[String],group:Group)->usize {
    let mut ids:BTreeSet<_>=names.iter().filter_map(|name|{
        let ty=rules.object(name)?;
        core_role(rules,ty,group).then(||obs.type_id(name)).flatten()
    }).collect();
    for entry in rules.prerequisite_list(group){
        if let Prerequisite::Building(index)=*entry
            &&let Some(ty)=rules.type_array_at(ObjectCategory::Building,index)
            &&core_role(rules,ty,group)
            &&let Some(id)=obs.type_id(&ty.id){ids.insert(id);}
    }
    ids.into_iter().map(|id|census.type_count(id)).sum()
}

fn funded_opening(free:i32,barracks:i32,refinery:i32,extra_power:i32)->bool {
    barracks>0&&refinery>0&&extra_power>=0
        && free>=barracks.saturating_mul(3).saturating_add(refinery.saturating_mul(2))
            .saturating_add(extra_power)
}

/// Experimental funded early infantry line. The price of the first refinery,
/// another refinery-sized contingency and two barracks prices of working cash
/// remain available; actual prices, not a fixed 10K starting-wallet rule.
fn funded_barracks<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    budget:&Budget)->Option<plan::Chosen<'r>> {
    if !super::barracks_first_enabled()||obs.tick()>2700||brain.census.yards==0
        ||brain.census.refineries>0||brain.census.harvesters>0
        ||owned_core(rules,obs,&brain.census,&rules.build_barracks_types,Group::Barracks)>0
        ||owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory)>0
        ||brain.census.line(ProductionCategory::Building).busy()
        ||plan::power_short(rules,obs,&brain.census)||obs.power_blackout_active()
        ||!brain.director.permits_build(Item::Barracks){return None;}
    let legal=|ty:&ObjectType,id|available_structure(brain,rules,obs,ty,id);
    let (barracks,type_id)=available_core(rules,obs,&rules.build_barracks_types,Group::Barracks,&legal)?;
    let (refinery,_)=available_core(rules,obs,&rules.build_refinery_types,Group::Proc,&legal)?;
    // A rich opening is not an excuse to put the grid into deficit. If both
    // consumers need additional power, include a genuinely legal generator.
    let draw=barracks.power.min(0).saturating_add(refinery.power.min(0));
    let extra=if plan::power_deficit(rules,obs,&brain.census,draw)>0 {
        let (ty,_)=available_core(rules,obs,&rules.build_power_types,Group::Power,&legal)?;
        obs.cost_of(rules,ty).max(0)
    }else{0};
    if plan::power_deficit(rules,obs,&brain.census,barracks.power.min(0))>0
        ||!funded_opening(budget.free,obs.cost_of(rules,barracks),obs.cost_of(rules,refinery),extra){return None;}
    Some(plan::Chosen{step:None,item:Item::Barracks,ty:barracks,type_id})
}

const GRID_SETTLE_LIMIT:u64=180;
const RESEARCH_WAIT_LIMIT:u64=900;
const RESEARCH_RETRY_LIMIT:u64=900;

#[derive(Debug,Clone,Copy)]
pub(super) struct GridSettle{
    type_id:InternedId,
    cell:(u16,u16),
    before:i32,
    until:u64,
}

fn generator_placement(rules:&RuleSet,obs:&Observation<'_>,out:&Outbox)->Option<GridSettle>{
    out.intents.iter().find_map(|intent|match intent{
        Intent::PlaceBuilding{type_id,cell}=>obs.object_type(rules,*type_id)
            .filter(|ty|ty.category==ObjectCategory::Building&&ty.power>0)
            .map(|_|GridSettle{type_id:*type_id,cell:*cell,before:obs.power_output(),
                until:obs.tick().saturating_add(GRID_SETTLE_LIMIT)}),
        _=>None,
    })
}

fn generator_placement_pending(rules:&RuleSet,obs:&Observation<'_>,out:&Outbox)->bool{
    generator_placement(rules,obs,out).is_some()
}

fn grid_still_settling(now:u64,until:u64,standing:bool,constructing:bool,
    before:i32,output:i32)->bool{
    standing&&now<until&&(constructing||output<=before)
}

fn observe_grid(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let Some(job)=brain.grid_settle else{return;};
    // Verify the specific live owned footprint, not a proposed or finished
    // queue product. Destruction/refusal releases the wait immediately.
    let standing=obs.own_entities().find(|e|e.type_id==job.type_id&&e.cell==job.cell
        &&e.health>0&&obs.object_type(rules,e.type_id).is_some_and(|ty|ty.power>0));
    let constructing=standing.as_ref().is_some_and(|e|obs.building_under_construction(e.entity_id));
    if standing.is_none()&&obs.has_pending_production_commands()&&obs.tick()<job.until{return;}
    if !grid_still_settling(obs.tick(),job.until,standing.is_some(),constructing,job.before,obs.power_output()){
        log::info!("auto play: ap020r5b_grid_end tick={} type={} standing={} constructing={} before={} output={} expired={}",
            obs.tick(),job.type_id,standing.is_some(),constructing,job.before,obs.power_output(),obs.tick()>=job.until);
        brain.grid_settle=None;
    }
}

fn first_core(rules:&RuleSet,obs:&Observation<'_>,census:&Census,item:Item)->bool{
    match item{
        Item::Refinery=>census.refineries==0,
        Item::Barracks=>owned_core(rules,obs,census,&rules.build_barracks_types,Group::Barracks)==0,
        Item::Weapons=>owned_core(rules,obs,census,&rules.build_weapons_types,Group::Factory)==0,
        _=>false,
    }
}

/// A verified generator is coming online. Permit a native-legal FIRST
/// essential consumer whose draw fits the conservative commissioned capacity,
/// provided no live brownout exists. This does not change the power meter or
/// native CanBuild; it only avoids a speculative second-plant substitution.
fn grid_can_wait_for_core(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    item:Item,ty:&ObjectType)->bool{
    let Some(job)=brain.grid_settle else{return false;};
    if !first_core(rules,obs,&brain.census,item)||obs.power_blackout_active()
        ||obs.power_balance()<0{return false;}
    let Some(plant)=obs.object_type(rules,job.type_id)else{return false;};
    let Some(entity)=obs.own_entities().find(|e|e.type_id==job.type_id&&e.cell==job.cell&&e.health>0)
        else{return false;};
    let capacity=i64::from(plant.power.max(0))*i64::from(entity.health.min(plant.strength.max(1)))
        /i64::from(plant.strength.max(1));
    let future=i64::from(job.before).saturating_add(capacity).max(i64::from(obs.power_output()));
    let draw=i64::from(plan::planned_drain(rules,obs,&brain.census))
        .saturating_add(i64::from(ty.power.saturating_neg().max(0)));
    future>=draw
}

fn settling_core<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>)
    ->Option<plan::Chosen<'r>>{
    for (item,names,group) in [
        (Item::Refinery,&rules.build_refinery_types,Group::Proc),
        (Item::Barracks,&rules.build_barracks_types,Group::Barracks),
        (Item::Weapons,&rules.build_weapons_types,Group::Factory),
    ]{
        if !first_core(rules,obs,&brain.census,item)||!brain.director.permits_build(item){continue;}
        if let Some((ty,type_id))=available_core(rules,obs,names,group,&|ty,id|
            available_structure(brain,rules,obs,ty,id)
            &&grid_can_wait_for_core(brain,rules,obs,item,ty)){
            return Some(plan::Chosen{step:None,item,ty,type_id});
        }
    }
    None
}

/// One frame's base spending: take what is finished out of the yard and start
/// the next structure. The production lines are
/// [`super::composition::fill_lines`]' job.
pub(super) fn spend(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    budget: &Budget,
    out: &mut Outbox,
) {
    observe_wall_build(brain, obs);
    // A player who disabled Production did not authorize the building planner
    // to borrow Forces and Scatter the player's tanks while the yard is off.
    if !obs.production_enabled() {
        return;
    }
    observe_grid(brain,rules,obs);
    refresh_research_wait(brain,rules,obs);
    report_tech_frontier(brain,rules,obs);
    place_finished(brain, rules, obs, out);
    let placed_generator=generator_placement(rules,obs,out);
    if let Some(job)=placed_generator{
        brain.grid_settle=Some(job);
        log::info!("auto play: ap020r5b_grid_start tick={} type={} cell={:?} before={} until={}",
            obs.tick(),job.type_id,job.cell,job.before,job.until);
    }
    if brain.director.field_operation() {
        brain.yard_reserve=0;
        brain.quality_reserve=0;
        brain.research_bank.interrupt(obs.tick());
        brain.quality_bank.interrupt(obs.tick());
        brain.income_bank.interrupt(obs.tick());
        brain.expansion_bank.interrupt(obs.tick());
        return;
    }
    if obs.has_pending_production_commands() { return; }
    brain.yard_reserve=0;
    if placed_generator.is_some(){return;}
    if brain.grid_settle.is_some(){
        // Do not block the native first economy/production chain while the
        // meter catches up. Optional construction waits; mobile purchases
        // still run in the existing composition owner after spend returns.
        brain.research_bank.interrupt(obs.tick());
        brain.quality_reserve=0;
        if !brain.census.line(ProductionCategory::Building).busy()
            && let Some(choice)=settling_core(brain,rules,obs){
            log::info!("auto play: ap020r5b_grid_core tick={} type={}",obs.tick(),choice.ty.id);
            build_next(brain,rules,obs,budget,out,Some(choice));
        }
        return;
    }
    // Preserve a previously selected advanced unit against optional building
    // spending. Real power, income and production recovery still outrank it.
    brain.quality_reserve = super::composition::prior_quality_reserve(brain,rules,obs);
    super::investment::observe(brain,rules,obs,budget);
    if brain.quality_reserve == 0 { brain.quality_bank.interrupt(obs.tick()); }
    if let Some(choice)=funded_barracks(brain,rules,obs,budget){
        build_next(brain,rules,obs,budget,out,Some(choice));
        if plan::line_proposed(rules,obs,out,ProductionCategory::Building){
            log::info!("auto play: ap020_funded_barracks tick={} free={}",obs.tick(),budget.free);
            queue_defense_in_parallel(brain,rules,obs,budget,out);return;
        }
    }
    if brain.census.yards>0&&brain.census.refineries==0
        &&!brain.census.line(ProductionCategory::Building).busy()
        &&!plan::power_short(rules,obs,&brain.census)
        &&let Some((ty,type_id))=available_core(rules,obs,&rules.build_refinery_types,Group::Proc,
            &|ty,id|available_structure(brain,rules,obs,ty,id)){
        brain.quality_reserve=0;
        brain.quality_bank.interrupt(obs.tick());
        build_next(brain,rules,obs,budget,out,Some(plan::Chosen{step:None,item:Item::Refinery,ty,type_id}));
        if plan::line_proposed(rules,obs,out,ProductionCategory::Building)||brain.yard_reserve>0{
            queue_defense_in_parallel(brain,rules,obs,budget,out);return;
        }
    }
    if brain.census.yards>0&&brain.census.refineries>0&&brain.census.harvesters>0
        &&owned_core(rules,obs,&brain.census,&rules.build_barracks_types,Group::Barracks)==0
        &&owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory)==0
        &&!brain.census.line(ProductionCategory::Building).busy()
        &&!plan::power_short(rules,obs,&brain.census)
        &&brain.director.permits_build(Item::Barracks)
        &&let Some((ty,type_id))=available_core(rules,obs,&rules.build_barracks_types,Group::Barracks,
            &|ty,id|available_structure(brain,rules,obs,ty,id)&&obs.cost_of(rules,ty)<=budget.free){
        build_next(brain,rules,obs,budget,out,Some(plan::Chosen{step:None,item:Item::Barracks,ty,type_id}));
        if plan::line_proposed(rules,obs,out,ProductionCategory::Building){
            queue_defense_in_parallel(brain,rules,obs,budget,out);return;
        }
    }
    // One serviced income chain must lead to a real vehicle factory,
    // before optional income expansion can buy a second/third bay.
    if brain.census.yards>0 && brain.census.refineries>0 && brain.census.harvesters>0
        && owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory)==0
        && !plan::power_short(rules,obs,&brain.census)
        && !brain.census.line(ProductionCategory::Building).busy()
        && let Some((ty,type_id))=available_core(rules,obs,&rules.build_weapons_types,Group::Factory,
            &|ty,id|available_structure(brain,rules,obs,ty,id))
    {
        brain.income_bank.interrupt(obs.tick());
        brain.expansion_bank.interrupt(obs.tick());
        brain.research_bank.interrupt(obs.tick());
        brain.quality_bank.interrupt(obs.tick());
        brain.quality_reserve=0;
        build_next(brain,rules,obs,budget,out,Some(plan::Chosen {
            step:None,item:Item::Weapons,ty,type_id}));
        if plan::line_proposed(rules,obs,out,ProductionCategory::Building)||brain.yard_reserve>0{
            queue_defense_in_parallel(brain,rules,obs,budget,out);return;
        }
    }
    // Any house may hold a finite treasury with a small fielded army.
    // A poor trailing income sample must not make a fully paid first lab
    // impossible. The shared wallet protects the next basic miner and tank.
    // Use the existing placement/preflight and construction funnel.
    if acquire_standoff_capability(brain,rules,obs,budget,out) {
        queue_defense_in_parallel(brain,rules,obs,budget,out);return;
    }
    if foundation_tech(brain,rules,obs,budget,out) {
        queue_defense_in_parallel(brain,rules,obs,budget,out);return;
    }
    if funded_milestone(brain,rules,obs,budget,out){
        queue_defense_in_parallel(brain,rules,obs,budget,out);return;
    }
    // Protect one additional productive miner before competing optional
    // expansion/research/repair infrastructure. Composition owns the buy.
    if let Some(price)=super::composition::basic_miner_floor(brain,rules,obs)
        && !brain.director.under_attack_now()
        && !plan::power_short(rules,obs,&brain.census)
        && budget.free>=price
    {
        brain.income_bank.interrupt(obs.tick());
        brain.expansion_bank.interrupt(obs.tick());
        brain.research_bank.interrupt(obs.tick());
        brain.quality_bank.interrupt(obs.tick());
        brain.quality_reserve=0;
        queue_defense_in_parallel(brain,rules,obs,&budget.reserving(price),out);
        return;
    }
    // Existing optional development/income banks yield to the ground
    // screen. Core power/first infrastructure and genuine home defence
    // still use their native build path. This is a phase in the existing
    // allocator, not an extra independent budget.
    if let Some(floor)=super::composition::core_armour_floor(brain,rules,obs)
        .filter(|floor|budget.without_reserve(obs.credits()).free>=*floor
            || budget.income.is_none_or(|rate|rate>0))
        && !plan::power_short(rules,obs,&brain.census)
        && owned_core(rules,obs,&brain.census,&rules.build_barracks_types,Group::Barracks)>0
    {
        brain.income_bank.interrupt(obs.tick());
        brain.expansion_bank.interrupt(obs.tick());
        brain.research_bank.interrupt(obs.tick());
        brain.quality_bank.interrupt(obs.tick());
        brain.quality_reserve=0;
        brain.plan_hold=None;
        let defense_budget=if brain.director.under_attack_now() {*budget}
            else {budget.reserving(floor)};
        queue_defense_in_parallel(brain,rules,obs,&defense_budget,out);
        return;
    }
    // A legal, justified economic investment can displace optional research
    // rather than waiting until a superweapon reservation has expired.
    if income_investment(brain,rules,obs,budget,out){
        brain.expansion_bank.interrupt(obs.tick());
        queue_defense_in_parallel(brain,rules,obs,budget,out);
        return;
    }
    if invest_second_base(brain,rules,obs,budget,out){
        queue_defense_in_parallel(brain,rules,obs,budget,out);return;
    }
    if v89_development(brain,rules,obs,budget,out) {
        queue_defense_in_parallel(brain,rules,obs,budget,out);return;
    }
    if !brain.census.line(ProductionCategory::Building).busy()
        && let Some(choice)=proactive_strike_step(brain,rules,obs,budget) {
        build_next(brain,rules,obs,budget,out,Some(choice));
        if plan::line_proposed(rules,obs,out,ProductionCategory::Building)
            ||brain.yard_reserve>0 {
            queue_defense_in_parallel(brain,rules,obs,budget,out);
            return;
        }
    }
    build_next(brain, rules, obs, budget, out, None);
    // An optional research plan which did not hold any money this frame has
    // been completed or displaced, not silently renewed on its next visit.
    if brain.yard_reserve == 0 { brain.research_bank.interrupt(obs.tick()); }
    if brain.yard_reserve>0 {
        brain.quality_bank.interrupt(obs.tick());
        brain.quality_reserve=0;
    }
    // Native Building and Defense factories are independent. The main build
    // choice must not make the second strip look busy (or vice versa).
    // An existing two-tower defensive screen permits gradual protection of
    // actual `ProtectWithWall=` sites. Queue it *before* the generic second
    // strip's endless tower request, or the wall strip can never run at all.
    queue_defense_in_parallel(brain,rules,obs,budget,out);
    queue_safe_walls(brain,rules,obs,budget,out);
    // Expansion has its own bounded appointment before optional spending.
    // Do not reserve a second, conflicting amount after the build pass.
}

/// Only the first legal tech stage, only paid from real uncommitted
/// funds. No speculative income projection and no map/type-name whitelist.
fn foundation_reserve(truck:i32,armour:i32,urgent:bool)->i32 {
    if urgent {truck.saturating_add(armour)}
    else {truck.saturating_mul(2).saturating_add(armour.saturating_mul(3))}
}

/// Only the fully resolved, direct-building conjunction is interpreted here.
/// Alternate groups, custom/nested prerequisites and overrides are deliberately
/// left to native admission. Repeated mentions of one missing building are
/// not multiple missing requirements.
fn single_missing_direct(reqs:&[Prerequisite],owned:impl Fn(i32)->Option<bool>)->Option<i32>{
    let mut missing=None;
    for req in reqs {
        let Prerequisite::Building(index)=*req else{return None;};
        if !owned(index)? {
            if missing.is_some_and(|old|old!=index){return None;}
            missing=Some(index);
        }
    }
    missing
}

/// Conservative direct-ground weapon evidence, not a new combat model.
/// Complex passenger, spawned and conditional weapons remain with their
/// existing specialist owners; never infer fire from an unmodeled effect.
fn prospective_ground_range(rules:&RuleSet,ty:&ObjectType,target:&ObjectType)->Option<i32>{
    use crate::rules::combat_capability::{weapon_match,WeaponMatch};
    if ty.naval||ty.gunner||ty.open_topped||ty.spawns.is_some()
        ||ty.jumpjet||ty.balloon_hover||ty.speed<=0{return None;}
    let count=ty.weapon_record_count();
    if count==0||count>8{return None;}
    let mut name:Option<&str>=None;
    for slot in 0..count{
        let Some(w)=ty.weapon_at(slot).and_then(|name|rules.weapon(name))else{continue;};
        if w.never_use{continue;}
        if name.is_some_and(|old|old!=w.id.as_str()){return None;}
        name=Some(w.id.as_str());
    }
    let weapon=rules.weapon(name?)?;
    match weapon_match(rules,weapon,target,false){
        WeaponMatch::Direct(fire) if fire.volley_milli>0=>{
            let reach=super::siege_counter::max_range_cells(weapon);
            (reach>=8).then_some(reach)
        }
        _=>None,
    }
}

fn ground_standoff_witness(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,
    producer:u64,at:(u16,u16),reach:i32,danger:i32,
    guns:&[super::safety::Envelope])->bool{
    let ring=reach.saturating_sub(1).min(24);
    if !obs.has_zone_grid()||ring<=danger{return false;}
    let entries=super::orders::building_perimeter(rules,obs,producer);
    // Cardinal posts only: do not mistake a diagonal approximation for
    // native Euclidean range. No negative sample proves global disconnection.
    [(ring,0),(-ring,0),(0,ring),(0,-ring)].into_iter().any(|(dx,dy)|{
        let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),
            u16::try_from(i32::from(at.1)+dy))else{return false;};
        let post=(x,y);
        obs.is_cell_visible(x,y)&&obs.is_ground_walkable(x,y)
            &&entries.iter().any(|&from|
                (ty.immune_to_psionics||super::safety::safe_leg(guns,from,post,false))
                &&obs.can_reach(ty.movement_zone,from,post))
    })
}

fn capability_affordable(free:i32,operating:i32,facility:i32,unit:i32)->bool{
    facility>0&&unit>0&&operating>=0
        &&i64::from(free)>=i64::from(operating)+i64::from(facility)+i64::from(unit)
}

/// R4 narrow, demand-driven supplement to the ordinary tech path.
/// A currently usable capability cancels speculative research. A missing
/// specific facility is not satisfied merely by owning a different TECH
/// provider. The proposed purchase itself must already be native-legal.
/// This does not assert that a blocked future unit will become legal: map
/// restrictions and complex prerequisites may still prevent it.
fn acquire_standoff_capability(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    budget:&Budget,out:&mut Outbox)->bool{
    let now=obs.tick();
    if now%30!=0||budget.free<=0
        ||brain.census.line(ProductionCategory::Building).busy()
        ||plan::line_proposed(rules,obs,out,ProductionCategory::Building)
        ||!obs.forces_enabled()||!obs.production_enabled()||!obs.has_zone_grid()
        ||brain.director.field_operation()||brain.director.under_attack_now()
        ||brain.director.recovering_income()||brain.director.recovering_under_fire()
        ||brain.director.rebuilding_force()||brain.mobilization.active()
        ||obs.power_blackout_active()||plan::power_short(rules,obs,&brain.census)
        ||brain.census.yards==0||brain.census.refineries==0||brain.census.harvesters==0
        ||!brain.census.harvesters_served()||brain.quality_reserve>0
        ||super::composition::healthy_ground_hulls(brain,rules,obs)<2
        ||brain.census.available_ground_fighters(rules,obs)<4
        ||owned_core(rules,obs,&brain.census,&rules.build_barracks_types,Group::Barracks)==0
        ||owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory)==0
        ||super::composition::local_air_emergency(brain,rules,obs,budget.free)
    {return false;}
    let Some(level)=obs.tech_level()else{return false;};
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut obstacles:Vec<_>=visible.iter().copied().filter(|e|
        obs.object_type(rules,e.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Building
            &&super::siege_counter::dangerous_battery(rules,ty))
        &&obs.visible_enemy_building_operational(rules,e.entity_id)
        &&!obs.visible_enemy_invulnerable(e.entity_id)
        &&!super::orders::active_capture_prize(brain,rules,obs,*e)
        &&(brain.asset_ops.clearance_gun(e.entity_id)
            ||brain.census.near_controllable_combat(e.cell,20)
            ||brain.push_target.is_some_and(|(_,_,at)|
                super::advance::cell_distance(at,e.cell)<=24))).collect();
    obstacles.sort_unstable_by_key(|e|(
        !brain.asset_ops.clearance_gun(e.entity_id),
        super::tactics::actor_control_reach(rules,obs,e.entity_id).is_none(),e.entity_id));
    let n=obstacles.len();
    if n==0{return false;}
    // Keep reviews bounded. No truncated candidate set is proof of an
    // absent capability; the normal plan remains available.
    obstacles.rotate_left(((now/30) as usize).wrapping_mul(2)%n);
    let guns=brain.safety.control_envelopes();
    let basic_miner=harvester(rules,obs).filter(|(ty,_)|
        obs.can_build(rules,ty,true)==CanBuild::Yes&&obs.has_producer(rules,ty))
        .map_or(0,|(ty,_)|obs.cost_of(rules,ty).max(0));
    let basic_armour=super::economy::line_vehicle_floor(rules,obs).unwrap_or(0);
    let operating=foundation_reserve(basic_miner,basic_armour,true);
    for e in obstacles.into_iter().take(2){
        let Some(target)=obs.object_type(rules,e.type_id)else{continue;};
        let danger=super::tactics::actor_reach(rules,obs,e.entity_id)
            .max(super::tactics::actor_control_reach(rules,obs,e.entity_id).unwrap_or(0))
            .saturating_add(1);
        let mut best=None;
        let mut examined=0usize;
        let mut available_now=false;
        let mut truncated=false;
        for (ty,id) in all_class_types(rules,obs,ObjectCategory::Vehicle){
            if !declared_tech_allowed(Some(level),ty.tech_level)||ty.spawned||ty.harvester
                ||ty.resource_gatherer||ty.speed<=0{continue;}
            let potential=if ty.naval{
                let fire=crate::rules::combat_capability::maritime_fire(rules,ty,target,false);
                (fire.output90_milli>0&&fire.reach_cells>=12).then_some(fire.reach_cells)
            }else{prospective_ground_range(rules,ty,target)};
            let Some(reach)=potential.filter(|r|r.saturating_sub(1)>danger)else{continue;};
            if super::census::Traits::of(rules,ty).suicide
                ||super::orders::ferry_mode(rules,ty).is_some()
                ||!house_owns(rules,obs,ty){continue;}
            examined+=1;
            if examined>24{truncated=true;break;}
            // A matching owned or queued type is positive stock evidence,
            // not proof that its current location is safe/reachable. Yield
            // to the existing operational and production recovery owners.
            if brain.census.type_count(id)>0||obs.in_production(rules,id){
                available_now=true;break;
            }
            // A native producer must exist already. This pass does not
            // purchase a speculative shipyard or invent a producer chain.
            let Some(producer)=obs.current_producer(rules,ty)else{continue;};
            let connected=||if ty.naval{
                super::naval::prospective_shore_range(rules,obs,ty,producer,target,e.cell,danger,&guns)
                    .is_some_and(|r|r.saturating_sub(1)>danger)
            }else{ground_standoff_witness(rules,obs,ty,producer,e.cell,reach,danger,&guns)};
            if obs.can_build(rules,ty,true)!=CanBuild::No{
                if connected(){available_now=true;break;}
                continue;
            }
            // Do not interpret the absence of CanBuild as a prerequisite
            // reason unless the explicit direct requirement is also missing.
            if !ty.prerequisite_override.is_empty(){continue;}
            let Some(index)=single_missing_direct(&ty.prerequisite,|index|{
                let facility=rules.type_array_at(ObjectCategory::Building,index)?;
                let fid=obs.type_id(&facility.id)?;
                Some(brain.census.type_count(fid)>0)
            })else{continue;};
            let Some(facility)=rules.type_array_at(ObjectCategory::Building,index)else{continue;};
            let Some(fid)=obs.type_id(&facility.id)else{continue;};
            // A specifically required RADAR provider may also be an
            // aircraft factory. Recognize the native direct group member,
            // not merely the display flag or another country's radar.
            let radar=rules.build_radar_types.iter().any(|name|name==&facility.id)
                ||rules.prerequisite_list(Group::Radar).iter().any(|r|
                    matches!(r,Prerequisite::Building(i) if *i==index));
            let radar_factory=radar&&facility.factory_type()==Some(FactoryType::AircraftType);
            // This is a bounded technology purchase, not another yard,
            // economy, power, wall or arbitrary production-factory planner.
            if !declared_tech_allowed(Some(level),facility.tech_level)||facility.wall
                ||facility.build_const_eligible()||facility.resource_destination
                ||facility.power>0||(facility.factory_type().is_some()&&!radar_factory)
                ||crate::sim::production::category_for_object(facility)!=ProductionCategory::Building
                ||!research_admissible(brain,rules,obs,budget,facility,fid)
                ||obs.ready_buildings().any(|r|r.type_id==fid)
            {continue;}
            let item=if radar{Item::Radar}else{Item::Tech};
            if !brain.director.permits_build(item)
                ||brain.research_bank.active(now).is_some_and(|old|old!=fid)
                ||plan::power_deficit(rules,obs,&brain.census,facility.power.min(0))>0
            {continue;}
            let price=obs.cost_of(rules,facility);
            let unit_price=obs.cost_of(rules,ty);
            if !capability_affordable(budget.free,operating,price,unit_price){continue;}
            let score=(price.saturating_add(unit_price),std::cmp::Reverse(reach),fid,id);
            // No inferior locked candidate can displace the incumbent;
            // only ask its route when it could actually win this selection.
            if best.as_ref().is_none_or(|(old,_,_,_)|score<*old)&&connected(){
                best=Some((score,plan::Chosen{step:None,item,ty:facility,type_id:fid},ty,unit_price));
            }
        }
        if available_now||truncated{continue;}
        let Some((_,chosen,unit,unit_price))=best else{continue;};
        let funds=budget.reserving(operating.saturating_add(unit_price));
        let old_bank=brain.research_bank;
        let old_hold=brain.plan_hold;
        let facility=chosen.ty.id.clone();
        build_next(brain,rules,obs,&funds,out,Some(chosen));
        if plan::line_proposed(rules,obs,out,ProductionCategory::Building){
            brain.income_bank.interrupt(now);
            brain.expansion_bank.interrupt(now);
            log::info!("auto play: ap020_capability_step tick={now} obstacle={} unit={} facility={facility} proposed=true",
                e.entity_id,unit.id);
            return true;
        }
        // A failed site preflight still keeps its native backoff, but no
        // additional research wallet survives a non-proposal.
        brain.yard_reserve=0;
        brain.research_bank=old_bank;
        brain.plan_hold=old_hold;
    }
    false
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap020_r4_direct_requirement_is_specific_and_bounded(){
    let req=[Prerequisite::Building(1),Prerequisite::Building(2),Prerequisite::Building(2)];
    assert_eq!(single_missing_direct(&req,|id|Some(id==1)),Some(2));
    assert_eq!(single_missing_direct(&req,|_|Some(false)),None);
    assert_eq!(single_missing_direct(&req,|_|Some(true)),None);
    assert_eq!(single_missing_direct(&req,|_|None),None);
    assert_eq!(single_missing_direct(&[],|_|Some(false)),None);
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap020_r4_capability_budget_covers_facility_and_future_unit(){
    assert!(capability_affordable(3200,1000,1200,1000));
    assert!(!capability_affordable(3199,1000,1200,1000));
    assert!(!capability_affordable(3200,1000,0,1000));
    assert!(!capability_affordable(3200,-1000,1200,1000));
    assert!(!capability_affordable(i32::MAX,i32::MAX,1,1));
}

fn foundation_tech(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    budget:&Budget,out:&mut Outbox)->bool {
    if brain.census.yards==0 || brain.census.refineries==0
        || brain.census.harvesters==0 || brain.director.field_operation()
        || brain.director.under_attack_now() || brain.director.recovering_income()
        || brain.director.recovering_under_fire() || obs.power_blackout_active()
        || plan::power_short(rules,obs,&brain.census)
        || owned_core(rules,obs,&brain.census,&rules.build_barracks_types,Group::Barracks)==0
        || owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory)==0
        || owned_core(rules,obs,&brain.census,&rules.build_tech_types,Group::Tech)>0
        || brain.census.available_ground_fighters(rules,obs)<4
        || brain.census.line(ProductionCategory::Building).busy()
        || plan::line_proposed(rules,obs,out,ProductionCategory::Building)
        || super::composition::local_air_emergency(brain,rules,obs,budget.free)
    {return false;}
    let truck=harvester(rules,obs).filter(|(ty,_)|
        obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty))
        .map_or(0,|(ty,_)|obs.cost_of(rules,ty).max(0));
    let armour=super::economy::line_vehicle_floor(rules,obs).unwrap_or(0);
    // A finite starting wallet funds the actual tech price AND a modest
    // protected operating reserve. Not another permanent savings bank.
    let urgent_siege=super::composition::healthy_ground_hulls(brain,rules,obs)>=2
        &&!super::composition::has_ground_siege(brain,rules,obs)
        &&super::siege_counter::local_obstruction(brain,rules,obs).is_some();
    // The existing screen can support the first siege unit. Do not defer
    // radar/lab indefinitely to fund more short-range hulls against control.
    let reserve=foundation_reserve(truck,armour,urgent_siege);
    let funds=budget.reserving(reserve);
    let legal=|ty:&ObjectType,id:InternedId|research_admissible(brain,rules,obs,&funds,ty,id)
        &&research_power_price(brain,rules,obs,ty.power).is_some_and(|power|
            obs.cost_of(rules,ty)>0&&funds.free>=obs.cost_of(rules,ty).saturating_add(power));
    let lab=class_types(rules,obs,ObjectCategory::Building).filter(|(ty,id)|
        rules.build_tech_types.iter().any(|name|*name==ty.id) && legal(ty,*id))
        .min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id))
        .or_else(||available_core(rules,obs,&rules.build_tech_types,Group::Tech,&legal));
    let chosen=lab.map(|(ty,type_id)|plan::Chosen{step:None,item:Item::Tech,ty,type_id})
        .or_else(||{
            if owned_core(rules,obs,&brain.census,&rules.build_radar_types,Group::Radar)>0 {return None;}
            class_types(rules,obs,ObjectCategory::Building)
                .filter(|(ty,id)|rules.build_radar_types.iter().any(|name|*name==ty.id)
                    && legal(ty,*id))
                .min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id))
                .or_else(||available_core(rules,obs,&rules.build_radar_types,Group::Radar,&legal))
                .map(|(ty,type_id)|plan::Chosen{step:None,item:Item::Radar,ty,type_id})
        });
    let Some(mut chosen)=chosen else{return false;};
    if !brain.director.permits_build(chosen.item) {return false;}
    let tech_price=obs.cost_of(rules,chosen.ty);
    if tech_price<=0||funds.free<tech_price{return false;}
    let objective=chosen.ty.id.clone();
    if plan::power_deficit(rules,obs,&brain.census,chosen.ty.power.min(0))>0 {
        let Some((ty,type_id))=research_generator(brain,rules,obs,chosen.ty.power)
        else{return false;};
        let power_price=obs.cost_of(rules,ty);
        if power_price<=0 || funds.free<tech_price.saturating_add(power_price) {return false;}
        chosen=plan::Chosen{step:None,item:Item::Power,ty,type_id};
    }
    let price=obs.cost_of(rules,chosen.ty);
    let name=chosen.ty.id.clone();
    let quality=brain.quality_reserve;
    brain.quality_reserve=0;
    build_next(brain,rules,obs,&funds,out,Some(chosen));
    if plan::line_proposed(rules,obs,out,ProductionCategory::Building) {
        brain.income_bank.interrupt(obs.tick());
        brain.expansion_bank.interrupt(obs.tick());
        brain.research_bank.interrupt(obs.tick());
        brain.quality_bank.interrupt(obs.tick());
        log::info!("auto play: stable_u1_tech tick={} type={name} objective={objective} cost={price} protected={reserve} free={}",
            obs.tick(),budget.free);
        true
    } else {
        brain.quality_reserve=quality;
        false
    }
}

/// With a genuinely usable ground force and serviced economy, reserve
/// for one missing native tech/first strike facility before another
/// optional expansion or high-quality unit. Use the existing finite
/// research appointment; no additional wallet or phantom order.
fn v89_development(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    budget:&Budget,out:&mut Outbox)->bool {
    if brain.director.under_attack_now() || brain.director.recovering_income()
        || brain.director.recovering_under_fire() || brain.director.rebuilding_force()
        || brain.mobilization.active()
        || obs.power_blackout_active() || plan::power_short(rules,obs,&brain.census)
        || brain.census.refineries==0 || brain.census.harvesters<2
        || !brain.census.harvesters_served()
        || brain.census.available_ground_fighters(rules,obs)<12
        || super::composition::healthy_ground_hulls(brain,rules,obs)<4
        || !budget.income.is_some_and(|rate|rate>=1200)
        || brain.census.line(ProductionCategory::Building).busy()
        || plan::line_proposed(rules,obs,out,ProductionCategory::Building)
        || brain.income_bank.active(obs.tick()).is_some()
        || super::composition::local_air_emergency(brain,rules,obs,budget.free)
    {return false;}
    let quality=brain.quality_reserve;
    // Unlike the existing tech appointment, a satellite is a surplus
    // intelligence investment. Check the actual quality reserve before
    // the development pass temporarily releases that wallet.
    let vision=proactive_vision_step(brain,rules,obs,budget);
    brain.quality_reserve=0;
    let choice=proactive_tech_step(brain,rules,obs,budget)
        .or(vision)
        .or_else(||proactive_strike_step(brain,rules,obs,budget)
            );
    let Some(chosen)=choice else {
        brain.quality_reserve=quality;return false;
    };
    let price=obs.cost_of(rules,chosen.ty);
    if budget.free<price/3 || brain.research_bank.active(obs.tick())
        .is_some_and(|id|id!=chosen.type_id)
        || !budget.income.is_some_and(|rate|
            i64::from(price)-i64::from(budget.free)<=i64::from(rate)*2)
    {
        brain.quality_reserve=quality;return false;
    }
    let kind=chosen.ty.id.clone();
    build_next(brain,rules,obs,budget,out,Some(chosen));
    let proposed=plan::line_proposed(rules,obs,out,ProductionCategory::Building);
    let saving=brain.yard_reserve>0;
    if proposed || saving {
        brain.expansion_bank.interrupt(obs.tick());
        brain.quality_bank.interrupt(obs.tick());
        if proposed || obs.tick()%150==0 {
            log::info!("auto play: v89_development tick={} type={kind} proposed={proposed} reserve={}",
                obs.tick(),brain.yard_reserve);
        }
        true
    } else {
        brain.quality_reserve=quality;
        false
    }
}

/// Send a building-clear request through the same ranked order arbiter as the
/// combat layers. The unit may still take a more urgent dodge or engagement.
/// Scatter is a Forces action, never a side effect of a production-only toggle.
fn scatter_blockers(obs: &Observation<'_>, out: &mut Outbox, blockers: &[u64]) {
    if !obs.forces_enabled() {
        return;
    }
    for &unit in blockers {
        if !obs.owned_by_hand(unit) {
            out.want(unit, SITE_CLEAR_RANK, Goal::Scatter);
        }
    }
}

/// House-wide capital investments belong at the primary operational base,
/// not at whichever captured civilian structure offers an empty plot.
/// No type-name whitelist, and no changes to ordinary forward production.
fn protected_core_structure(rules:&RuleSet,ty:&ObjectType)->bool {
    ty.ore_purifier || ty.factory_plant || ty.spy_sat || ty.cloning
        || rules.build_tech_types.iter().any(|name|*name==ty.id)
        || ((crate::sim::superweapon::type_super_weapons(ty).next().is_some()||ty.nuke_silo)
            &&ty.factory_type().is_none())
}

fn core_plot(home:Option<(u16,u16)>,cell:(u16,u16))->bool {
    home.is_none_or(|h|super::advance::cell_distance(h,cell)<=24)
}

/// Ordinary production, unloading and repair facilities are vulnerable
/// infrastructure too. A captured hospital/oil well is not a new base.
fn service_structure(ty:&ObjectType)->bool {
    ty.category==ObjectCategory::Building && !ty.is_base_defense && !ty.wall
        && (ty.unit_repair || ty.resource_destination || ty.refinery
            || ty.factory_type().is_some() || ty.weapons_factory || ty.radar)
}

fn service_plot(census:&Census,cell:(u16,u16),safe_yards:&[(u16,u16)])->bool {
    if census.yard_cells.is_empty(){return core_plot(census.base_cell,cell);}
    census.base_cell.is_some_and(|home|super::advance::cell_distance(home,cell)<=24)
        || safe_yards.iter().any(|at|super::advance::cell_distance(*at,cell)<=15)
}

/// A secondary service anchor is a real standing, secured yard, not simply
/// a legally buildable location adjacent to one captured technology building.
fn safe_service_yards(brain:&AssistBrain,risk:&super::site_risk::YardSurvey)
    ->Vec<(u16,u16)> {
    brain.census.yard_cells.iter().copied().filter(|at|
        !super::orders::hostile_mining_ground(brain,*at)
            && risk.settled_site(&brain.census,None,*at,8)).collect()
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v91_service_infrastructure_needs_a_real_safe_yard() {
    let mut census=Census::default();
    census.base_cell=Some((20,20));
    census.yard_cells=vec![(20,20),(80,80)];
    assert!(service_plot(&census,(25,24),&[]));
    assert!(!service_plot(&census,(70,70),&[]));
    assert!(service_plot(&census,(70,70),&[(80,80)]));
    assert!(!service_plot(&census,(55,55),&[(80,80)]));
}

/// A ready building has one long-lived site job, not 64 unrelated guesses.
/// Candidate advancement is only after a previously submitted placement has
/// had a whole board deduplication term to execute, or a blocked site became
/// ineligible. A rejected L2 request does not consume a candidate.
fn place_finished(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    // Keep the factory's original priority order (Building vs Defense), not
    // an id-sorted set: whichever finished first has the first placement turn.
    let waiting = brain.census.ready.clone();
    brain.site_jobs.retain(|id, _| waiting.contains(id));
    brain.outpost_builds.retain(|id, _| {
        waiting.contains(id) || obs.in_production(rules, *id)
    });
    brain.asset_defense_builds.retain(|id,_|waiting.contains(id)||obs.in_production(rules,*id));
    let reserved = wall_ring(rules, obs);
    for type_id in waiting {
        if !out.intents.is_empty() {
            break;
        }
        let now = obs.tick();
        let mut job = brain.site_jobs.get(&type_id).copied().unwrap_or_default();
        // We also check clearing sites while their Scatter timer runs: the
        // blocker may have moved away only a few frames after the click.
        if !job.ready(now) && !matches!(job.phase, SitePhase::Clearing { .. }) {
            continue;
        }
        let is_wall = obs.object_type(rules, type_id).is_some_and(|ty| ty.wall);
        if is_wall && let Some(wall) = brain.wall_build.as_mut().filter(|wall| wall.type_id == type_id) {
            wall.ready_since.get_or_insert(now);
        }
        let space = (!is_wall).then(|| super::terrain::Space::read(
            obs, rules, &brain.census.home_cells, brain.census.base_cell,
        ));
        let mut asset_anchor=brain.asset_defense_builds.get(&type_id).copied()
            .filter(|id|obs.owns_object(*id))
            .and_then(|id|obs.observed_object_cell(id));
        let fortification=obs.object_type(rules,type_id).is_some_and(|ty|
            (ty.bunker||ty.can_be_occupied)&&!ty.wall);
        let asset_safe=asset_anchor.is_some_and(|at|{
            // For a fortification the actual plot, not the threatened
            // asset itself, is reviewed by PlotSurvey below.
            if fortification{return true;}
            let visible:Vec<_>=obs.visible_enemy_entities().collect();
            obs.object_type(rules,type_id).is_some_and(|ty|
                super::site_risk::prospective_ground_leg(rules,obs,ty,&visible,at,at))
        });
        if brain.asset_defense_builds.contains_key(&type_id)
            && (asset_anchor.is_none() || !asset_safe || job.attempt>=4) {
            // A captured asset lost during construction must not freeze a
            // paid defence strip; fall back to ordinary safe placement.
            brain.asset_defense_builds.remove(&type_id);
            brain.outpost_builds.remove(&type_id);
            asset_anchor=None;
        }
        let pinned=if fortification&&asset_anchor.is_some(){
            brain.outpost_builds.get(&type_id).copied()
        }else{None};
        let fortification_survey=pinned.and_then(|_|asset_anchor).and_then(|anchor|
            obs.object_type(rules,type_id).map(|ty|
                super::fortifications::PlotSurvey::read(brain,rules,obs,ty,anchor,false)));
        let core=obs.object_type(rules,type_id).filter(|ty|protected_core_structure(rules,ty))
            .map(|ty|super::site_risk::YardSurvey::read(rules,obs,ty,None));
        let service=obs.object_type(rules,type_id).filter(|ty|service_structure(ty))
            .map(|ty|super::site_risk::YardSurvey::read(rules,obs,ty,None));
        let safe_yards=service.as_ref().map_or_else(Vec::new,|risk|safe_service_yards(brain,risk));
        let allowed = |cell, census: &Census| space.as_ref().is_none_or(|space| space.ground_at(cell).buildable())
            && (core.is_some() || service.is_some()
                || asset_anchor.is_none_or(|at|super::advance::cell_distance(at,cell)<=8))
            && core.as_ref().is_none_or(|risk|core_plot(census.base_cell,cell)
                && risk.settled_site(census,None,cell,4))
            && service.as_ref().is_none_or(|risk|service_plot(census,cell,&safe_yards)
                && risk.settled_site(census,None,cell,4))
            &&fortification_survey.as_ref().is_none_or(|survey|survey.useful(cell));
        let mut placement = Placement::new(obs, rules).reserving(reserved.clone())
            .infrastructure_layout(brain.census.refineries>=2&&brain.census.harvesters>=3);
        let outpost=if core.is_some(){None}else{
            brain.outpost_builds.get(&type_id).copied().filter(|anchor|
                service.is_none() || (job.attempt<4 && safe_yards.contains(anchor)))
        };
        if let Some(anchor) = outpost {
            placement = placement.preferring(anchor);
        }
        if let Some((home, threat)) = observed_defense_front(
            brain,rules,obs,type_id,asset_anchor.or(outpost),
        ){
            placement=placement.defending_front(home,threat);
        }
        // An Enslaves= refinery must be close enough to a legally observed
        // seam for its spawned workers to collect. General structures keep
        // the ordinary safe layout; this is not a hardcoded Yuri type name.
        if obs.object_type(rules, type_id).is_some_and(|ty|
            ty.resource_destination && ty.enslaves.is_some())
            && let Some(survey) = brain.ore_scan.as_ref()
        {
            placement = placement.serving_known_ore(
                survey.patches.iter().map(|p| (p.cell, p.stock)),
                rules.general.slave_miner_slave_scan / 256,
            );
        }

        match job.phase {
            SitePhase::AwaitingPlacement { cell } => {
                // Still in the ready list after the settle window means the
                // last click did not place it; the next distinct site may.
                log::debug!("auto play: ready {} still waiting after placement at {cell:?}", type_id);
                if is_wall && release_stalled_wall(brain, obs, type_id, out) {
                    job.no_space(now);
                    brain.site_jobs.insert(type_id, job);
                    continue;
                }
                job.advance(now);
            }
            SitePhase::Clearing { cell, since } => {
                let blockers = own_units_on_foundation(obs, rules, type_id, cell);
                if blockers.is_empty() {
                    if placement.pinned_cell_where(type_id,cell,|at|allowed(at,&brain.census)) {
                        out.intent(Intent::PlaceBuilding { type_id, cell });
                        job.submitted(cell, now);
                    } else {
                        // The obstacle was not just our unit, or another
                        // building consumed the space while it was moving.
                        job.advance(now);
                    }
                } else if blockers.iter().any(|&unit| obs.owned_by_hand(unit))
                    || now.saturating_sub(since) >= SITE_CLEAR_TIMEOUT_FRAMES
                {
                    // The player has taken a blocker back, or the mover never
                    // left. Respect ownership and try another footprint.
                    job.advance(now);
                } else if job.ready(now) {
                    scatter_blockers(obs, out, &blockers);
                    job.retried_clear(now);
                }
                brain.site_jobs.insert(type_id, job);
                continue;
            }
            SitePhase::WaitingForSpace | SitePhase::Search => {}
        }
        if !job.ready(now) {
            brain.site_jobs.insert(type_id, job);
            continue;
        }
        job.phase = SitePhase::Search;
        let attempt = job.attempt;
        let planned = obs
            .object_type(rules, type_id)
            .filter(|ty| ty.wall)
            .and_then(|_| super::walls::next_segment(brain, rules, obs))
            .filter(|segment| segment.type_id == type_id)
            .map(|segment| {
                log::info!(
                    "auto play: wall segment at {:?}, {} standing, closes {} cells",
                    segment.cell, segment.standing, segment.fill
                );
                segment.cell
            });
        // A ready wall must *never* fall back to an arbitrary build site:
        // that bypasses the traffic safeguards and can close the miner road.
        // Keep the exact planned plot through production. If it is
        // temporarily occupied, clear only its real native blockers first.
        if let Some(plot)=pinned.filter(|_|attempt==0){
            if !placement.pinned_cell_where(type_id,plot,|at|allowed(at,&brain.census))
                &&obs.forces_enabled()
                &&let Some((blocked,units))=placement.site_blocked_by_own_units(type_id,|at|
                    at==plot&&allowed(at,&brain.census)){
                scatter_blockers(obs,out,&units);
                job.clear(blocked,now);
                brain.site_jobs.insert(type_id,job);
                continue;
            }
        }
        let cell=if is_wall{planned}else{
            pinned.filter(|cell|attempt==0&&placement.pinned_cell_where(type_id,*cell,
                |at|allowed(at,&brain.census)))
                .or_else(||placement.cell_for_where(type_id,attempt,|at|allowed(at,&brain.census)))
        };
        let Some(cell) = cell else {
            if is_wall && release_stalled_wall(brain, obs, type_id, out) {
                job.no_space(now);
                brain.site_jobs.insert(type_id, job);
                continue;
            }
            if !is_wall && obs.forces_enabled()
                && let Some((blocked, units)) = placement.site_blocked_by_own_units(type_id, |cell| allowed(cell, &brain.census))
            {
                log::info!(
                    "auto play: site {blocked:?} for {type_id} blocked by {} owned units; clearing before placement",
                    units.len()
                );
                scatter_blockers(obs, out, &units);
                job.clear(blocked, now);
            } else {
                if pinned.is_some(){
                    job.advance(now);
                    job.retry_at=now.saturating_add(SITE_RETRY_FRAMES);
                    log::info!("auto play: stable_u17_fortification_replan tick={now} type={type_id} plot={pinned:?}");
                }else{job.no_space(now);}
                log::warn!(
                    "auto play: ap020_ready_blocked tick={now} no site for {}; retaining finished structure for later survey",
                    obs.object_type(rules, type_id).map_or("?", |ty| ty.id.as_str())
                );
            }
            brain.site_jobs.insert(type_id, job);
            continue;
        };
        if !obs.object_type(rules,type_id).is_some_and(|ty|placement.strike_clear(ty,cell)){
            job.no_space(now);
            brain.site_jobs.insert(type_id,job);
            continue;
        }
        let blockers = own_units_on_foundation(obs, rules, type_id, cell);
        if !blockers.is_empty() {
            if !is_wall && blockers.iter().all(|&unit| !obs.owned_by_hand(unit)) && obs.forces_enabled() {
                scatter_blockers(obs, out, &blockers);
                job.clear(cell, now);
            } else {
                // A player-group unit (or a production-only host) cannot be
                // displaced by an AI building job. Look for another site.
                job.advance(now);
            }
        } else {
            if let Some(plot)=pinned{
                log::info!("auto play: stable_u17_fortification_place tick={now} type={type_id} planned={plot:?} submitted={cell:?}");
            }
            log::debug!("auto play: place {} at {cell:?} (attempt {attempt})",
                obs.object_type(rules, type_id).map_or("?", |ty| ty.id.as_str()));
            out.intent(Intent::PlaceBuilding { type_id, cell });
            job.submitted(cell, now);
        }
        brain.site_jobs.insert(type_id, job);
    }
}

/// The house's own ground units standing on the foundation a building of
/// `type_id` would occupy at `cell`.
///
/// A player placing a 5x3 near their own yard does the same thing by hand: the
/// tanks are in the way, so they click them out and place again. Native has no
/// such step for a player — `HouseClass::Place_Production` judges the site as
/// it stands and refuses — while the computer's own yard runs
/// `BuildingTypeClass::Flush_For_Placement @ 0x0045EE70` first. This is that
/// step taken by the hand that is placing, which is what an assist is: the
/// house decides to move its own units, then places.
///
/// Structures are not included: only `Scatter` moves units, and a foundation an
/// own structure occupies is a site this pass does not fix by moving anything.
fn own_units_on_foundation(
    obs: &Observation<'_>,
    rules: &RuleSet,
    type_id: InternedId,
    cell: (u16, u16),
) -> Vec<u64> {
    let Some(ty) = obs.object_type(rules, type_id) else {
        return Vec::new();
    };
    let occupied: BTreeSet<(u16, u16)> = ty
        .foundation
        .cell_offsets()
        .into_iter()
        .filter_map(|(dx, dy)| {
            let x = u16::try_from(i32::from(cell.0) + i32::from(dx)).ok()?;
            let y = u16::try_from(i32::from(cell.1) + i32::from(dy)).ok()?;
            Some((x, y))
        })
        .collect();
    obs.own_entities()
        .filter(|unit| unit.orderable && occupied.contains(&unit.cell))
        .filter(|unit| {
            obs.object_type(rules, unit.type_id).is_some_and(|ty| {
                matches!(
                    ty.category,
                    ObjectCategory::Infantry | ObjectCategory::Vehicle
                )
            })
        })
        .map(|unit| unit.entity_id)
        .collect()
}

/// Once a perimeter is *being built*, do not let the construction queue
/// stamp a factory over the remaining intended segments. Prior to the first
/// wall, leave normal expansion free; a wall must not stall the opening.
fn wall_ring(rules: &RuleSet, obs: &Observation<'_>) -> BTreeSet<(u16, u16)> {
    let Some((_, ring)) = super::walls::planned_ring(rules, obs) else {
        return BTreeSet::new();
    };
    if !ring.iter().any(|(x,y)| obs.wall_owner_at(*x,*y) == Some(obs.house())) {
        return BTreeSet::new();
    }
    ring.into_iter().collect()
}

/// The wallet the house keeps for the harvesters it has not built yet.
///
/// Ore delivered is the only income a player's house has, so spending the
/// last of the wallet on something that earns nothing is how a house
/// starves: it ends with a full base and no money to run it. Anything that
/// is not power, income or the factory that makes harvesters waits until the
/// harvesters are paid for.
fn harvester_reserve(rules: &RuleSet, obs: &Observation<'_>, census: &Census) -> i32 {
    if census.harvesters_served() {
        return 0;
    }
    class_types(rules,obs,ObjectCategory::Vehicle)
        .find(|(ty,_)|ty.resource_gatherer&&obs.can_build(rules,ty,true)==CanBuild::Yes
            &&obs.has_producer(rules,ty))
        .map_or(0,|(ty,_)|obs.cost_of(rules,ty).max(0))
}

/// Whether the type earns its keep: power, income, the factory the harvesters
/// come out of, or the tech the rest of the tree hangs off.
///
/// The tech entries are here for the same reason the refinery is: the oil
/// derrick — the one income a captured building pays — has
/// `[GAOREP] Prerequisite=GATECH,...`, so the lab is income one step removed.
/// Without them the harvester reserve blocked the whole tree for as long as
/// the house was short a harvester, which is how a house reached the end of a
/// match with no lab and no aircraft it could build.
pub(super) fn earns_its_keep(rules: &RuleSet, ty: &ObjectType) -> bool {
    ty.ore_purifier || ty.factory_plant || ty.cloning || [
        &rules.build_power_types,
        &rules.build_refinery_types,
        &rules.build_weapons_types,
        &rules.build_radar_types,
        &rules.build_tech_types,
    ]
    .iter()
    .any(|names| names.iter().any(|name| name == &ty.id))
}

/// Conservative remaining-ore value proxy. Stock comes from the existing
/// reachable, safety-filtered ore survey (last observed stages). Use the
/// least valuable live ore type rather than treating a mixed field as gems.
/// This is an investment heuristic, not the native unloading/payment code.
fn purifier_stock_worth(stock:u32,ore_value:i32,bonus:f32,price:i32)->bool {
    if price<=0 || ore_value<=0 || !bonus.is_finite() || bonus<=0.0 {return false;}
    f64::from(stock)*f64::from(ore_value)*f64::from(bonus)
        >= f64::from(price)*0.5
}

/// This is a bounded economic projection, not a guarantee that every
/// current combat unit will be rebuilt. Count only fielded, controllable
/// ground units whose type is actually producible by our current tech.
fn capital_roster_value(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    capital:&ObjectType,category:ObjectCategory)->i64 {
    let mut values=std::collections::BTreeMap::new();
    let mut total=0i64;
    for u in brain.census.units.iter().filter(|u|!u.hand&&u.traits.combat
        &&u.health_permille>0) {
        let value=*values.entry(u.type_id).or_insert_with(||{
            let Some(ty)=obs.object_type(rules,u.type_id) else{return 0i64;};
            if ty.category!=category || ty.naval
                || obs.can_build(rules,ty,true)!=CanBuild::Yes
                || !obs.has_producer(rules,ty) {return 0;}
            let price=obs.cost_of(rules,ty).max(0);
            let factor=if capital.factory_plant {
                let m=f32::from_bits(capital.cost_bonuses[ty.factor_slot()].bits());
                if !m.is_finite() || !(0.0..1.0).contains(&m) {return 0;}
                1.0-m
            } else if capital.cloning && category==ObjectCategory::Infantry {
                // The simple retail cloning property is supported here.
                // Ares explicit alternative clone types/sources need a
                // different projection: don't pretend they are identical.
                if rules.ares() && (!ty.ares_production().cloneable()
                    || ty.ares_production().cloned_as().is_some()
                    || !ty.ares_production().cloned_at().is_empty()) {return 0;}
                1.0
            } else {return 0;};
            (f64::from(price)*f64::from(factor)) as i64
        });
        total=total.saturating_add(value);
    }
    total
}

fn capital_projection_worth(benefit:i64,price:i32)->bool {
    price>0 && benefit.saturating_mul(2)>=i64::from(price)
}

/// Three native kinds of capital investment share the existing income
/// bank. Select only a currently legal type, with functioning production
/// and actual measured income. Never infer tech from a country name.
fn capital_candidate<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    raw:&Budget,ready:impl Fn(&ObjectType,InternedId)->bool)
    ->Option<(Item,&'r ObjectType,InternedId)> {
    let now=obs.tick();
    let rate=raw.income.filter(|rate|*rate>0)?;
    if brain.census.harvesters==0||brain.census.refineries==0
        ||brain.director.emergency_spending(obs)||brain.director.recovering_under_fire()
        ||brain.director.rebuilding_force()||brain.mobilization.active()
    {return None;}
    let has_ore=count_ore_purifiers(rules,obs)>0;
    let has_plant=count_industrial_plants(rules,obs)>0;
    let has_clones=count_cloning_vats(rules,obs)>0;
    let ore_value=rules.tiberium_types.types().iter().filter(|t|!t.is_inert())
        .map(|t|t.value.max(0)).filter(|v|*v>0).min().unwrap_or(0);
    let bonus=f32::from_bits(rules.general.purifier_bonus.bits());
    let active=brain.income_bank.active(now);
    all_class_types(rules,obs,ObjectCategory::Building).filter_map(|(ty,id)|{
        let item=if ty.ore_purifier && !has_ore {
            Item::Purifier
        } else if ty.factory_plant && !has_plant {Item::IndustrialPlant}
        else if ty.cloning && !has_clones {Item::CloningVats}
        else {return None;};
        let price=obs.cost_of(rules,ty);
        if !brain.director.permits_build(item)||!ready(ty,id)||price<=0
            ||!automatic_tech_allowed(obs.tech_level(),ty.tech_level){return None;}
        // A useful investment may require a real generator first.
        // Recognize the actual bank's generator appointment rather than
        // invalidating it on the very next frame.
        let power=if plan::power_deficit(rules,obs,&brain.census,ty.power.min(0))>0 {
            Some(research_generator(brain,rules,obs,ty.power).filter(|(plant,pid)|ready(plant,*pid))?)
        }else{None};
        let first_id=power.map_or(id,|(_,pid)|pid);
        let total_price=price.saturating_add(power.map_or(0,|(plant,_)|obs.cost_of(rules,plant).max(0)));
        if active.is_some_and(|old|old!=first_id && old!=id)
            || i64::from(total_price)-i64::from(raw.free)>i64::from(rate)*2
        {return None;}
        let benefit=match item {
            Item::Purifier=>{
                let stock=brain.ore_scan.as_ref()?.stock;
                if !purifier_stock_worth(stock,ore_value,bonus,price) {return None;}
                (f64::from(stock)*f64::from(ore_value)*f64::from(bonus)) as i64
            }
            Item::IndustrialPlant=>{
                let savings=capital_roster_value(brain,rules,obs,ty,ObjectCategory::Vehicle)
                    .saturating_add(capital_roster_value(brain,rules,obs,ty,ObjectCategory::Infantry));
                let discount=f32::from_bits(ty.cost_bonuses[0].bits())
                    .min(f32::from_bits(ty.cost_bonuses[1].bits()));
                if !discount.is_finite() || !(0.0..1.0).contains(&discount) {return None;}
                savings.min((f64::from(rate)*4.0*f64::from(1.0-discount)) as i64)
            }
            Item::CloningVats=>capital_roster_value(brain,rules,obs,ty,ObjectCategory::Infantry)
                .min(i64::from(rate)*2),
            _=>return None,
        };
        if !capital_projection_worth(benefit,total_price){return None;}
        let rank=benefit.saturating_mul(1000)/i64::from(total_price);
        Some((rank,price,id,item,ty))
    }).max_by_key(|(rank,price,id,_,_)|(*rank,std::cmp::Reverse(*price),std::cmp::Reverse(*id)))
        .map(|(_,_,id,item,ty)|(item,ty,id))
}

/// Fill useful mining capacity before optional research, towers and tanks.
/// A real raid, last miner/yard recovery or power failure keeps priority.
/// The shared yard reserve protects a single income purchase; it is never
/// stacked on the quality or research bank. Native placement stays in build_next.
fn income_investment(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    budget:&Budget,out:&mut Outbox)->bool {
    let now=obs.tick();
    let eligible=brain.census.yards>0 && brain.census.refineries>0
        && brain.census.harvesters>0 && !brain.director.under_attack_now()
        && !brain.director.recovering_income()
        && !plan::power_short(rules,obs,&brain.census);
    if !eligible {
        brain.income_bank.interrupt(now); return false;
    }
    // Industrial/cloning value does not depend on a successful mineral scan.
    let targets=brain.census.ore_targets;
    let miners=brain.census.harvesters;
    let bays=brain.census.refineries;
    let mut raw=budget.after_commitment(plan::proposed_cost(rules,obs,out));
    if miners>=2 && brain.census.available_ground_fighters(rules,obs)>=4
        && raw.income.is_none_or(|rate|rate<1200) {
        let floor=super::economy::line_vehicle_floor(rules,obs).unwrap_or(0);
        raw=raw.reserving(floor.saturating_mul(2).min(raw.free.max(0)));
    }
    if obs.power_blackout_active() || super::composition::local_air_emergency(brain,rules,obs,raw.free) {
        brain.income_bank.interrupt(now); return false;
    }
    let screen=brain.census.available_fighters()>=4
        || super::composition::healthy_ground_hulls(brain,rules,obs)>=2;
    let ready=|ty:&ObjectType,id:InternedId| obs.can_build(rules,ty,true)==CanBuild::Yes
        && obs.has_producer(rules,ty) && !obs.in_production(rules,id)
        && brain.site_preflight_after.get(&id).is_none_or(|at|now>=*at);
    let vehicle_busy=brain.census.line(ProductionCategory::Vehicle).busy()
        || plan::line_proposed(rules,obs,out,ProductionCategory::Vehicle);
    let yard_busy=brain.census.line(ProductionCategory::Building).busy()
        || plan::line_proposed(rules,obs,out,ProductionCategory::Building);
    // Two trucks per bay is enough to justify the next unloading bay if
    // observed ore supports it. Do not wait for the entire three-truck quota.
    // A second bay also supplies the native free miner when rules grant one.
    let refinery=(screen && bays<brain.census.investment.refineries)
        .then(||available_core(rules,obs,&rules.build_refinery_types,Group::Proc,&ready))
        .flatten();
    let miner=targets.is_some_and(|t|miners<t.harvesters)
        .then(||harvester(rules,obs)).flatten().filter(|(ty,id)|ready(ty,*id));
    // The first additional miner may be purchased with the opening wallet
    // even before four combat units, but not by consuming the last screen's
    // cash in a completely undefended start.
    let miner=miner.filter(|(ty,_)|screen || (miners==1
        && raw.free>=obs.cost_of(rules,ty).saturating_add(
            super::economy::line_vehicle_floor(rules,obs).unwrap_or(700))));
    // First recovery capacity remains mandatory. Optional facilities
    // compete ahead of additional bays/vehicles only on a sound economy.
    let capital=if miners>=2 || miner.is_none() {
        capital_candidate(brain,rules,obs,&raw,&ready)
    } else {None};
    let choice=capital.map(|(item,ty,id)|(Some(item),ty,id))
        .or_else(||refinery.map(|(ty,id)|(Some(Item::Refinery),ty,id)))
        .or_else(||miner.map(|(ty,id)|(None,ty,id)));
    let Some((mut item,mut ty,mut id))=choice else {
        // Without a valid investment candidate there is no funded plan.
        // A live but busy *eligible* line is handled by hold_income below;
        // a vanished/queued candidate must not leave a ghost bank.
        brain.income_bank.interrupt(now);
        return false;
    };
    if matches!(item,Some(Item::Refinery|Item::Purifier|Item::IndustrialPlant|Item::CloningVats))
        && plan::power_deficit(rules,obs,&brain.census,ty.power.min(0))>0 {
        let Some((power,power_id))=research_generator(brain,rules,obs,ty.power).filter(|(ty,id)|ready(ty,*id))
            else {brain.income_bank.interrupt(now);return false;};
        item=Some(Item::Power);ty=power;id=power_id;
    }
    let price=obs.cost_of(rules,ty);
    let waiting=if item.is_some() {yard_busy} else {vehicle_busy};
    let hold=brain.income_bank.hold_income(now,id,raw.free,price,raw.income,waiting);
    if (raw.free<price || waiting) && hold==0 {return false;}
    if hold>0 {
        brain.research_bank.interrupt(now);
        brain.quality_bank.interrupt(now);
        brain.quality_reserve=0;
        brain.yard_reserve=hold;
        if now%150==0 {log::info!("auto play: v84_income_saving tick={now} type={} price={price} free={}",
            ty.id,raw.free);}
        return true;
    }
    // A funded intention is not an accepted proposal. Do not monopolize
    // the construction pass after a failed preflight, admission or payment.
    // The existing optional banks survive an unsuccessful attempt.
    let previous_research=brain.research_bank;
    let previous_quality=brain.quality_reserve;
    brain.quality_reserve=0;
    brain.yard_reserve=0;
    let bought=if let Some(item)=item {
        let already=plan::line_proposed(rules,obs,out,ProductionCategory::Building);
        build_next(brain,rules,obs,&raw,out,Some(plan::Chosen{step:None,item,ty,type_id:id}));
        !already && plan::line_proposed(rules,obs,out,ProductionCategory::Building)
    } else {
        let mut funds=raw;
        super::composition::queue_unit(rules,obs,&mut funds,out,Some((ty,id)))
    };
    if bought {
        brain.income_bank.clear();
        brain.research_bank.interrupt(now);
        brain.quality_bank.interrupt(now);
        log::info!("auto play: v84_income_proposed tick={now} type={} price={price}",ty.id);
    } else {
        brain.research_bank=previous_research;
        brain.quality_reserve=previous_quality;
        brain.yard_reserve=0;
        brain.income_bank.interrupt(now);
    }
    bought
}

/// Start the one structure the base needs most, while the yard is free.
fn build_next<'r>(
    brain: &mut AssistBrain,
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    budget: &Budget,
    out: &mut Outbox,
    income: Option<plan::Chosen<'r>>,
) {
    // Nothing is being saved for until this frame says what it is: a reserve
    // left over from a decision that has since been paid for would starve the
    // factories of money nobody is saving.
    brain.yard_reserve = 0;
    // Defensive walls are planned on their independent factory line. The
    // outline protects eligible buildings, but refinery lanes remain open.

    // A structure the yard has finished and not yet put down is *owned*: it is
    // waiting for a cell, not for a buyer. Starting another because the count
    // on the map has not caught up is how an opening ended with two power
    // plants — the second was queued in the frames the first spent waiting for
    // its cell, and then the yard built both.
    let building = brain.census.line(ProductionCategory::Building);
    let defense = brain.census.line(ProductionCategory::Defense);
    // A finished structure still belongs to its queue. Never declare a
    // genuinely busy line free just because the structure has no site yet.
    let building_busy = building.product.is_some()
        || building.queued > 0
        || building.ready.is_some();
    // The Defense line is busy while it is *working*, not only while it holds
    // a finished piece: a tower in production answered the list every frame
    // for the whole of its build — measured in a real match, 114 pillboxes
    // queued in 110 frames once the midgame wallet stayed above their price.
    let defense_busy = defense.product.is_some()
        || defense.queued > 0
        || defense.ready.is_some();
    // The two strips are two factories, and retail builds both at once: the
    // Buildings line and the Defense line have separate queues and separate
    // products. Requiring *both* to be idle before either may be queued was the
    // wishlist's "a pillbox stops the main building" — measured in a real match,
    // the Defense line holding one tower kept the Buildings line from starting
    // anything for the whole of its build.
    if building_busy && defense_busy {
        return;
    }
    let tick = obs.tick();
    let power_short = plan::power_short(rules, obs, &brain.census);
    let emergency = brain.director.emergency_spending(obs);
    let held = brain.plan_hold.filter(|(_, until)| tick < *until);
    // Recompute the hold from the actually selected admissible candidate.
    // Failure to find an answer must not renew the previous promise.
    brain.plan_hold=None;
    let available=|ty:&ObjectType,id|research_admissible(brain,rules,obs,budget,ty,id)
        && !(ty.resource_destination&&brain.census.refineries==0
            &&budget.income.is_some_and(|rate|rate<=0)&&budget.free<obs.cost_of(rules,ty))
        &&match crate::sim::production::category_for_object(ty){
            ProductionCategory::Building=>!building_busy&&!plan::line_proposed(rules,obs,out,ProductionCategory::Building),
            ProductionCategory::Defense=>!defense_busy&&!plan::line_proposed(rules,obs,out,ProductionCategory::Defense),
            _=>false,
        };
    // An MCV that already unfolded by a known ore seam is not yet an
    // operational mining base. A second local unloading bay and a guard
    // factory outrank optional luxuries at the original yard.
    let frontier = (income.is_none() && !power_short && !emergency && !obs.power_blackout_active()).then(|| super::frontier::needed(
        rules, obs, &brain.census, &brain.ore_known, budget.free,
    )).flatten().and_then(|(item, anchor)| {
        if !brain.director.permits_build(item)
            || !brain.mobilization.admits(item, rules, obs, &brain.census, budget.free) { return None; }
        let chosen = match item {
            Item::Refinery => available_core(rules,obs,&rules.build_refinery_types,Group::Proc,&available),
            Item::Power => available_core(rules,obs,&rules.build_power_types,Group::Power,&available),
            Item::Weapons => available_core(rules,obs,&rules.build_weapons_types,Group::Factory,&available),
            Item::Defense => defense_building(rules, obs, &brain.census),
            _ => None,
        }?;
        if !available(chosen.0,chosen.1){return None;}
        Some((plan::Chosen { step: None, item, ty: chosen.0, type_id: chosen.1 }, anchor))
    });
    let mut focused = frontier.as_ref().map(|(_,anchor)| *anchor);
    let Some(mut chosen) = income.or_else(||frontier.map(|(chosen, _)| chosen)).or_else(|| {
        let regular = next_building_for(
        rules,
        obs,
        &brain.census,
        budget,
        held.map(|(step, _)| step),
        // The Defense factory is planned separately in the same frame.
        // A busy Defense strip must never hide a ready main construction strip.
        |item| item!=Item::Defense
            && !matches!(item,Item::Purifier|Item::IndustrialPlant|Item::CloningVats)
            && brain.director.permits_build(item)
            && (item!=Item::Shipyard || brain.naval_demand)
            && (emergency || brain.mobilization.admits(item, rules, obs, &brain.census, budget.free))
            && (!emergency || match item {
                Item::Refinery => brain.census.refineries == 0,
                Item::Weapons => owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory) == 0,
                Item::Barracks => owned_core(rules,obs,&brain.census,&rules.build_barracks_types,Group::Barracks) == 0,
                Item::Power | Item::Support | Item::Repair => true,
                _ => false,
            }),
        brain.asset_ops.technology_window(tick),
        &available,
        );
        // Power and income recovery always outrank research. Otherwise a
        // sizeable battalion stalled before a tower banks for the next native
        // radar/laboratory prerequisite instead of buying another line tank.
        let urgent = power_short || brain.census.refineries == 0 || brain.census.harvesters == 0
            || owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory)==0
            || owned_core(rules,obs,&brain.census,&rules.build_barracks_types,Group::Barracks)==0;
        if urgent || emergency || brain.director.under_attack_now() || obs.power_blackout_active() || brain.mobilization.active()
            || plan::needs_power_reserve(rules,obs,&brain.census,budget.free)
        {
            regular
        } else {
            let viable = |plan: &plan::Chosen<'_>| {
                let price = obs.cost_of(rules,plan.ty);
                optional_tech_admissible(budget,price,
                    available(plan.ty,plan.type_id),
                    brain.site_preflight_after.get(&plan.type_id).copied(),tick)
            };
            let maritime=if (!brain.maritime.contacts.is_empty() || !brain.maritime.unexplained.is_empty()
                    || brain.census.available_fighters()>=6 && brain.census.harvesters>=2)
                && brain.census.refineries>0
                && brain.census.units.iter().all(|u|obs.object_type(rules,u.type_id).is_none_or(|ty|
                    ty.category!=ObjectCategory::Building || ty.factory_type()!=Some(FactoryType::UnitType)
                    || (!ty.naval && !rules.shipyard_types.iter().any(|name|name==&ty.id))))
                && brain.naval_demand {
                naval_factory_where(rules,obs,&|ty,id|available(ty,id)
                    &&obs.cost_of(rules,ty).saturating_add(700)<=budget.free
                    &&plan::power_deficit(rules,obs,&brain.census,ty.power.min(0))==0)
                    .map(|(ty,type_id)|plan::Chosen{step:None,item:Item::Shipyard,ty,type_id})
            }else{None};
            let foreign=regular.as_ref().is_some_and(|plan|
                foreign_tech_for_yard(rules,plan.ty,obs) && viable(plan));
            if foreign {return regular;}
            maritime.filter(&viable).or_else(||super::siege_counter::technology_step(brain,rules,obs)
                .filter(&viable))
                .or_else(|| proactive_tech_step(brain,rules,obs,budget).filter(&viable))
                .or_else(|| proactive_strike_step(brain,rules,obs,budget).filter(&viable))
                .or(regular)
        }
    }) else {
        return;
    };
    // A preselected technology answer has the same gates as the list.
    // A disallowed/unfundable facility cannot trigger even an auxiliary plant.
    if !available(chosen.ty,chosen.type_id){return;}
    // Once a legal high-quality unit has the bounded bank, do not take the
    // same wallet for optional research (including its extra generator).
    // Genuine power-short/recovery choices above remain independent of this.
    if brain.quality_reserve > 0 && !emergency
        && matches!(chosen.item, Item::Radar | Item::Aircraft | Item::Tech)
    { return; }
    if matches!(chosen.item,Item::Superweapon|Item::SupportSuperweapon)
        && (!obs.super_weapons()||!strategic_funds(brain,rules,obs,budget,chosen.ty)) {
        return;
    }
    // The proactive research answer bypasses next_building_for's power splice.
    // Include the generator in the same bounded funding sequence.
    let mut research_power = false;
    if matches!(chosen.item, Item::Radar | Item::Aircraft | Item::Tech
        | Item::Superweapon | Item::SupportSuperweapon)
        && plan::power_deficit(rules,obs,&brain.census,chosen.ty.power.min(0))>0 {
        let Some((ty,type_id))=research_generator(brain,rules,obs,chosen.ty.power)
            .filter(|(ty,id)|available(ty,*id)) else { return; };
        chosen=plan::Chosen {step:None,item:Item::Power,ty,type_id};
        research_power=true;
    }
    // Frontier decisions bypass `next_building_for`: a remote defensive
    // position still draws from the *same house-wide power grid*. Gate that
    // path too, and put its replacement generator at the frontier anchor.
    if chosen.item == Item::Defense
        && plan::consumer_breaks_reserve(rules, obs, &brain.census, chosen.ty.power)
    {
        let Some((ty, type_id)) = available_core(rules,obs,&rules.build_power_types,Group::Power,&available)
        else { return; };
        chosen = plan::Chosen { step: None, item: Item::Power, ty, type_id };
    }
    if chosen.ty.power<0&&plan::power_deficit(rules,obs,&brain.census,chosen.ty.power)>0
        &&!grid_can_wait_for_core(brain,rules,obs,chosen.item,chosen.ty) {
        let provider=if research_type(rules,chosen.ty){
            research_generator(brain,rules,obs,chosen.ty.power).filter(|(ty,id)|available(ty,*id))
        }else{available_core(rules,obs,&rules.build_power_types,Group::Power,&available)};
        let Some((ty,type_id))=provider else{return;};
        chosen=plan::Chosen{step:None,item:Item::Power,ty,type_id};
    }
    if !available(chosen.ty,chosen.type_id){return;}
    // Power is spliced in ahead of the plan and held by nobody, so the entry
    // the house was saving for still stands when the plant is paid for.
    if let Some(step) = chosen.step {
        // The hold is taken when the decision is made, not renewed while it
        // stands: a hold that refreshed every frame would never expire, and
        // the list would answer the same entry for the rest of the match.
        brain.plan_hold = Some((
            step,
            match held {
                Some((held_step, until)) if held_step == step => until,
                _ => tick.saturating_add(super::economy::BUILD_HOLD_FRAMES),
            },
        ));
    }
    // The build list's answer, with the type it names: the one line that says
    // what the house is building and why, next to the placement that follows
    // it. A plot that was asked for and never stands is visible here.
    // Logged when the answer changes: the list is asked every frame the line
    // is free, and a line per frame is a log nobody reads.
    // Explicit recovery answers have no list step. They can be polled while
    // saving for a real factory; log the actual proposal below, not each poll.
    if chosen.step.is_some() && chosen.step != held.map(|(step, _)| step)
        && tick%600==0 {
        log::info!(
            "auto play: the build list answers {:?} for {}",
            chosen.item,
            chosen.ty.id
        );
    }
    let ty = chosen.ty;
    let type_id = chosen.type_id;
    if obs.can_build(rules,ty,true) != CanBuild::Yes || !obs.has_producer(rules,ty)
        || (ty.power < 0 && obs.power_blackout_active()) {
        return;
    }
    // Whichever strip owns the answer has to be the free one. The gate above
    // only says the two are not *both* working; this says this one is not.
    // Without it a Defense answer would be queued into a Defense line that is
    // already building, and a Buildings answer into a Buildings line that is.
    match crate::sim::production::category_for_object(ty) {
        ProductionCategory::Building if !building_busy=>{},
        ProductionCategory::Defense if !defense_busy=>{},
        _=>return,
    }
    // A defense is made by the Defense factory, not the Buildings one, so the
    // guard above does not see it: a tower already on the line is queued again
    // on every frame of its build. Removing the repeats changes the match
    // (measured 2026-10-24: timeout at 36000 instead of a win), because the
    // repeated queue is also what keeps the tower count up, so the two have to
    // be re-balanced together — `DEFENSE_TARGET` at 4 did not make up for it.
    // A structure the yard is already making is not made twice.
    //
    // The busy guard above asks the Building line, and it is not enough: the
    // frame a plant is queued on, the line still reads idle, so the next frame
    // buys the same plant again. That is the opening with two power plants —
    // measured in a real match, both orders logged with `output=0 drain=0
    // power_short=0`, so it was never the power arithmetic: it was the same
    // entry chosen twice. `CanBuild`'s own view of what is already queued is
    // the answer to that, and it does not need the count on the map to catch
    // up.
    //
    // The Defense line is deliberately left out: its repeat is what keeps the
    // tower count up (see below), and that is a separate balance.
    let request=Intent::QueueProduction{type_id};
    if obs.intent_on_cooldown(&request)||obs.in_production(rules,type_id)
        ||plan::line_proposed(rules,obs,out,crate::sim::production::category_for_object(ty)){
        return;
    }
    let price = obs.cost_of(rules, ty);
    // What the yard has settled on is not the lines' money — but only the tree
    // is worth starving them for. A structure the list has decided to build is
    // paid for as the wallet fills, so the part the house does not have yet is
    // held back from the factories; without it the barracks spent the lab's
    // money on one more soldier every frame and the tech stage never came.
    //
    // Held back for everything, though, it is the barracks that stops: a
    // thousand credits of reserve is thirty seconds of no infantry at all, and
    // a house with no infantry loses the army while it is saving. Only the
    // entries whose whole point is what they unlock are worth that price.
    //
    // The bays are one of them, and they were not: measured on Death.mmx seed
    // 10, the list answered `Refinery` on 18 of 54 samples and the house still
    // finished the match on one bay and two harvesters (income 1943/min against
    // 8613 for the seed that won at tick 32491), because every credit the
    // factories did not commit went into one more soldier. A second bay is not
    // more army, it is the income the rest of the list is paced by.
    if !ty.wall && brain.site_preflight_after.get(&type_id)
        .is_some_and(|&at| obs.tick() < at) { return; }
    // The optional investment marker must never describe a critical yard
    // reserve: the air-raid path may release research, not economic recovery.
    let foreign_research=foreign_tech_for_yard(rules,ty,obs)
        && brain.census.refineries>0 && brain.census.harvesters>0
        && !brain.director.under_attack_now() && !emergency;
    let researching = !power_short && !brain.director.under_attack_now()
        && (foreign_research || research_power || matches!(chosen.item, Item::Aircraft | Item::Radar | Item::Tech
            | Item::Superweapon | Item::SupportSuperweapon));
    if !researching { brain.research_bank.interrupt(tick); }
    brain.yard_reserve = match chosen.item {
        // An emergency is not financed from "whatever credits the factories
        // leave over". The *whole available wallet* is committed until the
        // first bay, power plant or miner-making factory can be purchased.
        // Holding only (price - free) let cheap units repeatedly reset the
        // saving, so a stranded house never reached its missing prerequisite.
        Item::Refinery if brain.census.refineries == 0
            && (budget.free>=price||budget.income.is_none_or(|rate|rate>0)) => budget.free.max(0),
        Item::Refinery if focused.is_some() && super::economy::can_save_for(budget.free,price,budget.income) => super::economy::investment_hold(budget.free,price),
        Item::Power if power_short => budget.free.max(0),
        Item::Weapons if brain.mobilization.active()
            && owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory) == 0 => budget.free.max(0),
        Item::Power | Item::Weapons if brain.director.recovering_income() => {
            budget.free.max(0)
        }
        _ if foreign_research => brain.research_bank.hold(tick,type_id,budget.free,price,budget.income),
        Item::Power if research_power => brain.research_bank.hold(tick,type_id,budget.free,price,budget.income),
        Item::Aircraft | Item::Radar | Item::Tech
            if !brain.director.under_attack_now() => {
            brain.research_bank.hold(tick,type_id,budget.free,price,budget.income)
        }
        Item::Superweapon|Item::SupportSuperweapon
            if brain.quality_reserve==0 => {
                brain.research_bank.hold(tick,type_id,budget.free,price,budget.income)
            }
        _ => 0,
    };
    if researching&&brain.yard_reserve>0&&research_type(rules,ty){
        note_research_wait(brain,type_id,tick);
    }
    // The budget, not the wallet: what a line has been promised is spent
    // whether or not it has left the wallet yet, and a queue costs the wallet
    // nothing until the build steps.
    // Do not spend the active high-quality unit bank on another optional
    // factory, luxury or ordinary tower. Essential power/income/production,
    // repair and the actual tech chain are still allowed to supersede it.
    let essential = matches!(chosen.item, Item::Power | Item::Radar | Item::Aircraft | Item::Tech | Item::Repair)
        || (chosen.item==Item::Refinery && brain.census.refineries==0)
        || (chosen.item==Item::Weapons && owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory)==0)
        || (chosen.item==Item::Barracks && owned_core(rules,obs,&brain.census,&rules.build_barracks_types,Group::Barracks)==0)
        || brain.director.under_attack_now();
    if budget.free < price || (!essential && budget.free.saturating_sub(brain.quality_reserve)<price) {
        return;
    }
    brain.yard_reserve = 0;
    // While the harvesters are still short, only what earns or powers waits
    // for nothing else: a radar bought before the second harvester is the
    // money the second harvester needed.
    if !earns_its_keep(rules,ty)
        && budget.free.saturating_sub(price)<harvester_reserve(rules,obs,&brain.census) {
        return;
    }
    // Prevent the worst placement deadlock before paying for a building.
    // A waiting build cannot be replaced by another of the same category:
    // unlike a retry, this guard is checked once *before* the queue starts.
    if !ty.wall {
        if brain.site_preflight_after.get(&type_id)
            .is_some_and(|&at| obs.tick() < at)
        {
            return;
        }
        let space = super::terrain::Space::read(
            obs, rules, &brain.census.home_cells, brain.census.base_cell,
        );
        let mut placement = Placement::new(obs, rules)
            .reserving(wall_ring(rules, obs))
            .infrastructure_layout(brain.census.refineries>=2&&brain.census.harvesters>=3);
        let service=service_structure(ty).then(||
            super::site_risk::YardSurvey::read(rules,obs,ty,None));
        let safe_yards=service.as_ref().map_or_else(Vec::new,|risk|safe_service_yards(brain,risk));
        focused=if protected_core_structure(rules,ty){None}else{
            focused.filter(|anchor|service.is_none() || safe_yards.contains(anchor))
        };
        if let Some(anchor) = focused {
            placement = placement.preferring(anchor);
        }
        if let Some((home, threat)) = observed_defense_front(
            brain, rules, obs, type_id, focused,
        ) {
            placement = placement.defending_front(home, threat);
        }
        // An Enslaves= refinery must be close enough to a legally observed
        // seam for its spawned workers to collect. General structures keep
        // the ordinary safe layout; this is not a hardcoded Yuri type name.
        if obs.object_type(rules, type_id).is_some_and(|ty|
            ty.resource_destination && ty.enslaves.is_some())
            && let Some(survey) = brain.ore_scan.as_ref()
        {
            placement = placement.serving_known_ore(
                survey.patches.iter().map(|p| (p.cell, p.stock)),
                rules.general.slave_miner_slave_scan / 256,
            );
        }
        let core=protected_core_structure(rules,ty)
            .then(||super::site_risk::YardSurvey::read(rules,obs,ty,None));
        let site=placement.cell_for_where(type_id,0,|cell|
            space.ground_at(cell).buildable()
                && core.as_ref().is_none_or(|risk|core_plot(brain.census.base_cell,cell)
                    && risk.settled_site(&brain.census,None,cell,4))
                && service.as_ref().is_none_or(|risk|service_plot(&brain.census,cell,&safe_yards)
                    && risk.settled_site(&brain.census,None,cell,4)));
        if site.is_none() {
            brain.site_preflight_after.insert(
                type_id, obs.tick().saturating_add(SITE_PREFLIGHT_RETRY_FRAMES),
            );
            brain.plan_hold=None;
            brain.yard_reserve=0;
            brain.research_bank.interrupt(obs.tick());
            log::warn!(
                "auto play: ap020_build_blocked no legal site for {}; deferring purchase, not wasting completed production",
                ty.id
            );
            return;
        }
        brain.site_preflight_after.remove(&type_id);
    }
    // Info, not debug: one line per structure is a handful a match, and it is
    // the only record of *why* the yard started what it did — the opening's
    // two-plant mystery was invisible until these numbers were read.
    log::info!(
        "auto play: build {} at tick {} credits={} power={} fighters={} power_short={} output={} drain={} planned={}",
        ty.id,
        obs.tick(),
        obs.credits(),
        obs.power_balance(),
        brain.census.fighters,
        plan::power_deficit(rules, obs, &brain.census, 0),
        obs.power_output(),
        obs.power_drain(),
        plan::planned_output(rules, obs, &brain.census)
    );
    if let Some(anchor) = focused {
        brain.outpost_builds.insert(type_id, anchor);
    }
    out.intent(request);
    if research_type(rules,ty)||ty.ore_purifier||ty.factory_plant||ty.cloning{
        log::info!("auto play: ap020r5b_research_purchase tick={} type={} level={:?} required={} proposed=true",
            obs.tick(),ty.id,obs.tech_level(),ty.tech_level);
    }
    if brain.research_wait.is_some_and(|(id,_)|id==type_id){
        brain.research_wait=None;
    }
}

/// Ask the independent Defense factory after the normal construction strip.
/// A single `next_building` choice per frame serialized production: when the
/// normal plan wanted another refinery while Building was busy, Defense went
/// idle even though retail offers a separate strip. Neither line may double
/// spend the current wallet, nor may a tower brown out the house.
fn asset_defense_site<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    free:i32)->Option<(plan::Chosen<'r>,(u16,u16),u64)> {
    if brain.director.under_attack_now() || brain.director.recovering_under_fire()
        || brain.mobilization.active() || obs.power_blackout_active()
        || free<1600 || brain.census.yards==0 {return None;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let owned:Vec<_>=obs.own_entities().collect();
    let mut assets:Vec<_>=owned.iter().filter_map(|o|{
        let ty=obs.object_type(rules,o.type_id)?;
        if ty.category!=ObjectCategory::Building || o.health<=0
            || !(brain.captured_assets.contains_key(&o.entity_id)
                || super::orders::strategic_public_asset(ty))
            || ty.wall || ty.is_base_defense {return None;}
        let remote=brain.census.yard_cells.iter().all(|at|super::advance::cell_distance(*at,o.cell)>12);
        let threat=visible.iter().any(|e|super::advance::cell_distance(o.cell,e.cell)<=20
            && super::convergence::mobile_threat(rules,obs,e));
        if !remote && !threat{return None;}
        let priority=if ty.produce_cash_amount>0 {4}
            else if ty.hospital || ty.unit_repair {3}else{2};
        let air=visible.iter().any(|e|super::advance::cell_distance(o.cell,e.cell)<=24
            && obs.object_type(rules,e.type_id).is_some_and(|t|
                t.category==ObjectCategory::Aircraft || t.jumpjet || t.balloon_hover));
        let has_cover=owned.iter().any(|b|b.entity_id!=o.entity_id && b.health>0
            && super::advance::cell_distance(o.cell,b.cell)<=8
            && obs.object_type(rules,b.type_id).is_some_and(|t|{
                if t.category!=ObjectCategory::Building{return false;}
                let a=armament(rules,t);
                if air {a.anti_air}else{a.anti_ground}
            }));
        (!has_cover).then_some((!threat,std::cmp::Reverse(priority),o.entity_id,o.cell))
    }).collect();
    assets.sort_unstable();
    for (_,_,asset,anchor) in assets.into_iter().take(6) {
        let air=visible.iter().any(|e|super::advance::cell_distance(anchor,e.cell)<=24
            && obs.object_type(rules,e.type_id).is_some_and(|ty|
                ty.category==ObjectCategory::Aircraft || ty.jumpjet || ty.balloon_hover));
        let mut candidates:Vec<_>=class_types(rules,obs,ObjectCategory::Building)
            .filter(|(ty,_)|ty.is_base_defense && !ty.wall
                && crate::sim::production::category_for_object(ty)==ProductionCategory::Defense
                && obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty)
                && obs.cost_of(rules,ty)>0 && obs.cost_of(rules,ty)+800<=free
                && !plan::consumer_breaks_reserve(rules,obs,&brain.census,ty.power))
            .filter(|(ty,_)|{let arm=armament(rules,ty);
                arm.range>0 && if air {arm.anti_air}else{arm.anti_ground}})
            .collect();
        candidates.sort_by_key(|(ty,id)|{let a=armament(rules,ty);
            (!(a.anti_air&&a.anti_ground),std::cmp::Reverse(a.range),obs.cost_of(rules,ty),*id)});
        for (ty,type_id) in candidates.into_iter().take(3) {
            let allowed=|cell:(u16,u16)|super::advance::cell_distance(cell,anchor)<=8
                && obs.is_cell_revealed(cell.0,cell.1);
            if Placement::new(obs,rules).preferring(anchor)
                .cell_for_where(type_id,0,allowed).is_some_and(|cell|
                    super::site_risk::prospective_ground_leg(rules,obs,ty,&visible,cell,cell)) {
                return Some((plan::Chosen{step:None,item:Item::Defense,ty,type_id},anchor,asset));
            }
        }
    }
    None
}

fn queue_defense_in_parallel(
    brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    budget: &Budget, out: &mut Outbox,
) {
    // A busy strip or an existing same-frame proposal cannot consume
    // another defence decision. Check before scanning enemies or Rules.
    if brain.census.line(ProductionCategory::Defense).busy()
        ||obs.power_blackout_active()
        ||plan::line_proposed(rules,obs,out,ProductionCategory::Defense)
    {return;}
    // An approaching aircraft is a base survival problem, even while the
    // long-term director saves for a lab. A free native Defense strip can
    // answer it without cancelling the Building strip. Never spend the last
    // mining capacity or break an energy reserve for the emergency.
    let sites: Vec<_> = brain.census.yard_cells.iter()
        .chain(brain.census.refinery_cells.iter()).copied().collect();
    let approaching_air = obs.visible_enemy_entities().filter(|enemy| {
        obs.entity_type(rules,enemy.entity_id).is_some_and(|ty|
            ty.category == ObjectCategory::Aircraft || ty.jumpjet)
            && sites.iter().any(|site|
                super::squared_distance(*site, enemy.cell) <= 32 * 32)
    }).count();
    let (aa, ring) = armed_defenses(rules, obs, &brain.census);
    let ground_towers = brain.census.units.iter().filter(|unit|
        obs.object_type(rules, unit.type_id).is_some_and(|ty|
            ty.category == ObjectCategory::Building && !ty.construction_yard
                && armament(rules, ty).anti_ground)).count();
    let urgent_air = approaching_air > 0 && aa < if approaching_air >= 2 { 2 } else { 1 };
    let has_ground=ground_towers>0;
    let psychic_near = obs.visible_enemy_entities().any(|enemy| {
        obs.entity_type(rules, enemy.entity_id).is_some_and(|ty|
            super::tactics::mind_control_reach(rules, ty).is_some())
            && sites.iter().any(|site|
                super::squared_distance(*site, enemy.cell) <= 26 * 26)
    });
    // One anti-air weapon is a *baseline*, not an emergency purchase to
    // consider only after a Kirov enters view. A mature base aims for two.
    // If income is weak, keep cash for the next harvester and first factory.
    let solvent = budget.free >= 2_800
        && (budget.income.is_some_and(|income| income > 600)
            || obs.credits() >= 5_500);
    // A 1v7 economy with enough spare cash should *already* have a meaningful
    // fixed ring when the first bomber arrives. Do not confuse an existing
    // anti-air launcher with ground protection or vice versa.
    let prosperous = brain.census.refineries >= 2 && brain.census.harvesters >= 2
        && budget.free >= 6_000
        && (budget.income.is_some_and(|income| income >= 900)
            || obs.credits() >= 12_000);
    let aa_goal = if prosperous { 3 } else if brain.census.refineries >= 2 { 2 } else { 1 };
    let ground_goal = if prosperous { 3 } else { 1 };
    let baseline_air = solvent && aa < aa_goal && ring < 9;
    let baseline_ground = solvent && ground_towers < ground_goal && ring < 9;
    let urgent_ground = psychic_near && !has_ground;
    let asset_income=budget.free>=3000 && obs.own_entities().any(|o|
        obs.object_type(rules,o.type_id).is_some_and(|ty|ty.produce_cash_amount>0));
    if (brain.census.refineries==0 || brain.census.harvesters==0) && !asset_income
        || (brain.director.emergency_spending(obs) && !urgent_air && !urgent_ground)
        || (!urgent_air && !urgent_ground && !baseline_air && !baseline_ground
            && !brain.director.permits_build(Item::Defense)
            && !asset_income && budget.free<4000)
        || plan::power_short(rules, obs, &brain.census)
    { return; }
    // The outpost planner may need a *local* defense even while the normal
    // Building strip is busy with a refinery. Do not require the idle Building
    // strip for a remote defense that the separate native Defense strip owns.
    let frontier = super::frontier::needed(
        rules, obs, &brain.census, &brain.ore_known, budget.free,
    ).and_then(|(item, anchor)| {
        if item != Item::Defense { return None; }
        let (ty, type_id) = defense_building(rules, obs, &brain.census)?;
        Some((plan::Chosen { step: None, item, ty, type_id }, anchor))
    });
    // Respect the normal defense quota/gates instead of blindly filling the
    // second strip. When a remote guard point is needed, preserve its site
    // anchor through the same placement mission as other frontier buildings.
    let asset=if !urgent_air && !urgent_ground && !baseline_air && !baseline_ground
        && obs.tick()>=brain.next_asset_defense_scan {
        brain.next_asset_defense_scan=obs.tick().saturating_add(90);
        asset_defense_site(brain,rules,obs,budget.free
            .saturating_sub(brain.yard_reserve).saturating_sub(brain.quality_reserve))
    }else{None};
    let fortification=if !urgent_air&&!urgent_ground&&!baseline_air&&!baseline_ground
        &&obs.tick()%30==0 {
        super::fortifications::construction_need(brain,rules,obs,
            budget.free.saturating_sub(brain.yard_reserve).saturating_sub(brain.quality_reserve))
    }else{None};
    let asset_id=fortification.as_ref().map(|(_,_,_,id)|*id)
        .or_else(||asset.as_ref().map(|(_,_,id)|*id));
    let focused=if urgent_air||urgent_ground||baseline_air||baseline_ground{None}
        else{fortification.as_ref().map(|(_,_,site,_)|*site)
            .or_else(||asset.as_ref().map(|(_,anchor,_)|*anchor))
            .or_else(||frontier.as_ref().map(|(_,anchor)|*anchor))};
    let specialized = if urgent_air {
        specialized_defense(rules, obs, true)
    } else if urgent_ground || (baseline_ground && (!baseline_air || ground_towers <= aa)) {
        specialized_defense(rules, obs, false)
    } else if baseline_air {
        specialized_defense(rules, obs, true)
    } else if baseline_ground {
        specialized_defense(rules, obs, false)
    } else { None };
    let emergency = specialized.map(|(ty, type_id)| plan::Chosen {
        step: None, item: Item::Defense, ty, type_id,
    });
    let Some(chosen)=emergency.or_else(||fortification.map(|(ty,type_id,_,_)|plan::Chosen{
            step:None,item:Item::Defense,ty,type_id}))
        .or_else(||asset.map(|(plan,_,_)|plan))
        .or_else(||frontier.map(|(plan,_)|plan)).or_else(||
        plan::answer_where(rules, obs, &brain.census, budget, None,
            |item| item == Item::Defense)
    ) else { return; };
    let request=Intent::QueueProduction{type_id:chosen.type_id};
    let extra_draw=plan::proposed_power_draw(rules,obs,out);
    if plan::consumer_breaks_reserve(rules,obs,&brain.census,
        chosen.ty.power.min(0).saturating_sub(extra_draw))
        ||obs.in_production(rules,chosen.type_id)||obs.intent_on_cooldown(&request)
        ||obs.can_build(rules,chosen.ty,true)!=CanBuild::Yes||!obs.has_producer(rules,chosen.ty)
    {return;}
    let committed = plan::proposed_cost(rules,obs,out);
    let price = obs.cost_of(rules, chosen.ty).max(0);
    // A speculative tower must not consume the first vehicle budget.
    // Actual attacks on the base and urgently required AA remain exempt.
    let opening_reserve = if brain.mobilization.active() && !urgent_air && !urgent_ground
        && !brain.director.under_attack_now() {
        let Some(floor) = brain.mobilization.floor() else { return; };
        floor
    } else { 0 };
    let bank = if urgent_air || urgent_ground || brain.director.under_attack_now() { 0 }
        else { brain.yard_reserve.saturating_add(brain.quality_reserve) };
    if !two_strip_budget_admits(budget.free.saturating_sub(bank)
        .saturating_sub(opening_reserve), committed, price) {
        return;
    }
    // A second queue can only help if its finished building also has a site.
    // Never buy an endless backlog of towers without land for them.
    let tactical=chosen.ty.bunker||chosen.ty.can_be_occupied;
    let legal=if tactical&&asset_id.is_some(){
        focused.is_some_and(|plot|obs.placement_admits(rules,chosen.ty,plot.0,plot.1))
    }else{Placement::new(obs,rules).cell_for(chosen.type_id,0).is_some()};
    if !legal{return;}
    if let Some(anchor) = focused {
        brain.outpost_builds.insert(chosen.type_id, anchor);
    }
    if let Some(id)=asset_id {
        brain.asset_defense_builds.insert(chosen.type_id,id);
        log::info!("auto play: v66_asset_defense tick={} asset={id} type={} anchor={focused:?}",
            obs.tick(),chosen.ty.id);
    }
    out.intent(request);
}

/// Choose the *actual* AA/ground weapon rather than asking the default tower
/// selector for a missile that its other priority may have excluded. Read the
/// same native rules/house prerequisites and prefer dual-purpose coverage.
fn specialized_defense<'r>(
    rules: &'r RuleSet, obs: &Observation<'_>, air: bool,
) -> Option<(&'r ObjectType, InternedId)> {
    let names = base_defenses(rules, obs);
    let candidates: Vec<_> = if names.is_empty() {
        class_types(rules, obs, ObjectCategory::Building).collect()
    } else {
        names.iter().filter_map(|name| {
            let ty = rules.object(name)?;
            let id = obs.type_id(name)?;
            (obs.can_build(rules, ty, true) != CanBuild::No
                && house_owns(rules, obs, ty)).then_some((ty, id))
        }).collect()
    };
    candidates.into_iter()
        .filter(|(ty, _)| {
            let arm = armament(rules, ty);
            arm.range > 0 && if air { arm.anti_air } else { arm.anti_ground }
        })
        .max_by_key(|(ty, _)| {
            let arm = armament(rules, ty);
            (arm.anti_air && arm.anti_ground, arm.range,
                std::cmp::Reverse(obs.cost_of(rules, ty)), ty.id.clone())
        })
}

/// Small per-building anti-infiltration perimeters after military essentials. The
/// Defense strip cannot contain a queued tower or wall while this is issued,
/// and `walls::next_segment` refuses segments with unplanned native autofill.
fn queue_safe_walls(
    brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    budget: &Budget, out: &mut Outbox,
) {
    if brain.census.refineries < 1 || brain.census.harvesters < 1
        || brain.mobilization.active()
        || obs.tick() < brain.wall_order_after
        || brain.director.emergency_spending(obs)
        || obs.power_blackout_active() || plan::power_short(rules, obs, &brain.census)
        || budget.free < 3_500 || budget.income.is_some_and(|income| income <= 0)
        || brain.director.under_attack_now()
        || brain.census.line(ProductionCategory::Defense).busy()
        || out.intents.iter().any(|intent| matches!(intent, Intent::QueueProduction { type_id }
            if obs.object_type(rules, *type_id).is_some_and(|ty|
                crate::sim::production::category_for_object(ty) == ProductionCategory::Defense)))
    { return; }
    let (_,total)=armed_defenses(rules,obs,&brain.census);
    if total<2{return;}
    let infiltration_risk=obs.visible_enemy_entities().any(|e|
        obs.object_type(rules,e.type_id).is_some_and(|ty|ty.engineer||ty.agent||ty.c4)
        &&brain.census.home_cells.iter().any(|at|super::advance::cell_distance(*at,e.cell)<=24));
    if !infiltration_risk{return;}
    let Some(segment) = super::walls::next_segment(brain, rules, obs) else { return; };
    if obs.in_production(rules, segment.type_id)
        || !obs.object_type(rules, segment.type_id).is_some_and(|ty|
            obs.wall_site_admits(rules, ty, segment.cell.0, segment.cell.1))
    { return; }
    let price = obs.object_type(rules, segment.type_id)
        .map_or(i32::MAX, |ty| obs.cost_of(rules, ty).max(0));
    let committed = plan::proposed_cost(rules,obs,out);
    if !two_strip_budget_admits(budget.free.saturating_sub(2_500).saturating_sub(brain.yard_reserve)
        .saturating_sub(brain.quality_reserve), committed, price) {
        return;
    }
    if obs.has_pending_production_commands() {
        return;
    }
    let request=Intent::QueueProduction{type_id:segment.type_id};
    if obs.intent_on_cooldown(&request){return;}
    out.intent(request);
    brain.wall_build = Some(WallBuild {
        type_id: segment.type_id, entity_id: None, ready_since: None, release_requested_at: None,
    });
    log::info!("auto play: protective wall at {:?}, existing={} native_fill={}",
        segment.cell, segment.standing, segment.fill);
}

/// Both native construction strips may work in the same frame, but both
/// requests must share one wallet. Prevent the defense strip from re-spending
/// credits already committed to the normal construction strip.
fn two_strip_budget_admits(free: i32, committed: i32, price: i32) -> bool {
    free.saturating_sub(committed.max(0)) >= price.max(0)
}

/// Hold the wallet for a second base, when the house has decided it wants one.
///
/// The factories spend everything they are given, so a maker's price is only
/// reachable if something tells the lines to stop first — the same owner that
/// already holds money for the tech stage (`yard_reserve`).
///
/// Measured on Arena.mmx seed 0x5EED with the death ledger on: the wallet
/// peaked at 4550 before any harvester existed and then ran between 400 and
/// 2400 for the whole match, so `harvesters_served` and the maker's price were
/// never true on the same frame — three `second base site` lines and no maker
/// in any roster, for 24k ticks.
///
/// The hold is set from the precondition half of the purchase question rather
/// than all of it: a house that is saving for a maker is exactly a house whose
/// wallet has not reached one, so asking the whole predicate would never
/// reserve anything.
fn invest_second_base(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,budget:&Budget,out:&mut Outbox)->bool {
    let now=obs.tick();
    let interrupt=|brain:&mut AssistBrain|{brain.expansion_bank.interrupt(now);false};
    if brain.director.emergency_spending(obs) || obs.power_blackout_active()
        || brain.mobilization.active() || brain.director.under_attack_now()
        || brain.director.recovering_income() || brain.director.recovering_under_fire()
        || brain.quality_reserve>0
        || owned_core(rules,obs,&brain.census,&rules.build_power_types,Group::Power)==0
        || owned_core(rules,obs,&brain.census,&rules.build_barracks_types,Group::Barracks)==0
        || owned_core(rules,obs,&brain.census,&rules.build_weapons_types,Group::Factory)==0
        || plan::power_deficit(rules,obs,&brain.census,0)>0
        || super::composition::local_air_emergency(brain,rules,obs,budget.free)
        || !super::expand::expansion_is_worth_saving_for(brain,rules,obs)
    {return interrupt(brain);}
    let free=budget.after_commitment(plan::proposed_cost(rules,obs,out));
    let Some((ty,id))=super::expand::yard_maker(rules,obs).filter(|(ty,_)|
        obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty))
    else {
        // A real depot prerequisite is more useful than a permanently
        // unfunded MCV. Use the ordinary build/placement path, not a direct
        // building spawn. This route is only considered with a real ore
        // opportunity, and yields to essential economy / defence.
        if !brain.census.line(ProductionCategory::Building).busy() {
            if let Some((ty,id))=super::expand::yard_maker_support(rules,obs,&brain.census)
                .filter(|(ty,_)|obs.can_build(rules,ty,true)==CanBuild::Yes
                    && obs.has_producer(rules,ty) && obs.cost_of(rules,ty)<=free.free
                    && plan::power_deficit(rules,obs,&brain.census,ty.power.min(0))==0) {
                brain.expansion_bank.interrupt(now);
                build_next(brain,rules,obs,&free,out,Some(plan::Chosen{
                    step:None,item:Item::Support,ty,type_id:id}));
                if plan::line_proposed(rules,obs,out,ProductionCategory::Building) {
                    brain.research_bank.interrupt(now);
                    log::info!("auto play: v64_expansion_prerequisite tick={now} type={}",ty.id);
                    return true;
                }
            }
        }
        return interrupt(brain);
    };
    let price=obs.cost_of(rules,ty).max(1);
    let needed=price.saturating_add(800);
    if obs.in_production(rules,id){brain.expansion_bank.clear();return false;}
    let waiting=brain.census.line(ProductionCategory::Vehicle).busy()
        ||plan::line_proposed(rules,obs,out,ProductionCategory::Vehicle);
    if !super::economy::can_save_for(free.free,needed,free.income) {
        return interrupt(brain);
    }
    // Both a purchase and a saving decision must have a legal reachable
    // ore-side deployment site. No MCV is paid for based on raw ore count.
    if !super::expand::wants_a_maker(brain,rules,obs,&Budget {
        free:needed.max(super::expand::expansion_price(rules,obs)),..free
    }) {return interrupt(brain);}
    if free.free>=needed&&!waiting {
        let mut funds=free;
        if super::composition::queue_unit(rules,obs,&mut funds,out,Some((ty,id))) {
            brain.expansion_bank.clear();
            brain.research_bank.interrupt(now);
            brain.yard_reserve=800;
            log::info!("auto play: v64_expansion_purchase tick={now} type={} price={price} site={:?}",
                ty.id,brain.expansion_probe);
            return true;
        }
        return interrupt(brain);
    }
    let hold=brain.expansion_bank.hold_income(now,id,free.free,needed,free.income,waiting);
    if hold==0 {return false;}
    brain.yard_reserve=hold;
    brain.research_bank.interrupt(now);
    if now%150==0 {
        log::info!("auto play: v64_expansion_saving tick={now} free={} need={needed} site={:?}",
            free.free,brain.expansion_probe);
    }
    true
}

/// A prospective rule-level check is NOT native purchase permission.
fn declared_tech_allowed(level:Option<i32>,required:i32)->bool{
    required>=0&&level.is_some_and(|limit|required<=limit)
}

fn automatic_tech_allowed(level:Option<i32>,required:i32)->bool{
    level.filter(|limit|*limit>=0).is_none_or(|limit|required>=0&&required<=limit)
}

fn research_type(rules:&RuleSet,ty:&ObjectType)->bool{
    if ty.category!=ObjectCategory::Building||ty.power>0||ty.resource_destination
        ||ty.build_const_eligible()||ty.wall||ty.is_base_defense
        ||ty.factory_type()==Some(FactoryType::InfantryType)
        ||ty.factory_type()==Some(FactoryType::UnitType){return false;}
    let named=rules.build_tech_types.iter().chain(&rules.build_radar_types).any(|name|name==&ty.id);
    let grouped=rules.type_array_index(ObjectCategory::Building,&ty.id).is_some_and(|index|
        [Group::Radar,Group::Tech].iter().any(|group|
            rules.prerequisite_list(*group).iter().any(|p|matches!(p,Prerequisite::Building(i) if *i==index))));
    named||grouped||ty.factory_type()==Some(FactoryType::AircraftType)
        ||strategic_facility(rules,ty)||ty.spy_sat||ty.powers_unit.is_some()
}

fn research_generator<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    draw:i32)->Option<(&'r ObjectType,InternedId)>{
    let gap=plan::power_deficit(rules,obs,&brain.census,draw.min(0));
    if gap<=0{return None;}
    // A generator is a prerequisite investment only when one legal plant
    // actually covers this projected shortfall. A real current brownout
    // remains independently handled by the ordinary recovery path.
    available_core(rules,obs,&rules.build_power_types,Group::Power,
        &|ty,id|ty.power>=gap&&available_structure(brain,rules,obs,ty,id)
            &&obs.cost_of(rules,ty)>0)
}

fn research_power_price(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    draw:i32)->Option<i32>{
    if plan::power_deficit(rules,obs,&brain.census,draw.min(0))<=0{return Some(0);}
    research_generator(brain,rules,obs,draw).map(|(plant,_)|obs.cost_of(rules,plant))
}

fn research_admissible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    budget:&Budget,ty:&ObjectType,id:InternedId)->bool{
    if !available_structure(brain,rules,obs,ty,id){return false;}
    if !research_type(rules,ty){
        return !(ty.ore_purifier||ty.factory_plant||ty.cloning)
            ||automatic_tech_allowed(obs.tech_level(),ty.tech_level);
    }
    if obs.power_blackout_active()||!automatic_tech_allowed(obs.tech_level(),ty.tech_level){return false;}
    // The explicit ceiling narrows autonomous optional research only.
    // It is not a native permission, and cannot revoke an acquired asset
    // or a player's own construction. Unknown/negative house ceilings
    // are left to native CanBuild. A speculative dependent unit must fit
    // its declared ceiling as well.
    if let Some(name)=ty.powers_unit.as_deref(){
        let Some(unit)=rules.object(name)else{return false;};
        if !automatic_tech_allowed(obs.tech_level(),unit.tech_level)
            ||obs.can_build(rules,unit,true)!=CanBuild::Yes
                &&!declared_tech_allowed(obs.tech_level(),unit.tech_level){return false;}
    }
    let Some(power)=research_power_price(brain,rules,obs,ty.power)else{return false;};
    let price=obs.cost_of(rules,ty);
    optional_tech_admissible(budget,price.saturating_add(power),price>0,None,obs.tick())
}

fn refresh_research_wait(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let now=obs.tick();
    brain.research_retry_after.retain(|_,until|now<*until);
    let active=brain.research_bank.active(now);
    let pending=match (active,brain.research_wait){
        (Some(id),Some((old,until))) if id==old=>Some((id,until)),
        (Some(id),_)=>Some((id,now.saturating_add(RESEARCH_WAIT_LIMIT))),
        (None,wait)=>wait,
    };
    let Some((id,until))=pending else{return;};
    let native=obs.object_type(rules,id).is_some_and(|ty|
        obs.can_build(rules,ty,true)==CanBuild::Yes&&obs.has_producer(rules,ty)
        &&(!research_type(rules,ty)||automatic_tech_allowed(obs.tech_level(),ty.tech_level))
        &&(!ty.power.is_negative()||!obs.power_blackout_active()));
    let paid=obs.in_production(rules,id)||obs.ready_buildings().any(|r|r.type_id==id);
    let blocked=brain.site_preflight_after.get(&id).is_some_and(|at|now<*at);
    if !native||paid||blocked||now>=until{
        if now>=until&&!paid&&obs.object_type(rules,id).is_some_and(|ty|research_type(rules,ty)){
            brain.research_retry_after.insert(id,now.saturating_add(RESEARCH_RETRY_LIMIT));
        }
        if active==Some(id){
            brain.research_bank.interrupt(now);
            brain.yard_reserve=0;
            brain.plan_hold=None;
        }
        brain.research_wait=None;
        log::info!("auto play: ap020r5b_research_release tick={now} type={id} native={native} paid={paid} site_blocked={blocked} expired={}",now>=until);
    }else{
        // A brief emergency/army interruption does not renew this term.
        // No additional wallet is held by the appointment itself.
        brain.research_wait=Some((id,until));
    }
}

fn note_research_wait(brain:&mut AssistBrain,id:InternedId,now:u64){
    if brain.research_wait.is_none_or(|(old,_)|old!=id){
        brain.research_wait=Some((id,now.saturating_add(RESEARCH_WAIT_LIMIT)));
    }
}

fn report_tech_frontier(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    if obs.tick()%600!=0||brain.census.refineries==0{return;}
    let mut declared_capped=0;
    let mut legal=0;
    let mut unavailable=0;
    for (ty,_) in all_class_types(rules,obs,ObjectCategory::Building).filter(|(ty,_)|
        rules.build_tech_types.iter().any(|name|name==&ty.id)){
        if !automatic_tech_allowed(obs.tech_level(),ty.tech_level){
            declared_capped+=1;
        }else if obs.can_build(rules,ty,true)==CanBuild::Yes&&obs.has_producer(rules,ty){
            legal+=1;
        }else{unavailable+=1;}
    }
    log::info!("auto play: ap020r5b_tech_frontier tick={} level={:?} legal_labs={} declared_capped_labs={} other_unavailable_labs={}",
        obs.tick(),obs.tech_level(),legal,declared_capped,unavailable);
}

/// An optional research request may supersede the regular build list only
/// while it is native-legal, outside site backoff and actually fundable.
fn optional_tech_admissible(budget:&Budget,price:i32,legal:bool,site_retry:Option<u64>,now:u64)->bool {
    legal && site_retry.is_none_or(|at|now>=at)
        && (budget.free>=price || budget.income.is_some_and(|rate|rate>0
            && i64::from(price)-i64::from(budget.free)<=i64::from(rate)))
}

#[cfg(all(test, tests_sim_p_s))]
mod v52_integration_tests {
    use super::*;
    #[test]
    fn unavailable_optional_tech_must_yield_to_regular_plan() {
        let budget=Budget {committed:0,free:500,income:Some(100)};
        assert!(!optional_tech_admissible(&budget,2000,true,None,0));
        // Optional research must be fundable in one minute, not three.
        assert!(!optional_tech_admissible(&Budget {income:Some(500),..budget},2000,true,None,0));
        let viable=Budget {income:Some(1500),..budget};
        assert!(optional_tech_admissible(&viable,2000,true,None,0));
        assert!(!optional_tech_admissible(&viable,2000,false,None,0));
        assert!(!optional_tech_admissible(&viable,2000,true,Some(100),99));
        assert!(optional_tech_admissible(&viable,2000,true,Some(100),100));
    }
}

/// Invest while the existing army can cover the economy, even before a
/// tower blocks the front or the wallet reaches the old fixed tech threshold.
/// Selection is not permission: the caller checks power, site, legal factory,
/// measured funding horizon and the actual ledger before queueing.
fn proactive_tech_step<'r>(brain: &AssistBrain,rules: &'r RuleSet,
    obs: &Observation<'_>,budget: &Budget) -> Option<plan::Chosen<'r>> {
    if brain.mobilization.active() || brain.director.under_attack_now()
        || brain.director.recovering_income() || brain.director.recovering_under_fire()
        || brain.census.yards==0 || brain.census.refineries==0 || brain.census.harvesters==0
        || brain.census.available_fighters()<6
        || super::composition::healthy_ground_hulls(brain,rules,obs)<4
        || owned_core(rules,obs,&brain.census,&rules.build_tech_types,Group::Tech)>0 { return None; }
    let legal=|ty:&ObjectType,id:InternedId|research_admissible(brain,rules,obs,budget,ty,id);
    let lab=class_types(rules,obs,ObjectCategory::Building)
        .filter(|(ty,id)|rules.build_tech_types.iter().any(|name|*name==ty.id) && legal(ty,*id))
        .min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id))
        .or_else(||available_core(rules,obs,&rules.build_tech_types,Group::Tech,&legal));
    let (item,(ty,type_id))=if let Some(lab)=lab {(Item::Tech,lab)}
        else if owned_core(rules,obs,&brain.census,&rules.build_radar_types,Group::Radar)==0 {
            let radar=class_types(rules,obs,ObjectCategory::Building)
                .filter(|(ty,id)|rules.build_radar_types.iter().any(|name|*name==ty.id) && legal(ty,*id))
                .min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id))
                .or_else(||available_core(rules,obs,&rules.build_radar_types,Group::Radar,&legal))?;
            (Item::Radar,radar)
        } else {return None;};
    if !brain.director.permits_build(item)||!legal(ty,type_id){return None;}
    Some(plan::Chosen {step:None,item,ty,type_id})
}

/// First real base-damaging superweapon, or a useful support weapon
/// afterwards. The native option, real prerequisite, producer and funding
/// checks remain authoritative. A permanently unaffordable luxury must
/// not hold all production.
/// A satellite is legal, unique and immediately affordable from genuine
/// surplus. This uses the existing development safety gate at the caller;
/// it must never start a new expensive research/expansion savings loop.
fn proactive_vision_step<'r>(brain:&AssistBrain,rules:&'r RuleSet,
    obs:&Observation<'_>,budget:&Budget)->Option<plan::Chosen<'r>> {
    if !brain.director.permits_build(Item::SpySatellite)
        || count_spy_satellites(rules,obs)>0
        || brain.research_bank.active(obs.tick()).is_some()
    {return None;}
    let (ty,type_id)=spy_satellite_building(rules,obs)?;
    let price=obs.cost_of(rules,ty);
    if price<=0 || obs.in_production(rules,type_id)
        || obs.can_build(rules,ty,true)!=CanBuild::Yes || !obs.has_producer(rules,ty)
        || budget.free.saturating_sub(brain.quality_reserve)<price.saturating_add(700)
        || plan::power_deficit(rules,obs,&brain.census,ty.power.min(0))>0
        || brain.site_preflight_after.get(&type_id).is_some_and(|end|obs.tick()<*end)
    {return None;}
    Some(plan::Chosen{step:None,item:Item::SpySatellite,ty,type_id})
}

/// A paid first strategic asset competes BEFORE optional capacity. One
/// genuine operating reserve is kept; a finished/queued product is never
/// counted as a missing asset. No speculative debt or hidden ore credit.
fn funded_milestone(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    budget:&Budget,out:&mut Outbox)->bool{
    if brain.director.field_operation()||brain.director.under_attack_now()
        ||brain.director.recovering_income()||brain.director.recovering_under_fire()
        ||brain.mobilization.active()||obs.power_blackout_active()
        ||brain.census.yards==0||brain.census.refineries==0||brain.census.harvesters<2
        ||brain.census.available_ground_fighters(rules,obs)<6
        ||super::composition::healthy_ground_hulls(brain,rules,obs)<2
        ||plan::power_short(rules,obs,&brain.census)
        ||brain.census.line(ProductionCategory::Building).busy()
        ||plan::line_proposed(rules,obs,out,ProductionCategory::Building)
        ||super::composition::local_air_emergency(brain,rules,obs,budget.free){return false;}
    let line=super::economy::line_vehicle_floor(rules,obs).unwrap_or(0);
    let funds=budget.reserving(line.saturating_mul(2));
    let legal=|ty:&ObjectType,id:InternedId|obs.can_build(rules,ty,true)==CanBuild::Yes
        &&obs.has_producer(rules,ty)&&!obs.in_production(rules,id)
        &&!obs.intent_on_cooldown(&Intent::QueueProduction{type_id:id})
        &&brain.site_preflight_after.get(&id).is_none_or(|end|obs.tick()>=*end);
    let funded=|ty:&ObjectType|{
        let price=obs.cost_of(rules,ty);
        let Some(power)=research_power_price(brain,rules,obs,ty.power)else{return false;};
        price>0&&funds.free>=price.saturating_add(power)
    };
    let ore_value=rules.tiberium_types.types().iter().filter(|t|!t.is_inert())
        .map(|t|t.value.max(0)).filter(|v|*v>0).min().unwrap_or(0);
    let bonus=f32::from_bits(rules.general.purifier_bonus.bits());
    let purifier=if count_ore_purifiers(rules,obs)==0&&brain.director.permits_build(Item::Purifier){
        ore_purifier_building(rules,obs).filter(|(ty,id)|legal(ty,*id)&&funded(ty)
            &&automatic_tech_allowed(obs.tech_level(),ty.tech_level)
            &&(brain.ore_scan.as_ref().is_some_and(|s|purifier_stock_worth(s.stock,
                ore_value,bonus,obs.cost_of(rules,ty)))
                ||budget.income.is_some_and(|rate|rate>0&&bonus.is_finite()&&bonus>0.0
                    &&f64::from(rate)*f64::from(bonus)*3.0>=f64::from(obs.cost_of(rules,ty))*0.5)))
        .map(|(ty,type_id)|plan::Chosen{step:None,item:Item::Purifier,ty,type_id})
    }else{None};
    let owned=provided_strategic_powers(rules,obs);
    let strike=||strategic_candidates(rules,obs,&owned).filter(|(ty,id,_)|
        damages_a_base(rules,ty)&&legal(ty,*id)&&funded(ty)
        &&research_admissible(brain,rules,obs,&funds,ty,*id)
        &&brain.director.permits_build(Item::Superweapon))
        .min_by_key(|(ty,id,missing)|(std::cmp::Reverse(*missing),obs.cost_of(rules,ty),*id))
        .map(|(ty,type_id,_)|plan::Chosen{step:None,item:Item::Superweapon,ty,type_id});
    let Some(mut choice)=purifier.or_else(strike)else{return false;};
    let objective=choice.ty.id.clone();
    if plan::power_deficit(rules,obs,&brain.census,choice.ty.power.min(0))>0{
        let Some((ty,type_id))=research_generator(brain,rules,obs,choice.ty.power)else{return false;};
        choice=plan::Chosen{step:None,item:Item::Power,ty,type_id};
    }
    let old_quality=brain.quality_reserve;
    brain.quality_reserve=0;
    build_next(brain,rules,obs,&funds,out,Some(choice));
    if plan::line_proposed(rules,obs,out,ProductionCategory::Building){
        brain.quality_bank.interrupt(obs.tick());
        brain.expansion_bank.interrupt(obs.tick());
        brain.income_bank.interrupt(obs.tick());
        log::info!("auto play: ap012_milestone tick={} objective={objective} free={}",obs.tick(),funds.free);
        true
    }else{brain.yard_reserve=0;brain.quality_reserve=old_quality;false}
}

/// Count limits for the starting tree are not limits on a legally acquired
/// foreign tree. This is a surplus purchase, not a new technology bank.
/// In stock rules all three sides' strategic structures list all Owners;
/// their direct yard prerequisite, not Owner= alone, identifies the tree.
fn strategic_funds(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    budget:&Budget,ty:&ObjectType)->bool {
    // Native power shortage is part of the same investment, not a veto
    // that prevents the candidate from ever reaching the generator splice.
    let mut price=obs.cost_of(rules,ty);
    if price<=0{return false;}
    let Some(power)=research_power_price(brain,rules,obs,ty.power)else{return false;};
    price=price.saturating_add(power);
    let miner=harvester_reserve(rules,obs,&brain.census);
    let free=budget.free.saturating_sub(brain.quality_reserve).saturating_sub(miner);
    optional_tech_admissible(&Budget{free,..*budget},price,true,None,obs.tick())
}

fn proactive_strike_step<'r>(brain:&AssistBrain,rules:&'r RuleSet,
    obs:&Observation<'_>,budget:&Budget)->Option<plan::Chosen<'r>> {
    if !obs.super_weapons()||brain.director.under_attack_now()
        ||brain.director.recovering_income()||brain.director.recovering_under_fire()
        ||brain.mobilization.active()
        ||obs.power_blackout_active()||brain.census.yards==0
        ||brain.census.refineries==0||brain.census.harvesters==0
    {return None;}
    let held=brain.research_bank.active(obs.tick());
    let owned=provided_strategic_powers(rules,obs);
    strategic_candidates(rules,obs,&owned)
        .filter(|(ty,id,_)|research_admissible(brain,rules,obs,budget,ty,*id)
            && strategic_funds(brain,rules,obs,budget,ty))
        .filter_map(|(ty,id,missing)| {
            let item=if damages_a_base(rules,ty){Item::Superweapon}else{Item::SupportSuperweapon};
            brain.director.permits_build(item).then_some((ty,id,missing,item))
        }).min_by_key(|(ty,id,missing,_)|
            (held!=Some(*id),!damages_a_base(rules,ty),std::cmp::Reverse(*missing),
                obs.cost_of(rules,ty),*id))
        .map(|(ty,type_id,_,item)|plan::Chosen{step:None,item,ty,type_id})
}

/// The structure to start now.
///
/// Power is spliced in ahead of the choice, the way a player does it: a
/// structure that would take the house past its output is not started until
/// a plant stands. Native does the same splice in `AI_Choose_Building`
/// (`0x004FE6F6..0x004FE943`); here it is the house's own balance and the
/// type's own `Power=`/`ExtraPower=` figure, both read from their owners.
///
/// Each entry asks the rules' own list, so a side that has no such type — or
/// a house that cannot build it yet — simply falls through.
fn next_building<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    budget: &Budget,
    held: Option<usize>,
) -> Option<plan::Chosen<'r>> {
    next_building_for(rules, obs, census, budget, held, |_| true, false,&|_,_|true)
}

fn next_building_for<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    budget: &Budget,
    held: Option<usize>,
    admits: impl Fn(Item) -> bool,
    freshly_acquired: bool,
    available:&impl Fn(&ObjectType,InternedId)->bool,
) -> Option<plan::Chosen<'r>> {
    // Power is a prerequisite and an outage disables the economy. A plant
    // that is already paid for is counted by `power_short` below.
    // A brownout is the one state that stops everything else: production
    // runs at a crawl and the defenses go offline. Whatever else the base
    // wants, a plant comes first, and it comes first even when nothing else
    // is left to build.
    if plan::power_short(rules, obs, census) {
        if let Some((ty, type_id)) = available_core(rules,obs,&rules.build_power_types,Group::Power,available) {
            return Some(plan::Chosen {
                step: None,
                item: Item::Power,
                ty,
                type_id,
            });
        }
    }
    // Disaster recovery outranks the ordinary tech/defense list. In
    // particular, a surviving radar or lab is not a reason to leave the
    // base without its last refinery. `CanBuild` still enforces prerequisites
    // (a missing power plant may have to be built first).
    if census.refineries == 0 {
        if let Some((ty, type_id)) = available_core(rules,obs,&rules.build_refinery_types,Group::Proc,available) {
            return Some(plan::Chosen {
                step: None,
                item: Item::Refinery,
                ty,
                type_id,
            });
        }
    }
    // With an unloading bay but no harvesters and no war factory, replacing
    // the vehicle factory is the prerequisite to earning money again. It
    // outranks the ordinary tech list and the first-defense temptation.
    if census.harvesters == 0 && census.refineries > 0
        && owned_core(rules,obs,census,&rules.build_weapons_types,Group::Factory) == 0
    {
        if let Some((ty, type_id)) = available_core(rules,obs,&rules.build_weapons_types,Group::Factory,available) {
            return Some(plan::Chosen {
                step: None, item: Item::Weapons, ty, type_id,
            });
        }
    }
    // Power margin is a strategic asset, not just a reaction to brownouts.
    // In a solvent mining economy, buy one extra generator *before* adding
    // more defenses. All pending generators are already in planned_output.
    if plan::needs_power_reserve(rules, obs, census, budget.free) {
        if let Some((ty, type_id)) = available_core(rules,obs,&rules.build_power_types,Group::Power,available) {
            return Some(plan::Chosen {
                step: None, item: Item::Power, ty, type_id,
            });
        }
    }
    // One emergency tower may be justified when the base is actually under
    // attack, but not before its refinery exists or when the enemy is remote.
    // Normal defense steps remain in the ordered plan for the later economy.
    if admits(Item::Defense)
        && census.refineries > 0
        && census.harvesters > 0
        && !base_defended(rules, obs, census)
        && census.base_cell.is_some_and(|home| census.enemies_near(home, 16) > 0)
    {
        if let Some((ty, type_id)) = defense_building(rules, obs, census) {
            // Even an emergency tower cannot turn its own defense grid off.
            // Do not bypass this guard just because the normal build plan has
            // not yet been consulted this frame.
            if plan::consumer_breaks_reserve(rules, obs, census, ty.power) {
                if let Some((plant, plant_id)) = available_core(rules,obs,&rules.build_power_types,Group::Power,available) {
                    return Some(plan::Chosen {
                        step: None, item: Item::Power, ty: plant, type_id: plant_id,
                    });
                }
            } else {
                return Some(plan::Chosen {
                    step: None, item: Item::Defense, ty, type_id,
                });
            }
        }
    }
    let chosen = match foreign_tech_building(rules, obs, census, budget, &admits,
        freshly_acquired,available)
        .or_else(|| plan::answer_where_available(rules, obs, census, budget, held, admits,available)) {
        Some(found) => found,
        // Nothing the base wants is buildable yet, and the house has no plant:
        // `Power=` plants are the prerequisite most structures hang off in the
        // retail rules, so a yard that can only make one is a yard that needs
        // a plant. With a plant already standing there is nothing to add — the
        // house waits for whatever it is missing instead of building blindly.
        None if owned_core(rules,obs,census,&rules.build_power_types,Group::Power) == 0 => {
            let (ty, type_id) = available_core(rules,obs,&rules.build_power_types,Group::Power,available)?;
            plan::Chosen {
                step: None,
                item: Item::Power,
                ty,
                type_id,
            }
        }
        None => return None,
    };
    if obs.power_blackout_active() && chosen.ty.power < 0 {
        return None;
    }
    // What the base decided on, once every forty seconds while
    // `AUTOPLAY_TRACE_BUILD` is set: "the house builds nothing" has to name the
    // step that is holding the list before it can be fixed, and reading the
    // plan's own choice out of a match log is cheaper than guessing which gate
    // never opened.
    if super::trace_enabled("AUTOPLAY_TRACE_BUILD") && obs.tick() % 600 == 0 {
        log::info!(
            "build trace: item={:?} step={:?} free={} income={} refineries={} harvesters={}",
            chosen.item,
            chosen.step,
            budget.free,
            budget.income.unwrap_or(-1),
            census.refineries,
            census.harvesters,
        );
    }
    // The tower is useful only while the house can operate it. Queue power
    // *before* a new consumer would consume the grid's reserve, including
    // commitments already on either structure line. This guard also covers
    // a defense chosen by the normal list rather than the emergency path.
    if chosen.item == Item::Defense
        && plan::consumer_breaks_reserve(rules, obs, census, chosen.ty.power)
    {
        return available_core(rules,obs,&rules.build_power_types,Group::Power,available).map(|(ty,type_id)|
            plan::Chosen { step: None, item: Item::Power, ty, type_id });
    }
    // `Power=` is the type's net contribution: negative is what it draws, and
    // the plant that would feed it is counted at the output it will have. The
    // lab's own `-100` is a plant the base needs before it starts the lab.
    // Optional research is checked and spliced once in build_next, using
    // the same complete cost and adequate generator as its selection gate.
    if !research_type(rules,chosen.ty)
        &&!matches!(chosen.item,Item::Superweapon|Item::SupportSuperweapon)
        && plan::power_deficit(rules,obs,census,chosen.ty.power.min(0))>0 {
        if let Some((ty, type_id)) = available_core(rules,obs,&rules.build_power_types,Group::Power,available) {
            return Some(plan::Chosen {
                step: None,
                item: Item::Power,
                ty,
                type_id,
            });
        }
    }
    Some(chosen)
}

/// The meter is zero during a timed outage. Defer reserve-driven purchases
/// until native generation is measurable again. The first plant still comes
/// from the ordinary build plan when the base has no working grid at all.
fn emergency_generator<'r>(
    rules: &'r RuleSet, obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    if obs.power_blackout_active() { return None; }
    available_core(rules,obs,&rules.build_power_types,Group::Power,&|_,_|true)
}

/// Whether the house's own country owns `ty`: `Owner=` is the rules' list of
/// the countries a type belongs to, and it is the country gate the native
/// AI's own build selector reads (`HouseClass__FirstBuildableFromArray`).
///
/// The units carry it — `[E1] Owner=British,French,Germans,Americans,Alliance`
/// is the GI and `[CONA] Owner=Russians,Confederation,Africans,Arabs,YuriCountry`
/// is the conscript — while the structures name every country, because the
/// structure a country builds is the one its own build list names. A brain
/// that picks out of the rules array without this can hand the war factory
/// the other side's tank: the factory refuses it, the order is spent, and
/// the line that was going to make a tank makes nothing.
///
/// An empty list is no evidence and keeps the type available: a mod that
/// names no country is not a mod that forbids the type.
///
/// This is the native AI's own gate, bit for bit: `HouseClass__FirstBuildableFromArray`
/// (`0x005051E0`) tests `Owner=` against the house's *owner* mask (the parent
/// country) and `RequiredHouses=` against the *actual* one, and this is the
/// first half of that test. It is deliberately not in the simulation's
/// `can_build`: native's `HouseClass::CanBuild` (`0x004F7976`) reads only
/// `RequiredHouses=` and `ForbiddenHouses=`, because `Owner=` is the sidebar's
/// and the AI selector's gate. This brain is the AI's selector for its house,
/// so the gate belongs here.
/// Country-exclusive rules content: British Snipers, German Tank Destroyers,
/// Korean Black Eagles and French Grand Cannons are selected by the *actual*
/// country, not by a unit name. Owner= with one country and explicit
/// RequiredHouses= are two separate ways a mod can express this restriction.
/// Never treat the generic Allied/Soviet/Yuri roster as national specialists.
pub(super) fn country_special(ty: &ObjectType, country: &str) -> bool {
    country_special_tokens(&ty.owner, &ty.required_houses, country)
}

fn country_special_tokens(owner: &[String], required: &[String], country: &str) -> bool {
    (owner.len() == 1 && owner[0].eq_ignore_ascii_case(country))
        || (!required.is_empty() && required.len() <= 2
            && required.iter().any(|name| name.eq_ignore_ascii_case(country)))
}

pub(super) fn house_owns(rules: &RuleSet, obs: &Observation<'_>, ty: &ObjectType) -> bool {
    if ty.owner.is_empty() {
        return true;
    }
    let Some(country) = obs.country() else {
        return true;
    };
    let mask = rules.house_type_mask(&ty.owner);
    if mask == 0 {
        // Names the rules do not know are not a refusal.
        return true;
    }
    if mask & rules.country_owner_mask(&country) != 0 { return true; }
    // The owner-country selector is appropriate while a house has only its
    // starting tech. After an engineer captures an enemy construction yard or
    // factory, native CanBuild/prerequisite checks can enable the other side's
    // technology. Let the actually-held foreign production structure grant
    // the corresponding Owner= group; never unlock a foreign roster merely
    // because we have seen that building through the fog.
    obs.own_entities().any(|own| {
        let Some(plant) = obs.object_type(rules, own.type_id) else { return false; };
        (plant.build_const_eligible() || plant.factory_type().is_some())
            && (producer_tech_mask(rules, plant) & mask) != 0
    })
}

/// A factory's `Owner=` usually lists *all countries* in retail rules; it
/// cannot identify which side's vehicles a captured factory produces. Its
/// direct ConstructionYard prerequisite does. Construction yards themselves
/// do have side-specific Owner= masks. Mod factories with no identifiable yard
/// grant no additional roster rather than silently unlocking every faction.
fn producer_tech_mask(rules: &RuleSet, plant: &ObjectType) -> u32 {
    if plant.build_const_eligible() {
        return rules.house_type_mask(&plant.owner);
    }
    if plant.factory_type().is_none() { return 0; }
    plant.prerequisite.iter().filter_map(|requirement| {
        let crate::rules::prerequisite::Prerequisite::Building(index) = requirement else {
            return None;
        };
        let yard = rules.type_array_at(ObjectCategory::Building, *index)?;
        yard.build_const_eligible().then_some(rules.house_type_mask(&yard.owner))
    }).fold(0, |mask, side| mask | side)
}

/// A yard's country mask is more precise than its owner's display name.
/// An MCV from a crate keeps this identity after changing hands. Unknown
/// owner masks do not guess that the vehicle is foreign.
pub(super) fn foreign_yard(rules: &RuleSet, obs: &Observation<'_>, yard: &ObjectType) -> bool {
    if !yard.build_const_eligible() { return false; }
    let Some(country) = obs.country() else { return false; };
    let mask = rules.house_type_mask(&yard.owner);
    mask != 0 && (mask & rules.country_owner_mask(&country)) == 0
}

/// The standard AI build list counts *all* powers, barracks, radars, labs
/// together. That is correct for one yard but causes a captured other-side
/// yard to stop at the first factory of the starting side. Walk each owned
/// foreign yard's chain by its direct `Prerequisite=...YARD` link instead.
/// No IDs or sides are hardcoded, and native CanBuild remains the authority.
fn foreign_tech_building<'r>(
    rules: &'r RuleSet, obs: &Observation<'_>, census: &Census,
    budget: &Budget, admits: &impl Fn(Item) -> bool,
    freshly_acquired: bool,
    available:&impl Fn(&ObjectType,InternedId)->bool,
) -> Option<plan::Chosen<'r>> {
    let native_yard=obs.own_entities().any(|own|
        obs.object_type(rules,own.type_id).is_some_and(|ty|
            ty.build_const_eligible()&&!foreign_yard(rules,obs,ty)));
    if native_yard&&(census.refineries==0||census.harvesters==0){return None;}
    let _=freshly_acquired;
    let yards: Vec<_> = obs.own_entities().filter_map(|owned| {
        let yard = obs.object_type(rules, owned.type_id)?;
        if !foreign_yard(rules, obs, yard) { return None; }
        // Reuse the RuleSet's canonical native BuildingTypes index rather
        // than walking names with an independent indexing convention.
        rules.type_array_index(ObjectCategory::Building, &yard.id)
    }).collect();
    for yard_index in yards {
        for (item, names) in [
            (Item::Power, &rules.build_power_types),
            (Item::Barracks, &rules.build_barracks_types),
            (Item::Refinery, &rules.build_refinery_types),
            (Item::Weapons, &rules.build_weapons_types),
            (Item::Radar, &rules.build_radar_types),
            (Item::Tech, &rules.build_tech_types),
        ] {
            if !admits(item) { continue; }
            let candidates = names.iter().filter_map(|name| {
                let ty = rules.object(name)?;
                let id = obs.type_id(name)?;
                ty.prerequisite.iter().any(|requirement| {
                    matches!(requirement,
                        crate::rules::prerequisite::Prerequisite::Building(index)
                            if *index == yard_index)
                }).then_some((ty, id))
            });
            for (ty, id) in candidates {
                if obs.own_entities().any(|own| own.type_id == id)
                    || obs.ready_buildings().any(|ready| ready.type_id == id) {
                    continue;
                }
                if !available(ty,id) || obs.can_build(rules,ty,true)!=CanBuild::Yes || !obs.has_producer(rules,ty)
                    || obs.in_production(rules,id)
                    || !optional_tech_admissible(budget,obs.cost_of(rules,ty),true,None,obs.tick())
                {continue;}
                // With the last yard of another side, start a genuinely
                // affordable prerequisite now, or let the ordinary budget
                // planner save for it. Do not require the original side's lab.
                return Some(plan::Chosen { step: None, item, ty, type_id: id });
            }
        }
    }
    None
}

pub(super) fn foreign_unit(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType)->bool {
    let Some(country)=obs.country() else{return false;};
    let native=rules.country_owner_mask(&country);
    let owners=rules.house_type_mask(&ty.owner);
    let foreign=owners!=0 && owners&native==0;
    let producer=obs.current_producer(rules,ty).and_then(|id|obs.entity_type(rules,id))
        .map_or(0,|factory|producer_tech_mask(rules,factory));
    let prerequisite=ty.prerequisite.iter().any(|p|{
        let crate::rules::prerequisite::Prerequisite::Building(index)=p else{return false;};
        rules.type_array_at(ObjectCategory::Building,*index)
            .is_some_and(|b|foreign_yard(rules,obs,b) || foreign_tech_for_yard(rules,b,obs))
    });
    (foreign || prerequisite || (owners==0 && producer!=0 && producer&native==0))
        && house_owns(rules,obs,ty) && obs.can_build(rules,ty,true)==CanBuild::Yes
        && obs.has_producer(rules,ty)
}

fn foreign_tech_for_yard(rules: &RuleSet, ty: &ObjectType, obs: &Observation<'_>) -> bool {
    let Some(country) = obs.country() else { return false; };
    ty.prerequisite.iter().filter_map(|required| {
        let crate::rules::prerequisite::Prerequisite::Building(index) = required else {
            return None;
        };
        let yard = rules.type_array_at(ObjectCategory::Building, *index)?;
        yard.build_const_eligible().then_some(rules.house_type_mask(&yard.owner))
    }).any(|mask| mask != 0 && (mask & rules.country_owner_mask(&country)) == 0)
}

/// The type from `names` the house may build now, in list order.
///
/// `can_build` is the production path's own test, so a type of another side,
/// one whose prerequisite is missing or one beyond the house's tech level
/// answers No here exactly as it would in the sidebar.
pub(super) fn first_buildable<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    names: &[String],
) -> Option<(&'r ObjectType, InternedId)> {
    names.iter().find_map(|name| {
        let ty = rules.object(name)?;
        let type_id = obs.type_id(name)?;
        (obs.can_build(rules, ty, true) != CanBuild::No && house_owns(rules, obs, ty))
            .then_some((ty, type_id))
    })
}

/// The house's own harvester: the first `ResourceGatherer=` Vehicle it may
/// build. Ore delivered is the whole income, so this one is not a choice
/// among equals, it is what pays for the rest.
pub(super) fn harvester<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    class_types(
        rules,
        obs,
        crate::rules::object_type::ObjectCategory::Vehicle,
    )
    .find(|(ty, _)| ty.resource_gatherer)
}

/// Every type of `category` the rules' array holds, in array order, with its
/// id: the house's side or its prerequisites aside, so a caller can ask what a
/// type it may not build yet would need.
pub(super) fn all_class_types<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    category: crate::rules::object_type::ObjectCategory,
) -> impl Iterator<Item = (&'r ObjectType, InternedId)> {
    let count = rules.type_array_ids(category).len();
    (0..count).filter_map(move |index| {
        let ty = rules.type_array_at(category, i32::try_from(index).ok()?)?;
        let type_id = obs.type_id(&ty.id)?;
        Some((ty, type_id))
    })
}

/// Every type of `category` the house may build now, in the rules' array
/// order, with its id.
pub(super) fn class_types<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    category: crate::rules::object_type::ObjectCategory,
) -> impl Iterator<Item = (&'r ObjectType, InternedId)> {
    all_class_types(rules, obs, category)
        .filter(|(ty, _)| obs.can_build(rules, ty, true) != CanBuild::No)
        .filter(|(ty, _)| house_owns(rules, obs, ty))
}

/// The `[AI]` base-defense list of the house's own side: what the native
/// computer would answer a raid with, read for the same question here.
pub(super) fn base_defenses<'r>(rules: &'r RuleSet, obs: &Observation<'_>) -> &'r [String] {
    obs.side_index()
        .map_or(&[], |side| rules.base_defense_types(side))
}

/// What a defensive building's own weapons can reach.
///
/// The wishlist's "防御建筑不太会造防空…建议评估防御设施本身的主武器能力". The
/// answer is in the rules, not in a name list: a weapon names a projectile, and
/// the projectile carries `AA=` and `AG=` — the same pair the fire error reads
/// to decide whether a shot is legal (`weapon_class_bits`,
/// `src/sim/combat/combat_weapon.rs`). A mod that gives its tower an
/// anti-aircraft missile is answered without another table here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Armed {
    /// At least one firing slot reaches aircraft (`AA=yes`).
    pub(super) anti_air: bool,
    /// At least one firing slot reaches ground (`AG=yes`).
    pub(super) anti_ground: bool,
    /// The longest `Range=` among the firing slots, in cells: how far the
    /// structure covers without moving.
    pub(super) range: i32,
}

/// The `Armed` reading of one building type, from its own weapon slots.
pub(super) fn armament(rules: &RuleSet, ty: &ObjectType) -> Armed {
    let mut armed = Armed::default();
    for slot in 0..ty.weapon_record_count() {
        let Some(weapon) = ty.weapon_at(slot).and_then(|name| rules.weapon(name)) else {
            continue;
        };
        // `NeverUse=` is a scanner, not a weapon: a dog's jaw beside its
        // `NeverUse` scanner is how the scanner is told apart from the bite.
        if weapon.never_use {
            continue;
        }
        // `Range=` is in leptons — `256` per cell, `LEPTONS_PER_CELL_I32` —
        // and the tower's reach in cells is what the aim compares against a
        // Chebyshev distance. Rounded up, so a target in the cell the weapon's
        // edge falls in is still inside.
        armed.range = armed.range.max(
            (weapon.range_leptons.max(0) + crate::util::lepton::LEPTONS_PER_CELL_I32 - 1)
                / crate::util::lepton::LEPTONS_PER_CELL_I32,
        );
        match rules.weapon_projectile(weapon) {
            // A weapon naming no projectile section reads the reader's
            // defaults (AA=no, AG=yes), the same way the fire error does.
            None => armed.anti_ground = true,
            Some(projectile) => {
                armed.anti_air |= projectile.aa;
                armed.anti_ground |= projectile.ag;
            }
        }
    }
    armed
}

/// The defensive building the house should put up now.
///
/// Two answers, in the order the base needs them.
///
/// **The sky, while it is open.** A tower that cannot shoot up does nothing
/// about a bomber, and a base whose towers are all prism towers loses its
/// refinery to the first aircraft that arrives. So the ring is held to a mix:
/// while the house has fewer anti-air towers than one in [`ANTI_AIR_SHARE`] of
/// its ring, the pick is an anti-air one — the one that also shoots ground,
/// when the rules offer one.
///
/// **Otherwise the dearest thing the tech allows.** The `[AI]` list is the
/// native answer and it is empty for some sides (a player's own side in a mod,
/// or a side the list does not name), which left the house with no towers at
/// all. When it is empty, any buildable building whose `Primary=` is a weapon
/// is the answer: that key is the rules' own statement that the structure
/// fires.
///
/// The list's order is not a priority: for the Americans it names the pillbox
/// and the prism tower both, and taking the first buildable one bought a
/// pillbox every time for a whole match — the wishlist's "光棱塔 never appears".
/// A prism tower costs 1500 against a pillbox's 200 and needs `RADAR`, so the
/// dear one is what the tech level is asking for; the pillbox is the answer
/// before the radar stands and the fallback when nothing better is buildable.
///
/// `CanBuild` has already filtered by prerequisite and owner, so "buildable"
/// here means the house has the tree for it: the escalation is the tech, not a
/// guess about it.
pub(super) fn defense_building<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    census: &Census,
) -> Option<(&'r ObjectType, InternedId)> {
    let listed = base_defenses(rules, obs);
    let candidates: Vec<(&ObjectType, InternedId)> = if listed.is_empty() {
        class_types(rules, obs, ObjectCategory::Building)
            .filter(|(ty, _)| ty.weapon_at(0).is_some())
            .collect()
    } else {
        listed
            .iter()
            .filter_map(|name| {
                let ty = rules.object(name)?;
                let type_id = obs.type_id(name)?;
                (obs.can_build(rules, ty, true) != CanBuild::No && house_owns(rules, obs, ty))
                    .then_some((ty, type_id))
            })
            .collect()
    };
    if candidates.is_empty() {
        return None;
    }
    let (anti_air_towers, ring) = armed_defenses(rules, obs, census);
    // The sky has to be a real threat before the base pays for AA. `[NASAM]` is
    // 1500 credits and its missile has `AG=no`, so a house that buys one against
    // an enemy with no aircraft has spent the price of a prism tower on nothing
    // — and the wishlist asks for defences chosen by what they can shoot, not by
    // a quota. Once the enemy has shown aircraft, the mix holds.
    let enemy_air = census.threat[crate::rules::unit_role::Role::AntiAir.index()] > 0
        || census.enemies.iter().any(|enemy| {
            obs.object_type(rules, enemy.type_id).is_some_and(|ty| {
                ty.category == ObjectCategory::Aircraft || ty.jumpjet
            })
        });
    // A healthy two-refinery base needs at least one real AA launcher even
    // before the first bomber crosses current vision. Otherwise the opening
    // Kirow/Black Eagle volley kills the mine before a tower can be queued.
    // Beyond that single baseline, expand the AA share only on known air
    // pressure; do not waste an early one-refinery economy on SAM spam.
    let preventive_air_cover = census.refineries >= 2
        && ring >= 2 && anti_air_towers == 0;
    if (enemy_air || preventive_air_cover)
        && anti_air_towers * ANTI_AIR_SHARE <= ring
        && let Some(found) = candidates
            .iter()
            .filter(|(ty, _)| armament(rules, ty).anti_air)
            // A tower that shoots both ways is worth more than one that only
            // shoots up, and both are worth more than nothing.
            .max_by_key(|(ty, _)| {
                let armed = armament(rules, ty);
                (armed.anti_ground, obs.cost_of(rules, ty))
            })
    {
        return Some(*found);
    }
    // A nation's exclusive fortification (France's long-range cannon in
    // retail) is an actual weapon, not generic decorative base clutter. Its
    // type may be absent from [AI] BaseDefenses, which is shared by the whole
    // Allied side. Give a solvent base one such position per three defenses,
    // without stealing the urgent anti-air answer above.
    if census.refineries > 0 && census.harvesters > 0 && ring >= 2
        && let Some(country) = obs.country()
        && let Some(found) = class_types(rules, obs, ObjectCategory::Building)
            .filter(|(ty,_)| ty.is_base_defense && country_special(ty, &country))
            .filter(|(ty,_)| {
                let armed = armament(rules, ty);
                armed.range > 0 && armed.anti_ground
            })
            .filter(|(_,id)| census.type_count(*id) < (ring / 3).max(1))
            .max_by_key(|(ty,_)| (armament(rules,ty).range, obs.cost_of(rules,ty)))
    {
        return Some(found);
    }
    // The ground ring is chosen by what it can **shoot**, not by what it costs.
    //
    // It used to be `max_by_key(cost)`, which buys the dearest tower every
    // time. On the Allied side that is `[NASAM]`, the anti-air launcher, whose
    // missile is `AG=no`: a base that filled its whole ring with it had no
    // answer to anything on the ground. Measured on the 1v29 (team 3): every
    // single `Defense` answer was `NASAM`, and the loss ledger is 31 riflemen
    // killed by `HTNK` and 20 objects by `NABNKR` — armour the launcher cannot
    // touch — while the enemy lost one tower's worth of nothing.
    //
    // A tower that reaches both is best; then one that reaches the ground,
    // which is what a push is made of; then range, which is how much of the
    // base it covers without moving. Cost only breaks a tie, so a cheaper tower
    // that does the same job is preferred.
    candidates.into_iter()
        .filter(|(ty, _)| {
            let armed = armament(rules, ty);
            // Never fill the defense ring with an unarmed dummy, or a
            // dedicated AA launcher while nothing in the known war can fly.
            armed.range > 0 && (armed.anti_ground || (enemy_air && armed.anti_air))
        })
        .max_by_key(|(ty, _)| {
        let armed = armament(rules, ty);
        (
            armed.anti_ground && armed.anti_air,
            armed.anti_ground,
            armed.range,
            std::cmp::Reverse(obs.cost_of(rules, ty)),
            ty.id.clone(),
        )
    })
}

/// How many defences the house has, and how many of them can shoot at aircraft.
fn armed_defenses(rules: &RuleSet, obs: &Observation<'_>, census: &Census) -> (usize, usize) {
    let mut anti_air = 0;
    let mut ring = 0;
    for unit in &census.units {
        let Some(ty) = obs.object_type(rules, unit.type_id) else {
            continue;
        };
        // Only armed structures are defences. The yard's own gun is not one: it
        // is where the house lives, not part of the ring around it.
        if ty.category != ObjectCategory::Building
            || ty.construction_yard
            || armament(rules, ty).range <= 0
        {
            continue;
        }
        ring += 1;
        if armament(rules, ty).anti_air {
            anti_air += 1;
        }
    }
    (anti_air, ring)
}

/// How many ground defences one anti-air tower is worth.
///
/// One in three: a ring of prism towers with one patriot beside it answers both
/// a tank push and a bombing run, and a ring of patriots answers only the
/// second.
pub(super) const ANTI_AIR_SHARE: usize = 3;

/// How many defensive structures the house has: the `[AI]` list's types, or
/// a building that shoots when the list names none.
pub(super) fn defenses(rules: &RuleSet, obs: &Observation<'_>, census: &Census) -> usize {
    let named = base_defenses(rules, obs);
    if named.is_empty() {
        return census
            .units
            .iter()
            .filter(|unit| {
                obs.object_type(rules, unit.type_id).is_some_and(|ty| {
                    ty.category == ObjectCategory::Building && ty.weapon_at(0).is_some()
                })
            })
            .count();
    }
    count_in(obs, rules, census, named)
}

/// The `UnitRepair=` shed the house can build now (`[GADEPT]`
/// `UnitRepair=yes`, `ini/rulesmd.ini`): the one building a damaged unit can
/// enter, pay at, and leave repaired.
///
/// Read off the key rather than a name list, so a mod's depot is this same
/// type: the retreat already clicks whatever building answers `UnitRepair=`
/// (`census::repair_building`), and the build list has to buy that one.
pub(super) fn unit_repair_building<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    class_types(rules, obs, ObjectCategory::Building).find(|(ty, _)| ty.unit_repair)
}

/// The ore purifier: the structure that makes every load worth more.
///
/// `OrePurifier=yes` is the rules' own statement, so a mod that renames the
/// building or adds a second one is answered by the same query — the wishlist's
/// "我们不能写死任何东西".
///
/// It is not wanted early. `[GAOREP] Prerequisite=GATECH,PROC,GACNST` and
/// `Cost=2500`: it is worth what it costs only once there are bays to feed it,
/// which is why the plan asks for it after the second and third refineries and
/// behind a surplus. `BuildLimit=1` in the rules bounds it; the plan's own
/// `want: 1` agrees, so the two cannot disagree.
pub(super) fn ore_purifier_building<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    class_types(rules, obs, ObjectCategory::Building)
        .filter(|(ty, _)| ty.ore_purifier)
        .min_by_key(|(ty, _)| (obs.cost_of(rules, ty), ty.id.clone()))
}

/// How many of the house's buildings carry `OrePurifier=`.
pub(super) fn count_ore_purifiers(rules: &RuleSet, obs: &Observation<'_>) -> usize {
    count_building_type(rules, obs, |ty| ty.ore_purifier)
}

/// The `FactoryPlant=` structure: the industrial plant, `[NAINDP]` in retail.
///
/// `UnitsCostBonus=0.75` is a quarter off every vehicle, and `AIBuildThis=yes`
/// says the computer builds it in retail, so this is the native plan rather than
/// a VERA preference. Read off the flag, not the name.
pub(super) fn industrial_plant_building<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    class_types(rules, obs, ObjectCategory::Building)
        .filter(|(ty, _)| ty.factory_plant)
        .min_by_key(|(ty, _)| (obs.cost_of(rules, ty), ty.id.clone()))
}

/// How many `FactoryPlant=` buildings the house has.
pub(super) fn count_industrial_plants(rules: &RuleSet, obs: &Observation<'_>) -> usize {
    count_building_type(rules, obs, |ty| ty.factory_plant)
}

/// The `Cloning=yes` structure: the cloning vats, `[NACLON]` in retail.
///
/// The same flag `production_queue` reads when it decides a cloning house
/// produces two infantrymen per click, so the plan and the production line name
/// the same building — the wishlist's "克隆缸" with the key the rules actually
/// carry (`Cloning=yes`), not a name list.
pub(super) fn cloning_vats_building<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    class_types(rules, obs, ObjectCategory::Building)
        .filter(|(ty, _)| ty.cloning)
        .min_by_key(|(ty, _)| (obs.cost_of(rules, ty), ty.id.clone()))
}

/// How many `Cloning=` structures the house has.
pub(super) fn count_cloning_vats(rules: &RuleSet, obs: &Observation<'_>) -> usize {
    count_building_type(rules, obs, |ty| ty.cloning)
}

/// The centre whose `PowersUnit=` keeps a remote-control vehicle operational.
/// Native stock GAROBO names ROBO, but the rule is the relationship, not the
/// INI section name. Only make a control centre when its dependent powered
/// unit is a legal unit for this house, rather than spending on a useless shed.
pub(super) fn robot_control_building<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    class_types(rules, obs, ObjectCategory::Building)
        .filter(|(ty, _)| ty.powers_unit.as_deref().is_some_and(|name| {
            rules.object(name).is_some_and(|unit| unit.powered_unit
                && super::build::house_owns(rules, obs, unit))
        }))
        .min_by_key(|(ty, _)| (obs.cost_of(rules, ty), ty.id.clone()))
}

pub(super) fn count_robot_centres(rules: &RuleSet, obs: &Observation<'_>) -> usize {
    count_building_type(rules, obs, |ty| ty.powers_unit.is_some())
}

/// The `SpySat=yes` structure: the allied spy satellite uplink, `[GASPYSAT]`.
///
/// The native computer does not build it — `[AI] AIBuildThis=no` in the retail
/// rules — but auto play is the player's own hand, and the whole map on the
/// radar is worth more to a player than to a computer that already has the map.
/// Read off the flag, so a mod's uplink is the same query.
pub(super) fn spy_satellite_building<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    all_class_types(rules, obs, ObjectCategory::Building)
        .filter(|(ty, _)| ty.spy_sat
            && obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty))
        .min_by_key(|(ty, _)| (obs.cost_of(rules, ty), ty.id.clone()))
}

/// How many `SpySat=` structures the house has.
pub(super) fn count_spy_satellites(rules: &RuleSet, obs: &Observation<'_>) -> usize {
    count_building_type(rules, obs, |ty| ty.spy_sat)
}

/// How many of the house's buildings answer `is`, standing or still on the yard.
///
/// A structure the house has paid for and not put down is a structure it has:
/// counting only what stands is how the sweep bought eleven thousand spy
/// satellites in one match — each one finished, went into the yard, stopped
/// counting, and the next frame asked for another. The native count is the same
/// pair (`HouseTracking::owned_count` plus `FactoryRegistry::count_total`).
pub(super) fn count_building_type(
    rules: &RuleSet,
    obs: &Observation<'_>,
    is: impl Fn(&ObjectType) -> bool,
) -> usize {
    let standing = obs
        .own_entities()
        .filter(|entity| {
            obs.object_type(rules, entity.type_id)
                .is_some_and(|ty| is(&ty))
        })
        .count();
    let waiting: usize = obs
        .ready_buildings()
        .filter(|ready| {
            obs.object_type(rules, ready.type_id)
                .is_some_and(|ty| is(&ty))
        })
        .count();
    standing + waiting
}

/// The lab, preferring the one that authorises a power the house can use.
///
/// A super weapon is not granted by the power existing: it is granted by the
/// building that carries it (`SuperWeapon=` / `SuperWeapon2=`,
/// `src/rules/object_type.rs:3610-3611`, read by
/// `grant_provided_supers` in `src/sim/superweapon/mod.rs:1905`), and
/// `[AI] BuildTech=` names more than one lab. Taking the first one is how a
/// house spends a whole match holding a paradrop it was never authorised to
/// fire — which is what "the support powers are never used" turns out to be.
pub(super) fn tech_building<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    class_types(rules, obs, ObjectCategory::Building)
        .filter(|(ty, _)| rules.build_tech_types.iter().any(|name| *name == ty.id))
        .min_by_key(|(ty, id)| (u8::from(!grants_support(rules, ty)), *id))
}

/// Whether a building grants a power that changes the map: a missile, a
/// storm, a shield over the army, a warp.
///
/// The split is the same one [grants_support] makes, from the other side.
/// A support power is a look or a delivery and the lab already carries one;
/// a strike is what a superweapon plot is bought for, and the plot is a
/// building like any other -- [GAWEAT] SuperWeapon=WeatherStormSpecial,
/// [GACSPH] SuperWeapon=ChronoSphereSpecial, [NAMISL] NukeSilo=yes -- so the
/// rules answer which building this house may put up, and no name list has
/// to.
pub(super) fn grants_a_strike(rules: &RuleSet, ty: &ObjectType) -> bool {
    ty.nuke_silo
        || crate::sim::superweapon::type_super_weapons(ty)
            .filter_map(|name| rules.super_weapon(name))
            .any(|power| {
                // The offensive ones. Iron Curtain and Force Shield are left
                // out on purpose: both are a shield over the house's own army,
                // the lab already grants the Force Shield ([GATECH]
                // SuperWeapon=ForceShieldSpecial), and counting the lab as a
                // plot made the step see itself as already answered.
                matches!(
                    power.kind,
                    SuperWeaponKind::MultiMissile
                        | SuperWeaponKind::LightningStorm
                        | SuperWeaponKind::ChronoSphere
                        | SuperWeaponKind::PsychicDominator
                        | SuperWeaponKind::GeneticConverter
                )
            })
}

/// The building that would put a strike in the sidebar, when one may be built
/// now. None before the tree is open, which is the same answer the sidebar
/// gives.
/// Strategic abilities that this controller can actually use. Additional
/// Ares definitions follow the native type iterator, not a second name list.
fn strategic_kind(kind:SuperWeaponKind)->bool {
    matches!(kind,SuperWeaponKind::MultiMissile|SuperWeaponKind::LightningStorm
        |SuperWeaponKind::ChronoSphere|SuperWeaponKind::PsychicDominator
        |SuperWeaponKind::GeneticConverter|SuperWeaponKind::IronCurtain)
}

fn strategic_power_ids(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType)
    ->BTreeSet<InternedId>
{
    crate::sim::superweapon::type_super_weapons(ty).filter_map(|name|{
        let sw=rules.super_weapon(name)?;
        if !strategic_kind(sw.kind){return None;}
        // For stock rules a provider can satisfy its own auxiliary building
        // requirement. Extended availability remains conservatively native.
        let self_aux=!rules.ares_form()&&!cfg!(feature="phobos")
            &&sw.aux_building.as_ref().is_some_and(|aux|aux.eq_ignore_ascii_case(&ty.id));
        if !self_aux&&!obs.strategic_power_available(rules,name){return None;}
        obs.type_id(name)
    }).collect()
}

fn provided_strategic_powers(rules:&RuleSet,obs:&Observation<'_>)->BTreeSet<InternedId> {
    let mut types:BTreeSet<_>=obs.own_entities().filter(|e|e.health>0)
        .filter(|e|obs.object_type(rules,e.type_id).is_some_and(|ty|ty.category==ObjectCategory::Building))
        .map(|e|e.type_id).collect();
    types.extend(obs.ready_buildings().map(|e|e.type_id));
    types.into_iter().filter_map(|id|obs.object_type(rules,id))
        .flat_map(|ty|strategic_power_ids(rules,obs,ty)).collect()
}

fn missing_powers(owned:&BTreeSet<InternedId>,provided:&BTreeSet<InternedId>)->usize {
    provided.difference(owned).count()
}

fn strategic_candidates<'r>(
    rules:&'r RuleSet,obs:&Observation<'_>,owned:&BTreeSet<InternedId>,
)->std::vec::IntoIter<(&'r ObjectType,InternedId,usize)> {
    if !obs.super_weapons(){return Vec::new().into_iter();}
    let owned_types:BTreeSet<_>=obs.own_entities().filter(|e|e.health>0).map(|e|e.type_id).collect();
    all_class_types(rules,obs,ObjectCategory::Building).filter_map(move |(ty,id)|{
        if owned_types.contains(&id)||!strategic_facility(rules,ty){return None;}
        let missing=missing_powers(owned,&strategic_power_ids(rules,obs,ty));
        if missing==0||obs.can_build(rules,ty,true)!=CanBuild::Yes
            ||!obs.has_producer(rules,ty)||obs.in_production(rules,id)
            ||obs.cost_of(rules,ty)<=0{return None;}
        (missing>0).then_some((ty,id,missing))
    }).collect::<Vec<_>>().into_iter()
}

pub(super) fn strategic_building_where<'r>(
    rules:&'r RuleSet,obs:&Observation<'_>,first:bool,
    available:&impl Fn(&ObjectType,InternedId)->bool,
)->Option<(&'r ObjectType,InternedId)>{
    let owned=provided_strategic_powers(rules,obs);
    strategic_candidates(rules,obs,&owned)
        .filter(|(ty,id,_)|(!first||grants_a_strike(rules,ty))&&available(ty,*id))
        .min_by_key(|(ty,id,missing)|(!damages_a_base(rules,ty),std::cmp::Reverse(*missing),*id))
        .map(|(ty,id,_)|(ty,id))
}

pub(super) fn superweapon_building<'r>(
    rules:&'r RuleSet,obs:&Observation<'_>,
)->Option<(&'r ObjectType,InternedId)> {
    strategic_building_where(rules,obs,true,&|_,_|true)
}

fn strategic_facility(rules:&RuleSet,ty:&ObjectType)->bool {
    grants_a_strike(rules,ty)||crate::sim::superweapon::type_super_weapons(ty)
        .filter_map(|name|rules.super_weapon(name)).any(|sw|strategic_kind(sw.kind))
}

pub(super) fn count_strategic_facilities(rules:&RuleSet,obs:&Observation<'_>)->usize {
    count_building_type(rules,obs,|ty|strategic_facility(rules,ty))
}

pub(super) fn additional_superweapon_building<'r>(
    rules:&'r RuleSet,obs:&Observation<'_>,
)->Option<(&'r ObjectType,InternedId)> {
    strategic_building_where(rules,obs,false,&|_,_|true)
}

/// Whether a strike building's power takes hit points off a base rather than
/// moving the house's own army: a storm, a missile, a dominator.
fn damages_a_base(rules: &RuleSet, ty: &ObjectType) -> bool {
    ty.nuke_silo
        || crate::sim::superweapon::type_super_weapons(ty)
            .filter_map(|name| rules.super_weapon(name))
            .any(|power| {
                matches!(
                    power.kind,
                    SuperWeaponKind::MultiMissile
                        | SuperWeaponKind::LightningStorm
                        | SuperWeaponKind::PsychicDominator
                )
            })
}

/// How many of the house's standing buildings grant a strike, counting what is
/// on the map and not what is queued.
pub(super) fn superweapons(rules: &RuleSet, obs: &Observation<'_>, census: &Census) -> usize {
    census
        .by_type
        .iter()
        .filter(|(type_id, _)| {
            obs.object_type(rules, **type_id)
                .is_some_and(|ty| grants_a_strike(rules, ty))
        })
        .map(|(_, count)| *count)
        .sum()
}

/// Whether a building authorises one of the powers this brain aims at
/// something other than its own force: a paradrop, a spy plane, a reveal.
fn grants_support(rules: &RuleSet, ty: &ObjectType) -> bool {
    [ty.super_weapon.as_deref(), ty.super_weapon2.as_deref()]
        .into_iter()
        .flatten()
        .filter_map(|name| rules.super_weapon(name))
        .any(|power| {
            matches!(
                power.kind,
                SuperWeaponKind::ParaDrop
                    | SuperWeaponKind::AmerParaDrop
                    | SuperWeaponKind::SpyPlane
                    | SuperWeaponKind::PsychicReveal
                    | SuperWeaponKind::UnitDelivery
            )
        })
}

/// Whether the base has anything standing between a raid and its yard.
pub(super) fn base_defended(rules: &RuleSet, obs: &Observation<'_>, census: &Census) -> bool {
    count_in(obs, rules, census, base_defenses(rules, obs)) > 0
}

/// Whether the base can replace what it loses: a war factory for the
/// vehicles, a barracks for the infantry.
///
/// A push spends the army it was given, and a house with no factory to
/// replace it has traded its whole force for whatever it killed. That is why
/// this is the gate on attacking rather than a bigger army alone.
pub(super) fn can_replace_units(rules: &RuleSet, obs: &Observation<'_>, census: &Census) -> bool {
    owned_core(rules,obs,census,&rules.build_weapons_types,Group::Factory) > 0
        && owned_core(rules,obs,census,&rules.build_barracks_types,Group::Barracks) > 0
}

/// The building a production line needs, when the house has not got one: the
/// rules' own answer, read off `Factory=` rather than off a name list.
///
/// A line can only run where a factory of its category stands — `Aircraft` is
/// `Factory=AircraftType`, and the retail rules hold exactly two such
/// buildings, `GAAIRC` and `AMRADR`, both Allied: `[GAAIRC]
/// ForbiddenHouses=Americans` and `[AMRADR] RequiredHouses=Americans` split them
/// between the allied countries, and the Soviets have none at all. That is a
/// fact about the rules, not a gap in this brain, so the answer here is the
/// same `CanBuild` the sidebar asks.
///
/// `None` when the house already owns a factory of the category — the line
/// runs and there is nothing to build — or when nothing of the category is
/// buildable for it.
/// A legal coastal building that feeds the native Ship production line.
/// `Naval=yes` plus `Factory=UnitType` comes from the rules; the final
/// `Placement` check rejects inland maps and unsuitable shoreline geometries.
pub(super) fn naval_factory<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
) -> Option<(&'r ObjectType, InternedId)> {
    naval_factory_where(rules,obs,&|_,_|true)
}

/// Apply native legality, planner backoff, funds and other caller-specific
/// gates to each candidate BEFORE probing its site. A failed first [AI]
/// preference is not permission to hide every remaining legal berth.
pub(super) fn naval_factory_where<'r>(
    rules:&'r RuleSet,obs:&Observation<'_>,
    available:&impl Fn(&ObjectType,InternedId)->bool,
)->Option<(&'r ObjectType,InternedId)> {
    let mut seen=BTreeSet::new();
    let named=rules.shipyard_types.iter().filter_map(|name|
        Some((rules.object(name)?,obs.type_id(name)?)));
    named.chain(all_class_types(rules,obs,ObjectCategory::Building)
        .filter(|(ty,_)|ty.naval))
        .find(|(ty,id)|seen.insert(*id)
            &&ty.category==ObjectCategory::Building
            &&ty.factory_type()==Some(FactoryType::UnitType)
            &&house_owns(rules,obs,ty)
            &&obs.can_build(rules,ty,true)==CanBuild::Yes
            &&obs.has_producer(rules,ty)
            &&available(ty,*id)
            &&obs.naval_site_exists(rules,*id))
}

pub(super) fn line_factory<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    category: ProductionCategory,
) -> Option<(&'r ObjectType, InternedId)> {
    let factory = match category {
        ProductionCategory::Aircraft => FactoryType::AircraftType,
        ProductionCategory::Building | ProductionCategory::Defense => {
            return None;
        }
        // The infantry and vehicle plants are named by `[AI] Build*=` and are
        // already steps of this order; a naval yard needs water this brain does
        // not look for, so it is not asked for.
        ProductionCategory::Infantry | ProductionCategory::Vehicle | ProductionCategory::Ship => {
            return None;
        }
    };
    let candidates: Vec<(&ObjectType, InternedId)> =
        class_types(rules, obs, ObjectCategory::Building)
            .filter(|(ty, _)| ty.factory_type() == Some(factory))
            .collect();
    if candidates
        .iter()
        .any(|(_, type_id)| census.type_count(*type_id) > 0)
    {
        return None;
    }
    candidates.into_iter().next()
}

/// How many of the house's objects are one of `names`.
pub(super) fn count_in(
    obs: &Observation<'_>,
    _rules: &RuleSet,
    census: &Census,
    names: &[String],
) -> usize {
    census.count_named(obs, names)
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    use crate::sim::world::Simulation;

    /// The retail rival arena, needed to field real object types.
    ///
    /// The rules come from the repository's own `ini/` snapshot rather than a
    /// retail install, so this order — the thing a play test measures — is
    /// regression tested wherever the sources are checked out.
    fn arena(seed: u64) -> Option<(Simulation, RuleSet)> {
        let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules()?;
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules, seed);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        Some((sim, rules))
    }

    /// The ledger the order is decided from, built the way `think` builds it.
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
    fn ap020_r5a_generator_placement_is_not_a_second_purchase(){
        let (mut sim,rules)=arena(0xA205).expect("retail fixture required");
        let house=sim.interner.intern("Americans");
        let power=sim.interner.intern("GAPOWR");
        let refinery=sim.interner.intern("GAREFN");
        let obs=Observation::new(&sim,house);
        let mut out=Outbox::default();
        assert!(!generator_placement_pending(&rules,&obs,&out));
        out.intent(Intent::QueueProduction{type_id:power});
        assert!(!generator_placement_pending(&rules,&obs,&out));
        out.intent(Intent::PlaceBuilding{type_id:refinery,cell:(20,20)});
        assert!(!generator_placement_pending(&rules,&obs,&out));
        out.intent(Intent::PlaceBuilding{type_id:power,cell:(12,12)});
        assert!(generator_placement_pending(&rules,&obs,&out));
    }

    #[test]
    fn ap020_r5b_grid_wait_is_bounded_and_receipt_scoped(){
        assert!(grid_still_settling(515,694,true,true,0,0));
        assert!(grid_still_settling(516,694,true,false,0,0));
        assert!(!grid_still_settling(517,694,false,false,0,0));
        assert!(!grid_still_settling(600,694,true,false,0,200));
        assert!(!grid_still_settling(694,694,true,true,0,0));
    }

    #[test]
    fn ap020_r5b_first_core_can_use_commissioning_window(){
        let (mut sim,rules)=arena(0xA206).expect("retail fixture required");
        let owner=sim.interner.intern("Americans");
        let plant_id=sim.interner.intern("GAPOWR");
        for (name,x,y) in [("GACNST",8u16,8u16),("GAPOWR",16,8)]{
            sim.spawn_object(name,"Americans",x,y,255,&rules).expect("opening core");
        }
        let obs=Observation::new(&sim,owner);
        let mut brain=AssistBrain::new(0xA206);
        brain.census=ledger(&rules,&sim,owner);
        let at=obs.own_entities().find(|e|e.type_id==plant_id).expect("owned generator").cell;
        brain.grid_settle=Some(GridSettle{type_id:plant_id,cell:at,before:0,
            until:obs.tick().saturating_add(GRID_SETTLE_LIMIT)});
        let plant=rules.object("GAPOWR").unwrap();
        assert!(!available_structure(&brain,&rules,&obs,plant,plant_id));
        let chosen=settling_core(&brain,&rules,&obs).expect("legal first essential facility");
        assert_eq!(chosen.item,Item::Refinery);
        assert!(grid_can_wait_for_core(&brain,&rules,&obs,chosen.item,chosen.ty));
        assert!(!grid_can_wait_for_core(&brain,&rules,&obs,Item::Tech,chosen.ty));
    }

    #[test]
    fn ap020_r5b_declared_cap_never_unlocks_research(){
        assert!(automatic_tech_allowed(Some(3),3));
        assert!(!automatic_tech_allowed(Some(3),5));
        assert!(!automatic_tech_allowed(Some(3),-1));
        assert!(automatic_tech_allowed(None,5)); // still requires native Yes
        assert!(!declared_tech_allowed(None,5)); // speculation fails closed
        assert!(!declared_tech_allowed(Some(3),5));
        assert!(declared_tech_allowed(Some(3),2));
    }

    #[test]
    fn ap020_r5b_research_appointment_does_not_renew_same_type(){
        let mut brain=AssistBrain::new(0xA207);
        let a=InternedId::from_index(22);
        let b=InternedId::from_index(23);
        note_research_wait(&mut brain,a,100);
        note_research_wait(&mut brain,a,800);
        assert_eq!(brain.research_wait,Some((a,100+RESEARCH_WAIT_LIMIT)));
        note_research_wait(&mut brain,b,850);
        assert_eq!(brain.research_wait,Some((b,850+RESEARCH_WAIT_LIMIT)));
    }

    /// A placement click does not mean an object has appeared. The job must
    /// keep its candidate while the native queue and 15-frame L2 dedupe run,
    /// then move on only when the ready product is still present.
    #[test]
    fn site_job_waits_for_place_feedback_before_advancing() {
        let mut job = SiteJob::default();
        job.submitted((18, 22), 100);
        assert!(matches!(job.phase, SitePhase::AwaitingPlacement { cell: (18, 22) }));
        assert!(!job.ready(115));
        assert_eq!(job.attempt, 0, "no candidate is skipped by a new frame");
        assert!(job.ready(116));
        job.advance(116);
        assert_eq!(job.attempt, 1, "a tried location is not retried immediately");
        assert!(matches!(job.phase, SitePhase::Search));
    }

    /// A full command budget or native admission failure means the cell was
    /// never attempted. L2 tells the brain; only that exact queued cell may
    /// be reset, not an older refusal after the mission changed target.
    #[test]
    fn l2_refusal_keeps_the_same_building_site() {
        let ty = InternedId::from_index(22);
        let mut brain = AssistBrain::new(0xA17);
        brain.last_tick = 100;
        let mut job = SiteJob::default();
        job.submitted((18, 22), 100);
        brain.site_jobs.insert(ty, job);
        <AssistBrain as crate::sim::control::brain::Brain>::intents_refused(
            &mut brain,
            &[Intent::PlaceBuilding { type_id: ty, cell: (99, 99) }],
        );
        assert!(matches!(brain.site_jobs[&ty].phase, SitePhase::AwaitingPlacement { .. }),
            "a stale refusal must not touch a newer mission");
        <AssistBrain as crate::sim::control::brain::Brain>::intents_refused(
            &mut brain,
            &[Intent::PlaceBuilding { type_id: ty, cell: (18, 22) }],
        );
        let job = brain.site_jobs[&ty];
        assert_eq!(job.attempt, 0, "the rejected location was not tried");
        assert!(matches!(job.phase, SitePhase::Search));
        assert!(!job.ready(115), "a budget rejection must not cause a storm");
        assert!(job.ready(116));
    }

    /// Repeated Scatter requests cannot consume a whole match. The job keeps
    /// one foundation while clearing, then chooses a different one if the
    /// blocker has made no progress after the timeout. It never refunds the
    /// finished product.
    #[test]
    fn site_job_clearing_has_a_bound_and_preserves_the_ready_product() {
        let mut job = SiteJob::default();
        job.clear((21, 24), 100);
        assert!(!job.ready(129));
        assert!(job.ready(130));
        job.retried_clear(130);
        assert!(matches!(job.phase, SitePhase::Clearing { cell: (21, 24), since: 100 }));
        assert!(!job.ready(159));
        job.advance(280);
        assert_eq!(job.attempt, 1);
        assert!(matches!(job.phase, SitePhase::Search));
        job.no_space(300);
        assert!(matches!(job.phase, SitePhase::WaitingForSpace));
        assert!(!job.ready(449));
        assert!(job.ready(450));
    }

    /// Moving a tank out of a foundation is a separate Forces operation.
    /// Production-only never obtains permission to move any unit, even though
    /// the building itself may be ready to place.
    #[test]
    fn production_only_site_clearing_never_scatter_orders_units() {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(""))
            .expect("synthetic rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC1EA);
        let owner = sim.interner.intern("Americans");
        let obs = Observation::new(&sim, owner).with_work_scope(true, false, false);
        let mut out = Outbox::default();
        scatter_blockers(&obs, &mut out, &[77, 78]);
        assert!(out.orders.is_empty(), "site clearing cannot bypass Forces OFF");
        assert!(out.intents.is_empty(), "clearing must not synthesize a house click");
    }

    /// Congestion or a temporarily absent build area must never destroy a
    /// *completed and already-paid-for* structure. Without a construction
    /// yard there are no candidate anchors at all, so this is a reliable
    /// no-site regression without guessing about native placement geometry.
    #[test]
    fn a_finished_structure_without_any_site_waits_instead_of_cancelling() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        let plant = sim.interner.get("GAPOWR").expect("power plant type");
        let mut brain = AssistBrain::new(0xA17);
        brain.census.ready.push(plant);
        let obs = Observation::new(&sim, owner);
        let mut out = Outbox::default();
        place_finished(&mut brain, &rules, &obs, &mut out);
        assert!(out.intents.is_empty(),
            "no room is a pause, never a refund or a new building");
        assert!(!out.intents.iter().any(|intent| matches!(intent,
            Intent::CancelProduction { .. }
        )));
        assert!(brain.site_jobs.get(&plant).is_some_and(|job| job.retry_at > obs.tick()),
            "the completed plant is retained for a scheduled retry");
        assert_eq!(brain.census.ready, vec![plant]);
    }

    #[test]
    fn a_stalled_autoplay_wall_releases_its_native_strip_after_the_site_timeout() {
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::world::{FrameEffects, TickLane};

        let rules = crate::rules::retail_ini_fixture::retail_rulesmd_rules().expect("retail rules");
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules, 0xA17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        sim.session_mut_for_test().set_current_house_for_test(Some(owner));
        let type_id = sim.interner.get("GAWALL").expect("retail wall");
        for (name, x) in [("GACNST", 8), ("GAPILE", 16)] {
            sim.spawn_object(name, "Americans", x, 8, 255, &rules)
                .expect("production prerequisite");
        }
        sim.houses.get_mut(&owner).unwrap().economy_mut().set_credits_for_test(1_000);
        let frame = |sim: &mut Simulation, commands: &[CommandEnvelope]| {
            let visits = sim.production().factories().strip_visits_for_test(owner);
            sim.advance_app_frame(commands, &rules, 67, TickLane::Ordinary,
                &mut FrameEffects::default().with_production_strip(&visits)).expect("native frame");
        };
        let queue = CommandEnvelope::new(owner, 1, Command::QueueProduction { type_id });
        frame(&mut sim, &[queue]);

        let mut brain = AssistBrain::new(0xA17);
        brain.wall_build = Some(WallBuild { type_id, entity_id: None, ready_since: None, release_requested_at: None });
        observe_wall_build(&mut brain, &Observation::new(&sim, owner));
        assert!(brain.wall_build.as_ref().and_then(|wall| wall.entity_id).is_some());
        for _ in 0..1_200 {
            if Observation::new(&sim, owner).finished_product(ProductionCategory::Defense)
                == Some(type_id)
            {
                break;
            }
            frame(&mut sim, &[]);
        }
        let obs = Observation::new(&sim, owner);
        assert_eq!(obs.finished_product(ProductionCategory::Defense), Some(type_id));
        let paid = obs.credits();
        let ready_at = obs.tick();
        brain.census.ready.push(type_id);
        let mut out = Outbox::default();
        place_finished(&mut brain, &rules, &obs, &mut out);
        assert!(out.intents.is_empty());

        sim.session_mut_for_test().set_tick_for_test(ready_at + WALL_SITE_TIMEOUT_FRAMES);
        let obs = Observation::new(&sim, owner);
        let mut manual = AssistBrain::new(0xA17);
        manual.census.ready.push(type_id);
        place_finished(&mut manual, &rules, &obs, &mut out);
        assert!(out.intents.is_empty(), "a manually queued wall stays in the strip");
        place_finished(&mut brain, &rules, &obs, &mut out);
        assert_eq!(out.intents, vec![Intent::CancelProduction { type_id, all: false }]);
        assert!(brain.wall_order_after > obs.tick());

        let cancel = CommandEnvelope::new(owner, obs.tick() + 1, out.intents[0].clone().command());
        frame(&mut sim, &[cancel]);
        let obs = Observation::new(&sim, owner);
        assert_eq!(obs.finished_product(ProductionCategory::Defense), None);
        assert_eq!(obs.credits() - paid, obs.cost_of(&rules, rules.object("GAWALL").unwrap()));
        observe_wall_build(&mut brain, &obs);
        assert!(brain.wall_build.is_none(), "the observed native product left the leased strip");
    }

    /// The opening is the plant, then the barracks, then the income, then the
    /// tech: power is what every other structure's `Prerequisite=` asks for, the
    /// barracks is the cheaper production building and the one the engineer and
    /// the dog come out of, and the tree is unlocked before a second line or a
    /// second tower is bought.
    /// The industrial plant is selected by `FactoryPlant=yes`, not by name, and
    /// only for a house whose tree can reach it: `Prerequisite=NATECH,PROC` is
    // the Soviet tree, so an American house has no answer and is not offered
    // one.
    #[test]
    fn the_industrial_plant_is_chosen_by_its_factory_flag() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let soviet = sim.interner.intern("Russians");
        // Spread out: each foundation has to fit, and a yard's is 3x3.
        for (name, cell) in [
            ("NACNST", (16u16, 16u16)),
            ("NAREFN", (24, 16)),
            ("NATECH", (16, 24)),
        ] {
            sim.spawn_object(name, "Russians", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("place {name}"));
        }
        let obs = Observation::new(&sim, soviet);
        let (ty, _) = industrial_plant_building(&rules, &obs).expect("the plant is buildable");
        assert_eq!(ty.id.as_str(), "NAINDP", "`FactoryPlant=yes` names it");
        assert!(ty.factory_plant, "and the flag is what selected it");

        let american = sim.interner.intern("Americans");
        let obs = Observation::new(&sim, american);
        assert!(
            industrial_plant_building(&rules, &obs).is_none(),
            "the Allied house cannot build the Soviet plant"
        );
    }

    /// Each advanced structure is selected by the rules' own key, not by name,
    /// and only for a house whose tree can reach it.
    #[test]
    fn the_advanced_structures_are_chosen_by_their_own_keys() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let soviet = sim.interner.intern("Russians");
        // Spread out: each foundation has to fit, and a yard's is 3x3.
        for (name, cell) in [
            ("NACNST", (16u16, 16u16)),
            ("NAREFN", (24, 16)),
            ("NATECH", (16, 24)),
        ] {
            sim.spawn_object(name, "Russians", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("place {name}"));
        }
        let obs = Observation::new(&sim, soviet);
        let (ty, _) = industrial_plant_building(&rules, &obs).expect("the plant is buildable");
        assert_eq!(ty.id.as_str(), "NAINDP", "`FactoryPlant=yes` names it");
        assert!(ty.factory_plant, "and the flag is what selected it");
        let (ty, _) = cloning_vats_building(&rules, &obs).expect("the vats are buildable");
        assert_eq!(ty.id.as_str(), "NACLON", "`Cloning=yes` names it");
        assert!(ty.cloning, "and the flag is what selected it");
        // The uplink's `Owner=` list names every house in the retail rules, so
        // the Soviet house may build it too: the flag, not the faction, decides.
        let (ty, _) = spy_satellite_building(&rules, &obs).expect("the uplink is buildable");
        assert_eq!(ty.id.as_str(), "GASPYSAT", "`SpySat=yes` names it");
        assert!(ty.spy_sat);

        // An American house has neither tree and is offered neither.
        let american = sim.interner.intern("Americans");
        let obs = Observation::new(&sim, american);
        assert!(
            industrial_plant_building(&rules, &obs).is_none(),
            "the Allied house cannot build the Soviet plant"
        );
        assert!(
            cloning_vats_building(&rules, &obs).is_none(),
            "and it cannot build the Yuri vats"
        );
    }

    #[test]
    fn a_towers_armament_comes_from_its_own_weapons() {
        let Some((_sim, rules)) = arena(0xA17) else {
            return;
        };
        // The prism tower's `Primary=PrismShot` names `InvisibleHigh`, whose
        // `AA=` is no: it is a ground weapon, and the reading has to say so.
        let prism = rules.object("ATESLA").expect("the prism tower");
        let prism = armament(&rules, prism);
        assert!(prism.anti_ground, "the prism tower shoots ground");
        assert!(!prism.anti_air, "and it does not shoot aircraft");
        assert_eq!(prism.range, 8, "`Range=8` is eight cells");

        // The patriot's `Primary=RedEye2` names `AAHeatSeeker`, whose `AA=` is
        // yes: the anti-air tower the mix asks for.
        let patriot = rules.object("NASAM").expect("the patriot");
        let patriot = armament(&rules, patriot);
        assert!(patriot.anti_air, "the patriot shoots aircraft");
        assert!(!patriot.anti_ground, "and `AAHeatSeeker` is air-only");
        assert_eq!(patriot.range, 12, "`Range=12` is twelve cells");
    }

    #[test]
    fn the_opening_is_power_then_barracks_then_income_then_tech() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("an Allied Construction Yard");
        // `GAREFN` and `GAPILE` both want `Prerequisite=POWER,GACNST`
        // (ini/rulesmd.ini:11731, :11692), so the plant is the first thing the
        // list can answer at all.
        let ty = {
            let census = ledger(&rules, &sim, owner);
            let obs = Observation::new(&sim, owner);
            let budget = plan::budget(&rules, &obs, &census, None);
            plan::answer(&rules, &obs, &census, &budget, None)
                .expect("a base with nothing but a yard wants something")
                .ty
        };
        assert!(
            rules.build_power_types.iter().any(|name| name == &ty.id),
            "the first structure is the plant: {}",
            ty.id
        );

        sim.spawn_object("GAPOWR", "Americans", 20, 16, 255, &rules)
            .expect("a power plant");
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(5_000);

        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, None);
        let ty = plan::answer(&rules, &obs, &census, &budget, None)
            .expect("a base with power wants the next thing")
            .ty;
        assert!(
            rules.build_barracks_types.iter().any(|name| name == &ty.id),
            "the first production building is the barracks: {}",
            ty.id
        );

        // The barracks on the map: the income, because the production building
        // now stands there.
        sim.spawn_object("GAPILE", "Americans", 24, 24, 255, &rules)
            .expect("a barracks");
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, None);
        let ty = plan::answer(&rules, &obs, &census, &budget, None)
            .expect("a base with soldiers wants the next thing")
            .ty;
        assert!(
            rules.build_refinery_types.iter().any(|name| name == &ty.id),
            "the bay comes before the war factory: {}",
            ty.id
        );

        // With the opening in place and money in the wallet, the list answers
        // the tech chain and not a tower: the war factory first, because the
        // lab's own `Prerequisite=GAWEAP,RADAR,GACNST`, and then the aircraft
        // plant that stands in for the radar.
        sim.spawn_object("GAREFN", "Americans", 20, 20, 255, &rules)
            .expect("a refinery");
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, None);
        let chosen = plan::answer(&rules, &obs, &census, &budget, None)
            .expect("an open tree is what the house buys next");
        assert_eq!(
            chosen.item,
            plan::Item::Weapons,
            "the war factory is the lab's own prerequisite"
        );
        assert!(
            !base_defenses(&rules, &obs)
                .iter()
                .any(|name| name == &chosen.ty.id),
            "not a tower: {}",
            chosen.ty.id
        );

        sim.spawn_object("GAWEAP", "Americans", 28, 24, 255, &rules)
            .expect("a war factory");
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, None);
        let chosen = plan::answer(&rules, &obs, &census, &budget, None)
            .expect("the aircraft plant is what the tree asks for next");
        assert_eq!(chosen.item, plan::Item::Aircraft, "the tech stage");
        assert_eq!(chosen.ty.id, "AMRADR", "the Americans' aircraft plant");
    }

    /// The ring is chosen by what a tower can shoot, not by what it costs.
    ///
    /// Measured defect, 1v29 (team 3): every `Defense` answer was `NASAM`, the
    /// anti-air launcher, because the pick was `max_by_key(cost)` and the
    /// launcher is the dearer of the two cheap Allied towers. Its missile is
    /// `AG=no`, so the ring could not touch the ground, and the loss ledger is
    /// 31 riflemen killed by `HTNK` and 20 objects by `NABNKR`. `[GAPILL]` is
    /// the Allied tower that shoots ground.
    #[test]
    fn a_ground_tower_is_preferred_to_a_dearer_anti_air_one() {
        let Some((mut sim, rules)) = arena(0xDEF1) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        // The yard and a barracks: `[GAPILL] Prerequisite=BARRACKS,GACNST` and
        // `[NASAM]` the same list, so both are buildable and the choice is the
        // pick's own.
        sim.spawn_object("GACNST", "Americans", 12, 12, 255, &rules)
            .expect("a construction yard");
        sim.spawn_object("GAPILE", "Americans", 20, 20, 255, &rules)
            .expect("a barracks");
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let (ty, _) = defense_building(&rules, &obs, &census).expect("a tower the house can build");
        let armed = armament(&rules, ty);
        assert!(
            armed.anti_ground,
            "the ring has to answer armour; {} only reaches the air \
             (anti_air={}, range={})",
            ty.id, armed.anti_air, armed.range
        );
    }

    /// A structure the yard has finished and not yet put down is a structure the
    /// house owns. Counting the map was how an opening bought two power plants:
    /// the second was queued in the frames the first spent waiting for its cell.
    #[test]
    fn a_structure_waiting_for_a_cell_is_not_bought_again() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("an Allied Construction Yard");
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(5_000);

        let mut brain = AssistBrain::new(0xA17);
        brain.census = ledger(&rules, &sim, owner);
        // The plant is built and standing in the yard, waiting for its cell.
        let plant = sim.interner().get("GAPOWR").expect("the power plant type");
        brain.census.lines[crate::sim::strategy::assist::census::LINE_BUILDING].ready = Some(plant);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &brain.census, None);
        let mut out = Outbox::default();
        spend(&mut brain, &rules, &obs, &budget, &mut out);

        assert!(
            !out.intents
                .iter()
                .any(|intent| matches!(intent, Intent::QueueProduction { .. })),
            "the yard is holding a plant, not asking for a second: {:?}",
            out.intents
        );
    }

    #[test]
    fn ap020_r2_blocked_refinery_yields_to_legal_barracks(){
        let (mut sim,rules)=arena(0xA202).expect("retail fixture required");
        let owner=sim.interner.intern("Americans");
        for (name,x,y) in [("GACNST",8u16,8u16),("GAPOWR",16,8)]{
            sim.spawn_object(name,"Americans",x,y,255,&rules).expect("opening core");
        }
        let obs=Observation::new(&sim,owner);
        let census=ledger(&rules,&sim,owner);
        let budget=Budget{free:10000,committed:0,income:Some(0)};
        assert_eq!(next_building(&rules,&obs,&census,&budget,None).unwrap().item,Item::Refinery);
        let blocked=|ty:&ObjectType,_:InternedId|!ty.resource_destination;
        let next=next_building_for(&rules,&obs,&census,&budget,Some(2),|_|true,false,&blocked)
            .expect("a blocked refinery must not hide a legal barracks");
        assert_eq!(next.item,Item::Barracks);
        assert_eq!(next.ty.factory_type(),Some(FactoryType::InfantryType));
    }

    #[test]
    fn ap020_r2_captured_radar_provider_counts_even_without_named_preference(){
        let (mut sim,rules)=arena(0xA203).expect("retail fixture required");
        let owner=sim.interner.intern("Americans");
        let provider=rules.prerequisite_list(Group::Radar).iter().find_map(|entry|{
            let Prerequisite::Building(index)=*entry else{return None;};
            rules.type_array_at(ObjectCategory::Building,index)
        }).expect("a native RADAR prerequisite provider");
        sim.spawn_object(&provider.id,"Americans",24,24,255,&rules).expect("captured provider");
        let obs=Observation::new(&sim,owner);
        let census=ledger(&rules,&sim,owner);
        assert!(owned_core(&rules,&obs,&census,&[],Group::Radar)>0);
    }

    #[test]
    fn ap020_r5b_restricted_optional_tree_yields_to_native_core(){
        let (mut sim,rules)=arena(0xA208).expect("retail fixture required");
        let owner=sim.interner.intern("Americans");
        for (name,x,y) in [("GACNST",8u16,8u16),("GAPOWR",16,8)]{
            sim.spawn_object(name,"Americans",x,y,255,&rules).expect("opening core");
        }
        let obs=Observation::new(&sim,owner);
        let census=ledger(&rules,&sim,owner);
        let budget=Budget{free:10000,committed:0,income:Some(0)};
        let limited=|ty:&ObjectType,_:InternedId|!research_type(&rules,ty);
        let chosen=next_building_for(&rules,&obs,&census,&budget,Some(6),|_|true,false,&limited)
            .expect("legal economy must not wait for a prohibited lab");
        assert_eq!(chosen.item,Item::Refinery);
    }

    /// Losing the *last* refinery is an emergency even when advanced tech and
    /// barracks still stand. A passive defense tower cannot precede recovery.
    #[test]
    fn a_base_without_a_refinery_rebuilds_income_before_defenses() {
        let Some((mut sim, rules)) = arena(0xB17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, rx, ry) in [
            ("GACNST", 8u16, 8u16),
            ("GAPOWR", 16, 8),
            ("GAPILE", 8, 16),
            ("GAWEAP", 16, 16),
        ] {
            sim.spawn_object(name, "Americans", rx, ry, 255, &rules)
                .unwrap_or_else(|| panic!("spawn {name}"));
        }
        let census = ledger(&rules, &sim, owner);
        assert_eq!(census.refineries, 0);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, Some(0));
        let chosen = next_building(&rules, &obs, &census, &budget, None)
            .expect("refinery can be rebuilt");
        assert_eq!(chosen.item, Item::Refinery,
            "income restoration must outrank a first turret");
    }

    /// A surviving refinery with no miner and no vehicle factory needs the
    /// factory that makes miners *before* the normal tech or turret plan.
    #[test]
    fn zero_harvesters_without_a_war_factory_rebuilds_the_miner_line() {
        let Some((mut sim, rules)) = arena(0xC17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, x, y) in [
            ("GACNST", 8_u16, 8_u16),
            ("GAPOWR", 16, 8),
            ("GAREFN", 8, 16),
        ] {
            sim.spawn_object(name, "Americans", x, y, 255, &rules)
                .unwrap_or_else(|| panic!("spawn {name}"));
        }
        let census = ledger(&rules, &sim, owner);
        assert_eq!(census.harvesters, 0);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, Some(0));
        let chosen = next_building(&rules, &obs, &census, &budget, None)
            .expect("a war factory can restart the mine supply");
        assert_eq!(chosen.item, Item::Weapons);
    }

    /// The tech buildings are not what the harvester reserve is holding money
    /// back for.
    ///
    /// `earns_its_keep` knew only about power, income and the war factory, so a
    /// house short of a harvester refused to buy the lab — and a house that
    /// never buys the lab never gets the rest of the tree, which is how a match
    /// ended with no lab and no aircraft either. The lab is income one step
    /// removed: `[GAOREP] Prerequisite=GATECH,PROC,GACNST` is the oil derrick.
    #[test]
    fn the_tech_buildings_are_not_what_the_harvester_reserve_holds_money_for() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        let obs = Observation::new(&sim, owner);
        for name in ["GATECH", "AMRADR"] {
            let ty = obs
                .type_id(name)
                .and_then(|type_id| obs.object_type(&rules, type_id))
                .unwrap_or_else(|| panic!("{name} is in the rules"));
            assert!(
                earns_its_keep(&rules, ty),
                "{name} is not paid for out of the harvester reserve"
            );
        }
    }

    /// The aircraft plant comes from the rules, not from a name list: the only
    /// two buildings with `Factory=AircraftType` in the retail rules are
    /// `GAAIRC` and `AMRADR`, and which one a house may build is `CanBuild`'s
    /// answer. A side with neither — the Soviets, whose "air headquarters" is
    /// the `NARADR` radar tower with no production — gets no aircraft, because
    /// the rules give it none.
    #[test]
    fn the_aircraft_plant_is_the_rules_aircraft_factory() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (8u16, 8u16)),
            ("GAPOWR", (12, 8)),
            // `[AMRADR] Prerequisite=GAREFN,GACNST`.
            ("GAREFN", (16, 8)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let (plant, _) = line_factory(&rules, &obs, &census, ProductionCategory::Aircraft)
            .expect("the Americans have an aircraft plant");
        assert_eq!(plant.id, "AMRADR");
        assert_eq!(plant.factory_type(), Some(FactoryType::AircraftType));

        // Once it stands there is nothing more to build for that line.
        sim.spawn_object("AMRADR", "Americans", (16u16, 16u16).0, 16, 255, &rules)
            .expect("the plant");
        let census = ledger(&rules, &sim, owner);
        assert!(
            line_factory(
                &rules,
                &Observation::new(&sim, owner),
                &census,
                ProductionCategory::Aircraft
            )
            .is_none(),
            "the line's plant already stands"
        );
    }

    /// Two refineries are the cap. A third bay is the dearest structure in the
    /// game and pays only once the harvesters to fill it exist, so a house that
    /// keeps buying them never gets an army.
    #[test]
    fn the_third_refinery_is_off_the_table() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("a yard");
        sim.spawn_object("GAPOWR", "Americans", 12, 16, 255, &rules)
            .expect("a power plant");
        for cell in [(20u16, 20u16), (24, 24)] {
            sim.spawn_object("GAREFN", "Americans", cell.0, cell.1, 255, &rules)
                .expect("a refinery");
        }
        let census = ledger(&rules, &sim, owner);
        assert_eq!(census.refineries, 2, "two bays stand");
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, None);
        assert!(
            plan::answer(&rules, &obs, &census, &budget, None).is_none_or(|chosen| !rules
                .build_refinery_types
                .iter()
                .any(|name| name == &chosen.ty.id)),
            "a third refinery is not what the base builds next"
        );
    }

    /// One war factory is the target; the second is a surplus decision. A base
    /// that buys two lines before it has an army has bought throughput nothing
    /// is spending.
    #[test]
    fn the_second_war_factory_waits_for_a_surplus() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("a yard");
        sim.spawn_object("GAPOWR", "Americans", 12, 16, 255, &rules)
            .expect("a power plant");
        sim.spawn_object("GAREFN", "Americans", 20, 20, 255, &rules)
            .expect("a refinery");
        sim.spawn_object("GAPILE", "Americans", 24, 24, 255, &rules)
            .expect("a barracks");
        sim.spawn_object("GAWEAP", "Americans", 28, 28, 255, &rules)
            .expect("a war factory");
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(2_000);

        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, None);
        assert!(
            plan::answer(&rules, &obs, &census, &budget, None).is_none_or(|chosen| !rules
                .build_weapons_types
                .iter()
                .any(|name| name == &chosen.ty.id)),
            "a poor house with one war factory does not start another"
        );
    }

    /// A plant that is still building supplies its `Power=` scaled by the
    /// health it has built, so the balance reads a brownout for as long as the
    /// plant is being built. The base used to answer that with a second plant:
    /// the opening became two plants and one refinery, which is a base that
    /// paid for power it did not need.
    #[test]
    fn a_plant_that_is_building_is_the_plant_the_base_was_short_of() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("a yard");
        sim.spawn_object("GAREFN", "Americans", 20, 20, 255, &rules)
            .expect("a refinery");

        let mut census = ledger(&rules, &sim, owner);
        let plant = sim.interner().get("GAPOWR").expect("the plant's id");
        census.lines[crate::sim::strategy::assist::census::LINE_BUILDING].product = Some(plant);
        let obs = Observation::new(&sim, owner);
        assert!(
            obs.power_balance() < 0,
            "the plant on the line supplies nothing yet: {}",
            obs.power_balance()
        );
        assert!(
            !plan::power_short(&rules, &obs, &census),
            "the plant it is building is the plant it was short of"
        );
    }

    /// A structure the enemy destroyed is a structure the base buys again: the
    /// list counts what *stands*, so a nuclear missile that takes the plant
    /// leaves a house that answers `Power` on the next frame. This is the
    /// whole of "it does not rebuild after a strike" — no plan step is
    /// remembered past the object's own life.
    #[test]
    fn a_plant_that_was_destroyed_is_the_plant_the_base_buys_again() {
        let Some((mut sim, rules)) = arena(0xB01) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("a yard");
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, None);
        let chosen = next_building(&rules, &obs, &census, &budget, None)
            .expect("a base with no plant still has something to build");
        assert_eq!(
            chosen.item,
            plan::Item::Power,
            "the plant the base never had is the plant it buys"
        );

        // The same base with its plant standing: the step is answered.
        sim.spawn_object("GAPOWR", "Americans", 24, 20, 255, &rules)
            .expect("a plant");
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, None);
        let chosen = next_building(&rules, &obs, &census, &budget, None);
        assert!(
            chosen.is_none_or(|chosen| chosen.item != plan::Item::Power),
            "a plant that stands is not bought twice"
        );
    }

    /// The country gate is the rules': the GI's Owner list names the Allied
    /// countries and the conscript's names the Soviet ones, so an American
    /// house does not own a conscript and a Russian house does not own a GI.
    #[test]
    fn a_house_does_not_own_the_other_side_s_units() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let mut sim = crate::sim::world::Simulation::new();
        let american = sim.interner.intern("Americans");
        let russian = sim.interner.intern("Russians");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                american,
                0,
                Some(american),
                true,
                0,
                10,
            ));
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                russian,
                0,
                Some(russian),
                false,
                0,
                10,
            ));
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let gi = rules.object("E1").expect("the GI");
        let cona = rules.object("CONA").expect("the conscript");

        let obs = Observation::new(&sim, american);
        assert_eq!(
            obs.country().as_deref(),
            Some("Americans"),
            "the house has a country"
        );
        assert!(
            house_owns(&rules, &obs, gi),
            "the GI is the American house's own"
        );
        assert!(!house_owns(&rules, &obs, cona), "and the conscript is not");

        let obs = Observation::new(&sim, russian);
        assert!(
            house_owns(&rules, &obs, cona),
            "the conscript is the Russian house's own"
        );
        assert!(!house_owns(&rules, &obs, gi), "and the GI is not");
    }
    /// The building the plot step buys is the one the rules say grants a
    /// strike, not a name list of ours: `[GAWEAT] SuperWeapon=
    /// LightningStormSpecial` and `[NAMISL] SuperWeapon=NukeSpecial` are the
    /// same answer through different keys, and a power plant grants nothing.
    #[test]
    fn a_superweapon_plot_grants_a_strike_and_a_power_plant_does_not() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let weather = rules.object("GAWEAT").expect("the allied plot");
        assert!(
            grants_a_strike(&rules, weather),
            "the weather controller is a strike"
        );
        let plant = rules.object("GAPOWR").expect("the plant");
        assert!(!grants_a_strike(&rules, plant), "a power plant is not");
        let lab = rules.object("GATECH").expect("the lab");
        assert!(!grants_a_strike(&rules, lab), "and neither is the lab");
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v17_national_defense_tests {
    use super::*;

    #[test]
    fn special_defense_requires_this_country_not_its_generic_side() {
        let one = vec!["French".to_owned()];
        let allied = vec!["French".to_owned(), "Germans".to_owned()];
        assert!(country_special_tokens(&one, &[], "French"));
        assert!(!country_special_tokens(&one, &[], "Americans"));
        assert!(!country_special_tokens(&allied, &[], "French"));
        assert!(country_special_tokens(&allied, &one, "French"));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v18_dual_strip_tests {
    use super::*;

    #[test]
    fn defense_queue_cannot_spend_the_main_buildings_committed_money() {
        assert!(two_strip_budget_admits(4_000, 2_000, 1_500));
        assert!(!two_strip_budget_admits(3_000, 2_000, 1_500));
        assert!(!two_strip_budget_admits(1_000, 0, 1_200));
        assert!(two_strip_budget_admits(3_000, 2_000, 1_000));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v22_captured_foreign_factory_tests {
    use super::*;

    #[test]
    fn capturing_foreign_construction_yard_unlocks_foreign_owner_candidates() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
            else { return; };
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        let foreign_power = rules.object("NAPOWR").expect("Soviet power plant");
        let before = Observation::new(&sim, owner);
        assert!(!house_owns(&rules, &before, foreign_power));
        sim.spawn_object("NACNST", "Americans", 20, 20, 255, &rules)
            .expect("a captured Soviet yard owned by the allied player");
        let after = Observation::new(&sim, owner);
        assert!(house_owns(&rules, &after, foreign_power),
            "native CanBuild still checks power, prerequisites and limits");
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v30_foreign_tech_tests {
    use super::*;

    #[test]
    fn foreign_factory_side_is_its_yard_prerequisite_not_owner_list() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let allied = rules.object("GACNST").expect("allied yard");
        let soviet = rules.object("NACNST").expect("soviet yard");
        let allied_factory = rules.object("GAWEAP").expect("allied factory");
        let soviet_factory = rules.object("NAWEAP").expect("soviet factory");
        let allied_mask = rules.house_type_mask(&allied.owner);
        let soviet_mask = rules.house_type_mask(&soviet.owner);
        assert_ne!(allied_mask, soviet_mask);
        assert_eq!(producer_tech_mask(&rules, allied_factory), allied_mask);
        assert_eq!(producer_tech_mask(&rules, soviet_factory), soviet_mask);
        assert_ne!(rules.house_type_mask(&allied_factory.owner), allied_mask,
            "retail factory Owner= includes every side and cannot grant all tech");
    }

    #[test]
    fn foreign_tech_chain_is_linked_directly_to_its_own_yard() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let yard_id = rules.type_array_index(ObjectCategory::Building, "NACNST")
            .expect("soviet construction yard index");
        for name in ["NAPOWR", "NAHAND", "NAREFN", "NAWEAP", "NARADR", "NATECH"] {
            let ty = rules.object(name).expect("soviet tech step");
            assert!(ty.prerequisite.iter().any(|req| matches!(req,
                crate::rules::prerequisite::Prerequisite::Building(idx)
                    if *idx == yard_id)), "{name} must depend on the captured yard");
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v83_capital_buildings_do_not_follow_remote_capture_anchors() {
    assert!(core_plot(Some((165,128)),(160,139)));
    assert!(!core_plot(Some((165,128)),(198,108)));
    assert!(core_plot(Some((165,128)),(141,128)));
    assert!(!core_plot(Some((165,128)),(140,128)));
    let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else{return;};
    for name in ["GAOREP","GACSPH","GAWEAT","GASPYSAT","GATECH"] {
        assert!(protected_core_structure(&rules,rules.object(name).expect(name)));
    }
    assert!(!protected_core_structure(&rules,rules.object("GAREFN").expect("refinery")));
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v83_purifier_value_is_about_ore_not_truck_count() {
    assert!(purifier_stock_worth(400,25,0.25,2500));
    assert!(purifier_stock_worth(200,25,0.25,2500));
    assert!(!purifier_stock_worth(199,25,0.25,2500));
    assert!(purifier_stock_worth(100,50,0.25,2500));
    assert!(!purifier_stock_worth(1000,25,0.0,2500));
    assert!(!purifier_stock_worth(1000,25,f32::NAN,2500));
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v84_capital_uses_a_bounded_positive_return() {
    assert!(!capital_projection_worth(0,2500));
    assert!(!capital_projection_worth(1249,2500));
    assert!(capital_projection_worth(1250,2500));
    assert!(capital_projection_worth(2500,2500));
    assert!(!capital_projection_worth(1,0));
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn u12_portfolio_tracks_distinct_missing_powers() {
    let a=InternedId::from_index(1);
    let b=InternedId::from_index(2);
    let c=InternedId::from_index(3);
    let owned=BTreeSet::from([a,b]);
    assert_eq!(missing_powers(&owned,&BTreeSet::from([a,b])),0);
    assert_eq!(missing_powers(&owned,&BTreeSet::from([b,c])),1);
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap011_local_siege_keeps_a_real_economy_reserve(){
    assert_eq!(foundation_reserve(1400,700,false),4900);
    assert_eq!(foundation_reserve(1400,700,true),2100);
}

#[cfg(all(test, tests_sim_p_s))]
mod ap020_r2_opening_tests {
    use super::*;
    #[test]
    fn ap020_r2_funded_opening_keeps_real_economic_headroom(){
        assert!(funded_opening(6000,500,2000,500));
        assert!(!funded_opening(5999,500,2000,500));
        assert!(!funded_opening(10000,500,0,0));
        assert!(!funded_opening(10000,500,2000,-1));
    }
}
