//! V39: rule-driven answers to a visible powered defensive battery.
//!
//! The gun line is a production problem before it is a movement problem.
//! Keep selecting a legal standoff gun (including fragile V3/Prism vehicles),
//! a safely approached aircraft, or genuinely heavy armour until a *bounded*
//! counter group exists. A tank with a legal Attack is not automatically a
//! profitable tank to send through a longer-ranged tower's envelope.
//!
//! Every enemy fact here comes from the current player's visible projection.
//! A lost sighting is reconnaissance intelligence, never an Attack target.

use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::Goal;
use crate::sim::control::brain::Outbox;
use crate::sim::control::observation::{EnemyEntity, Observation};
use crate::sim::intern::InternedId;
use crate::sim::production::{CanBuild, ProductionCategory};

use super::AssistBrain;
use super::build;
use super::orders;
use super::squads::Role;
use super::tracked::TrackedKind;
use super::advance::cell_distance;

const COUNTER_CAP: usize = 4;
const AIR_RAID_ORDERS: usize = 3;

/// Maximum native weapon range, not `Range - MinimumRange`: the latter
/// underestimates both V3 (18/5) and Grand Cannon (15/3) when deciding who
/// can shoot *first*. MinimumRange is tested independently at fire time.
pub(super) fn max_range_cells(weapon: &crate::rules::weapon_type::WeaponType) -> i32 {
    let per_cell = crate::util::lepton::LEPTONS_PER_CELL_I32;
    weapon.range_leptons.max(0).div_euclid(per_cell)
        + i32::from(weapon.range_leptons.max(0).rem_euclid(per_cell) != 0)
}

pub(super) fn ground_reach(rules: &RuleSet, ty: &ObjectType) -> i32 {
    (0..ty.weapon_record_count()).filter_map(|slot| {
        let weapon = ty.weapon_at(slot).and_then(|name| rules.weapon(name))?;
        (!weapon.never_use && weapon.damage > 0
            && rules.weapon_projectile(weapon).is_some_and(|p| p.ag))
            .then_some(max_range_cells(weapon))
    }).max().unwrap_or(0)
}


/// Some powered defenses (the retail Yuri psychic tower in particular) have
/// no IsBaseDefense flag and deal control instead of direct HP damage. Their
/// weapon range still blocks ordinary short-range advances.
pub(super) fn dangerous_battery(rules: &RuleSet, ty: &ObjectType) -> bool {
    ty.category == ObjectCategory::Building
        && (ty.is_base_defense || super::tactics::mind_control_reach(rules, ty).is_some())
}

pub(super) fn battery_reach(rules: &RuleSet, ty: &ObjectType) -> i32 {
    ground_reach(rules, ty)
        .max(super::tactics::mind_control_reach(rules, ty).unwrap_or(0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Counter { Standoff, Air, Heavy }

#[derive(Debug, Clone, Copy)]
pub(super) struct Battery {
    pub(super) id: u64,
    pub(super) cell: (u16, u16),
    pub(super) reach: i32,
    pub(super) nearby_guns: usize,
}

fn is_flying(ty: &ObjectType) -> bool {
    ty.category == ObjectCategory::Aircraft || ty.balloon_hover
        || ty.jumpjet || ty.movement_zone == MovementZone::Fly
}

/// The retail V3 rangefinder has `Damage=1`, `Spawner=yes` and the
/// placeholder `Warhead=Special`: damage is done later by the spawned
/// rocket's `V3RocketDamage/V3Warhead`. A direct warhead check on the
/// rangefinder would discard precisely the long-range siege unit we need.
/// Resolve the *actual spawned missile* from the live rules instead of
/// relying on retail object names. Non-missile spawners retain their normal
/// weapon interaction semantics.
pub(super) fn effective_ground_warhead(
    rules: &RuleSet, launcher: &ObjectType,
    weapon: &crate::rules::weapon_type::WeaponType,
    target: &ObjectType,
) -> bool {
    let normal_head = || weapon.warhead.as_deref().and_then(|n| rules.warhead(n));
    let interaction = |head: &crate::rules::warhead_type::WarheadType| {
        !head.mind_control&&!head.is_locomotor&&!head.ivan_bomb&&!head.parasite
            &&!head.bomb_disarm&&!head.temporal
            && head.interaction(target.armor_id()).can_fire()
            && f64::from_bits(head.interaction(target.armor_id()).multiplier().bits()) > 0.0
    };
    if weapon.spawner {
        if let Some(family) = launcher.spawns.as_deref().filter(|s| !s.is_empty())
            .and_then(|s| rules.missile_spawn.family_of(s))
        {
            let rocket = rules.missile_spawn.params(family);
            return rocket.damage > 0 && rules.warhead(&rocket.warhead)
                .is_some_and(interaction);
        }
    }
    normal_head().is_some_and(interaction)
}

pub(super) fn valid_ground_reach(rules: &RuleSet, ty: &ObjectType, target: &ObjectType) -> i32 {
    if ty.gunner { return 0; } // Gunner uses its *current* occupant's weapon, not every slot.
    (0..ty.weapon_record_count()).filter_map(|slot| {
        let gun = ty.weapon_at(slot).and_then(|name| rules.weapon(name))?;
        if gun.never_use || gun.suicide || gun.damage <= 0
            || !rules.weapon_projectile(gun).is_some_and(|shot| shot.ag)
            || !effective_ground_warhead(rules,ty,gun,target)
        { return None; }
        let range = max_range_cells(gun);
        // A launcher with MinimumRange >= Range has no usable ring against
        // this object even though its maximum range looks attractive.
        (range > 0 && gun.minimum_range_leptons < gun.range_leptons)
            .then_some(range)
    }).max().unwrap_or(0)
}

fn viable(rules: &RuleSet, ty: &ObjectType, target: &ObjectType,
    defense_reach: i32, air_ok: bool) -> Option<(Counter, i32)> {
    if ty.naval || ty.speed <= 0 || ty.strength <= 0
        || ty.resource_gatherer || ty.construction_yard || ty.is_base_defense
        || !orders::is_combat_unit(rules, ty)
    { return None; }
    let range = valid_ground_reach(rules, ty, target);
    if range == 0 { return None; }
    if is_flying(ty) {
        // A balloon-hovering VehicleType uses the *vehicle* factory; a
        // Harrier uses an aircraft factory. Both need real anti-ground fire.
        return air_ok.then_some((Counter::Air, range));
    }
    if range > defense_reach + 1 {
        return Some((Counter::Standoff, range));
    }
    // Heavy armour is an explicit fallback, not another cheap IFV. If it
    // cannot trade at range, it must withstand a synchronized short assault.
    (ty.category == ObjectCategory::Vehicle && ty.strength >= 600)
        .then_some((Counter::Heavy, range))
}

/// The high-value tower currently visible in the *same* strategic theatre as
/// the attacking team. A faraway isolated gun does not consume the economy.
/// No perception memory is used to look up invisible entity types or status.
fn batteries(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->Vec<Battery>{
    let mut fronts:Vec<_>=super::advance::ordinary::front_targets(brain,obs)
        .into_iter().map(|(_,cell)|cell).collect();
    if let Some((_,_,cell))=brain.push_target {fronts.push(cell);}
    fronts.sort_unstable();
    fronts.dedup();
    // Read local combat presence from the shared spatial census rather
    // than the first 96 IDs of the global attack squad.
    let mut guns: Vec<_> = obs.visible_enemy_entities()
        .filter_map(|enemy| {
            let ty = obs.entity_type(rules, enemy.entity_id)?;
            if !dangerous_battery(rules, ty) || !obs.visible_enemy_building_operational(rules, enemy.entity_id)
            { return None; }
            let reach = battery_reach(rules, ty);
            if reach < 7 && !brain.asset_ops.clearance_gun(enemy.entity_id)
                && super::tactics::actor_control_reach(rules,obs,enemy.entity_id).is_none()
                { return None; }
            let near_front = fronts.iter().any(|cell|cell_distance(*cell,enemy.cell)<=22);
            let near_army=brain.census.near_controllable_combat(enemy.cell,
                reach.saturating_add(10).clamp(18,64) as u16);
            let mining_incident=brain.mine_incidents.get(&enemy.entity_id)
                .is_some_and(|(_,end)|obs.tick()<*end);
            (near_front || near_army || mining_incident || brain.asset_ops.clearance_gun(enemy.entity_id))
                .then_some((enemy.entity_id, enemy.cell, reach))
        }).collect();
    // Prefer the battery covering the current push; then its actual reach.
    guns.sort_unstable_by_key(|(id,cell,reach)| (
        !brain.mine_incidents.get(id).is_some_and(|(_,end)|obs.tick()<*end),
        !brain.asset_ops.clearance_gun(*id),
        fronts.iter().map(|at|cell_distance(*cell,*at)).min().unwrap_or(0),
        std::cmp::Reverse(*reach), *id));
    guns.into_iter().map(|(id,cell,reach)|Battery{id,cell,reach,nearby_guns:0}).collect()
}

/// The same local theater, but include live mobile controllers as well as
/// fixed defenses. A remote map sighting alone does not demand tech.
pub(super) fn local_obstruction(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)
    ->Option<(crate::sim::control::observation::EnemyEntity,i32)> {
    let fronts=super::advance::ordinary::front_targets(brain,obs);
    obs.visible_enemy_entities().filter_map(|e|{
        let ty=obs.object_type(rules,e.type_id)?;
        if ty.naval||is_flying(ty)||obs.visible_enemy_invulnerable(e.entity_id){return None;}
        let control=super::tactics::actor_control_reach(rules,obs,e.entity_id);
        let fixed=dangerous_battery(rules,ty)&&obs.visible_enemy_building_operational(rules,e.entity_id);
        let clearance=brain.asset_ops.clearance_gun(e.entity_id);
        if control.is_none()&&!fixed&&!clearance{return None;}
        let reach=control.unwrap_or(0).max(super::tactics::actor_reach(rules,obs,e.entity_id));
        if reach<=0{return None;}
        let local=clearance||fronts.iter().any(|(_,at)|cell_distance(*at,e.cell)<=22)
            ||brain.push_target.is_some_and(|(_,_,at)|cell_distance(at,e.cell)<=22)
            ||brain.census.near_controllable_combat(e.cell,reach.saturating_add(8).clamp(16,28) as u16);
        local.then_some((control.is_some(),clearance,reach,e))
    }).max_by_key(|(control,clearance,reach,e)|(*control,*clearance,*reach,std::cmp::Reverse(e.entity_id)))
        .map(|(_,_,reach,e)|(e,reach))
}

pub(super) fn focus(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->Option<Battery>{
    let guns=batteries(brain,rules,obs);
    let mut focus=*guns.first()?;
    focus.nearby_guns=guns.iter().filter(|e|cell_distance(e.cell,focus.cell)<=16).count();
    Some(focus)
}

/// An enemy AA weapon is relevant only if it has a real AA projectile and a
/// warhead that can affect this *candidate aircraft's* armour. Unpowered
/// defenses are not counted as operational firing positions.
// Static and observed AA share aa_weapon_reach below.

fn air_corridor_known(obs: &Observation<'_>, at: (u16,u16)) -> bool {
    // Visible tower != proved absence of AA outside the scout's view.
    // Require observations from at least two approaches around the tower.
    let surveyed = [(7,0),(-7,0),(0,7),(0,-7)]
        .into_iter().filter_map(|(dx,dy)| {
            let x = u16::try_from(i32::from(at.0)+dx).ok()?;
            let y = u16::try_from(i32::from(at.1)+dy).ok()?;
            obs.is_cell_in_playfield(x,y).then_some(obs.is_cell_visible(x,y))
        });
    surveyed.filter(|seen| *seen).take(2).count() >= 2
}

/// Combat aircraft only; a landed deployed ground weapon keeps its normal
/// ground policy. Spawned missiles and aircraft carrying scripted missions
/// remain owned by their native controllers.
pub(super) fn combat_air_actor(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->bool {
    obs.entity_type(rules,actor).is_some_and(|ty|!ty.spawned
        && (ty.category==ObjectCategory::Aircraft || ty.balloon_hover
            || (ty.jumpjet && !obs.is_deployed(actor))
            || ty.movement_zone==MovementZone::Fly))
}

/// A conventional persistent flying gun gets an independent air objective.
/// Capability and current mode, not its Infantry/Vehicle array or country,
/// determine the role. Specialists (control, bombs, transport, heroes)
/// keep their established owners.
pub(super) fn mobile_air_fighter(rules:&RuleSet,obs:&Observation<'_>,
    u:&super::census::Unit)->bool{
    u.traits.combat&&!u.traits.carries&&!u.traits.captures
        &&!u.traits.harvester&&!u.traits.yard_maker&&!u.traits.scout
        &&!u.traits.suicide&&!u.traits.irreplaceable&&!u.traits.spawned
        &&!u.traits.channels&&!u.traits.c4
        &&obs.entity_type(rules,u.entity_id).is_some_and(|ty|
            !ty.gunner&&!ty.open_topped&&ty.passengers<=0)
        &&u.slot!=super::census::Slot::Ship
        &&combat_air_actor(rules,obs,u.entity_id)
        &&!fixed_wing_actor(rules,obs,u.entity_id)
        &&!obs.is_deployed(u.entity_id)
        &&matches!(super::doctrine::actor_duty(rules,obs,u.entity_id),
            Some(super::doctrine::Duty::Line|super::doctrine::Duty::TankHunter
                |super::doctrine::Duty::Marksman))
}

pub(super) fn mobile_air_available(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,u:&super::census::Unit)->bool{
    let id=u.entity_id;
    brain.census.main_available(u)&&mobile_air_fighter(rules,obs,u)
        &&!brain.joint_ops.reserves(id)&&!super::advance::siege_member(brain,obs.tick(),id)
        &&!super::super_ops::owns_strike_actor(brain,id)
        &&!brain.tracked.held(obs.tick(),id)
        &&brain.tracked.tasks.get(id).is_none()
        &&brain.tracked.paused_override(id).is_none()
        &&!brain.census.factory_handoffs.contains_key(&id)
        &&!brain.specialist_shuttles.contains_key(&id)
        &&!brain.specialist_shuttles.values().any(|trip|trip.has_passenger(id))
        &&!brain.recon.sweeping(id)
        &&!obs.own_warp_in_progress(id)&&!obs.own_repair_service(rules,id)
        &&!brain.safety.reserved(rules,obs,u)
        &&![Role::Scout,Role::Harass].iter().any(|role|
            brain.squads.squad(*role).is_some_and(|s|s.members.contains(&id)))
        &&!(brain.blackout.is_some()&&brain.squads.squad(Role::Attack)
            .is_some_and(|s|s.members.contains(&id)))
}

/// Conventional airport-bound armed aircraft own their native sortie,
/// not the ground squad's destination. Other aircraft (transports,
/// jumpjets, spawned missiles) keep their own existing lifecycle.
pub(super) fn fixed_wing_actor(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->bool {
    obs.entity_type(rules,actor).is_some_and(|ty|
        ty.category==ObjectCategory::Aircraft && ty.airport_bound && !ty.spawned
            && ty.passengers<=0)
}

/// Rule/actor-specific AA, including a gunner's current weapon and mobile
/// AA. Only visible operational enemies contribute. A fixed-wing sortie
/// must reach the target area, not just be nominally within weapon range.
fn aa_weapon_reach(rules:&RuleSet,gun:&ObjectType,weapon:&crate::rules::weapon_type::WeaponType,
    plane:&ObjectType)->i32 {
    if weapon.never_use || !rules.weapon_projectile(weapon).is_some_and(|p|p.aa)
    {return 0;}
    let control=weapon.warhead.as_deref().and_then(|n|rules.warhead(n))
        .is_some_and(|head|head.mind_control);
    if (control && !plane.immune_to_psionics)
        || ((weapon.damage>0 || weapon.spawner)
            && effective_ground_warhead(rules,gun,weapon,plane)) {
        max_range_cells(weapon)
    }else{0}
}

/// Fixed batteries remain a no-sortie area even if momentarily without
/// power. Their real type and location are known, not their future power.
/// A moving or elite gun uses its current observed weapon.
fn live_aa_reach(rules:&RuleSet,obs:&Observation<'_>,gun:u64,actor:u64)->i32 {
    let (Some(ty),Some(plane))=(obs.entity_type(rules,gun),obs.entity_type(rules,actor))
        else{return 0;};
    let actual=(0..ty.weapon_record_count()).filter_map(|slot|
        obs.observed_actor_weapon(rules,gun,slot))
        .map(|w|aa_weapon_reach(rules,ty,w,plane)).max().unwrap_or(0);
    if ty.category==ObjectCategory::Building {
        actual.max(static_aa_reach(rules,ty,plane))
    }else{actual}
}

fn static_aa_reach(rules:&RuleSet,ty:&ObjectType,plane:&ObjectType)->i32 {
    (0..ty.weapon_record_count()).filter_map(|slot|
        ty.weapon_at(slot).and_then(|name|rules.weapon(name)))
        .map(|w|aa_weapon_reach(rules,ty,w,plane)).max().unwrap_or(0)
}

pub(super) fn fixed_aa_type(rules:&RuleSet,ty:&ObjectType)->bool {
    ty.category==ObjectCategory::Building && (0..ty.weapon_record_count())
        .filter_map(|slot|ty.weapon_at(slot).and_then(|name|rules.weapon(name)))
        .any(|w|!w.never_use && rules.weapon_projectile(w).is_some_and(|p|p.aa)
            && (w.damage>0 || w.spawner || w.warhead.as_deref()
                .and_then(|n|rules.warhead(n)).is_some_and(|head|head.mind_control)))
}

fn aa_margin(ty:&ObjectType)->i32 {
    if ty.category==ObjectCategory::Building {
        let (w,h)=ty.foundation.dimensions();
        2+i32::from(w.max(h).max(1))
    }else{2}
}

/// Only the recorded type/cell is read for remembered hostile AA. A
/// concealed real entity or its current operational state is never read.
pub(super) fn remembered_air_envelopes(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    known:impl Iterator<Item=EnemyEntity>)->Vec<super::safety::Envelope> {
    let Some(plane)=obs.entity_type(rules,actor) else{return Vec::new();};
    known.filter(|e|!obs.is_cell_visible(e.cell.0,e.cell.1)).filter_map(|e|{
        let ty=obs.object_type(rules,e.type_id)?;
        let reach=static_aa_reach(rules,ty,plane);
        (reach>0).then_some(super::safety::Envelope{at:e.cell,reach:reach+aa_margin(ty)})
    }).collect()
}

pub(super) fn air_envelopes(rules:&RuleSet,obs:&Observation<'_>,actor:u64)
    ->Vec<super::safety::Envelope> {
    obs.visible_enemy_entities().filter_map(|e|{
        let ty=obs.object_type(rules,e.type_id)?;
        let reach=live_aa_reach(rules,obs,e.entity_id,actor);
        (reach>0).then_some(super::safety::Envelope{at:e.cell,reach:reach+aa_margin(ty)})
    }).collect()
}

#[cfg(all(test, tests_sim_p_s))]
fn air_leg_clear(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    from:(u16,u16),to:(u16,u16))->bool {
    super::safety::safe_leg(&air_envelopes(rules,obs,actor),from,to,false)
}

/// Sample the already explored corridor, not hidden enemy occupancy.
/// Unknown territory is not evidence of an AA-free sortie.
fn surveyed_air_leg(obs:&Observation<'_>,from:(u16,u16),to:(u16,u16))->bool {
    let dx=i32::from(to.0)-i32::from(from.0);
    let dy=i32::from(to.1)-i32::from(from.1);
    let n=(dx.abs().max(dy.abs())+3)/4;
    let n=n.max(1);
    (0..=n).all(|i|{
        let x=(i32::from(from.0)+dx*i/n) as u16;
        let y=(i32::from(from.1)+dy*i/n) as u16;
        obs.is_cell_in_playfield(x,y) && obs.is_cell_revealed(x,y)
    })
}

fn surveyed_air_target(obs:&Observation<'_>,to:(u16,u16))->bool {
    obs.is_cell_visible(to.0,to.1)
        && [(8i32,0),(-8,0),(0,8),(0,-8)].into_iter().filter_map(|(dx,dy)|{
            let x=u16::try_from(i32::from(to.0)+dx).ok()?;
            let y=u16::try_from(i32::from(to.1)+dy).ok()?;
            obs.is_cell_in_playfield(x,y).then_some(obs.is_cell_revealed(x,y))
        }).filter(|seen|*seen).take(2).count()>=2
}

/// Destination, outbound flight, and return leg all need clearance.
/// Unlike a ground standoff weapon, a fixed-wing aircraft must pass the
/// target region and then return to a native compatible pad.
pub(super) fn air_sortie_safe(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    from:(u16,u16),to:(u16,u16),guns:&[super::safety::Envelope])->bool {
    if obs.out_of_ammo(actor) || !surveyed_air_target(obs,to)
        || !surveyed_air_leg(obs,from,to)
        || !super::safety::safe_leg(guns,from,to,false) {return false;}
    let Some(ty)=obs.entity_type(rules,actor) else{return false;};
    if ty.category==ObjectCategory::Aircraft && ty.airport_bound {
        let Some((_,dock))=obs.own_air_sortie_dock(rules,actor) else{return false;};
        surveyed_air_leg(obs,to,dock) && super::safety::safe_leg(guns,to,dock,false)
    }else{true}
}

/// A persistent aircraft fires from its current location, unlike an
/// airport-bound sortie which must fly through and return from the region.
fn air_contact_leg(guns:&[super::safety::Envelope],from:(u16,u16),to:(u16,u16),
    fixed:bool)->bool{
    super::safety::safe_leg(guns,from,if fixed{to}else{from},false)
}

/// A sortie already at a visible, native-reachable target has completed
/// its reconnaissance approach. Do not require the imaginary surrounding
/// fog-sampling ring again before it is allowed to drop its payload.
pub(super) fn air_contact_safe(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    target:u64,from:(u16,u16),to:(u16,u16),guns:&[super::safety::Envelope])->bool {
    if !combat_air_actor(rules,obs,actor) || obs.out_of_ammo(actor)
        || !obs.is_cell_visible(to.0,to.1) || !obs.visible_enemy_contains(target)
        || !obs.is_hostile(target) || obs.visible_enemy_invulnerable(target)
        || obs.engage(rules,actor,target)!=crate::sim::control::observation::Engage::Ready
        || !obs.can_hurt(rules,actor,target) {return false;}
    if !fixed_wing_actor(rules,obs,actor){
        // A persistent gun already in its real firing range need not fly
        // THROUGH its target cell. Final safety still examines the native
        // pursuit whenever the target moves out of range.
        return air_contact_leg(guns,from,to,false);
    }
    air_contact_leg(guns,from,to,true)
        &&obs.own_air_sortie_dock(rules,actor).is_some_and(|(_,dock)|
            super::safety::safe_leg(guns,to,dock,false))
}

pub(super) fn air_attack_safe(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64)->bool {
    if !combat_air_actor(rules,obs,actor){return true;}
    let (Some(from),Some(to))=(obs.observed_object_cell(actor),obs.observed_object_cell(target))
        else{return false;};
    let guns=air_envelopes(rules,obs,actor);
    air_contact_safe(rules,obs,actor,target,from,to,&guns)
        || air_sortie_safe(rules,obs,actor,from,to,&guns)
}

pub(super) fn air_attack_move_safe(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    to:(u16,u16))->bool {
    !combat_air_actor(rules,obs,actor) || obs.observed_object_cell(actor).is_some_and(|from|
        air_sortie_safe(rules,obs,actor,from,to,&air_envelopes(rules,obs,actor)))
}

/// `from`: actual air unit's position when issuing Attack, or None when
/// evaluating a *future* build. Known guns on the approach must be respected.
fn air_approach_clear(rules: &RuleSet, obs: &Observation<'_>, battery: Battery,
    plane: &ObjectType, from: Option<(u16,u16)>) -> bool {
    if !air_corridor_known(obs, battery.cell) { return false; }
    !obs.visible_enemy_entities().any(|enemy| {
        let Some(ty) = obs.entity_type(rules, enemy.entity_id) else { return false; };
        let reach = static_aa_reach(rules,ty,plane);
        let margin=aa_margin(ty);
        reach>0 && (cell_distance(enemy.cell,battery.cell)<=reach+margin
            || from.is_some_and(|start|orders::path_crosses(
                &[enemy.cell],start,battery.cell,reach+margin)))
    })
}

#[derive(Clone, Copy)]
struct Choice<'r> {
    ty: &'r ObjectType,
    id: InternedId,
    category: ProductionCategory,
    kind: Counter,
    range: i32,
    price: i32,
}

/// Evaluate all *currently native-buildable* aircraft and ground vehicles,
/// before choosing which factory may spend this frame. A Soviet V3 and an
/// Allied Prism can both win a range trade despite only 150 HP; the V33
/// `strength>=300` filter accidentally excluded both from the build list.
fn choice<'r>(brain: &AssistBrain, rules: &'r RuleSet,
    obs: &Observation<'_>, battery: Battery, free:i32) -> Option<Choice<'r>> {
    let tower = obs.entity_type(rules, battery.id)?;
    let mut options = Vec::new();
    for (category, line) in [
        (ObjectCategory::Vehicle, ProductionCategory::Vehicle),
        (ObjectCategory::Aircraft, ProductionCategory::Aircraft),
    ] {
        if brain.census.line(line).busy() {continue;}
        for (ty, id) in build::all_class_types(rules, obs, category) {
            if obs.can_build(rules, ty, true) != CanBuild::Yes || !obs.has_producer(rules, ty)
                || !super::composition::air_stock_allows(rules,obs,ty) { continue; }
            let clear = is_flying(ty) && air_approach_clear(rules,obs,battery,ty,None);
            let Some((kind,range)) = viable(rules,ty,tower,battery.reach,clear) else { continue; };
            // This module should not pretend to have a production facility
            // just because a prerequisite name was satisfied.
            if category == ObjectCategory::Aircraft && !obs.own_entities().any(|entity|
                obs.object_type(rules, entity.type_id).is_some_and(|building|
                    building.factory_type() == Some(
                        crate::rules::object_type::FactoryType::AircraftType))) { continue; }
            let price = obs.cost_of(rules,ty);
            if price<=0 || price>free || obs.in_production(rules,id) {continue;}
            options.push(Choice { ty,id,category:line,kind,range,price });
        }
    }
    // True winning-range weapons outrank hazardous air runs. When no ground
    // standoff is obtainable, *observably* clear airspace beats a frontal
    // armour exchange. Heavy armour is the last, assembled option.
    options.into_iter().max_by_key(|option| {
        let priority = match option.kind { Counter::Standoff => 3,
            Counter::Air => 2, Counter::Heavy => 1 };
        (priority, option.range,
            if option.kind == Counter::Heavy { option.ty.strength } else { 0 },
            std::cmp::Reverse(brain.census.type_count(option.id)),
            std::cmp::Reverse(option.price), std::cmp::Reverse(option.id))
    })
}

fn desired_count(kind: Counter, reach: i32, towers: usize) -> usize {
    let base: usize = match kind { Counter::Standoff => 2,
        Counter::Air => 3, Counter::Heavy => 6 };
    (base + usize::from(reach >= 11) + usize::from(towers >= 3)).min(
        if kind == Counter::Heavy { 8 } else { COUNTER_CAP })
}

/// Count *the whole counter category* instead of only one unit name. Owning
/// two different standoff cannons is as useful as two identical cannons.
fn counter_held(brain: &AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, battery: Battery, kind: Counter) -> usize {
    let Some(tower) = obs.entity_type(rules, battery.id) else { return 0; };
    brain.census.units.iter().filter(|unit| unit.traits.combat && !unit.traits.spawned
        && !unit.hand && unit.health_permille > 0 && !unit.traits.harvester
        && !unit.traits.yard_maker)
        .filter(|unit| obs.entity_type(rules,unit.entity_id).is_some_and(|ty| {
            // Stock is not the same as an immediately usable sortie. An
            // aircraft rearming or on a different route still occupies its
            // procurement allocation; readiness is evaluated by air orders.
            let clear = kind == Counter::Air && is_flying(ty);
            viable(rules,ty,tower,battery.reach,clear)
                .is_some_and(|(k,_)| k == kind)
        })).take(12).count()
}

/// A siege battalion cannot buy a Prism/V3/other advanced standoff cannon
/// until its *native* prerequisite structure exists. Without a persistent
/// research request the cheap barracks and factory cycles exhaust the wallet
/// before any laboratory becomes affordable.
pub(super) fn technology_step<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>,
) -> Option<super::plan::Chosen<'r>> {
    if brain.mobilization.active() || brain.census.fighters < 10 || brain.census.refineries == 0
        || brain.census.harvesters == 0 || brain.director.under_attack_now()
        || brain.director.recovering_income()
        || build::count_in(obs, rules, &brain.census, &rules.build_tech_types) > 0
    { return None; }
    let battery = focus(brain, rules, obs)?;
    let tower = obs.entity_type(rules, battery.id)?;
    let already_ranged = brain.census.units.iter().any(|unit| unit.health_permille > 0 && !unit.traits.spawned
        && obs.entity_type(rules, unit.entity_id)
            .is_some_and(|ty| valid_ground_reach(rules, ty, tower) > battery.reach + 1));
    if already_ranged { return None; }
    let (item, selected) = if let Some(lab) = build::tech_building(rules, obs) {
        (super::plan::Item::Tech, lab)
    } else if build::count_in(obs, rules, &brain.census, &rules.build_radar_types) == 0 {
        (super::plan::Item::Radar,
            build::first_buildable(rules, obs, &rules.build_radar_types)?)
    } else { return None; };
    Some(super::plan::Chosen {
        step: None, item, ty: selected.0, type_id: selected.1,
    })
}

/// Single owner for counter funding and purchase. A busy line, already held
/// stock, impossible funding horizon or current emergency returns no request.
/// This is a proposal, not an accepted native purchase.
pub(super) fn procurement<'r>(
    brain: &AssistBrain, rules: &'r RuleSet, obs: &Observation<'_>,
    free: i32, income: Option<i32>,
) -> Option<(ProductionCategory, &'r ObjectType, InternedId)> {
    if brain.mobilization.active() || brain.census.refineries == 0
        || brain.census.harvesters == 0 || brain.director.under_attack_now()
        || brain.director.recovering_income() || brain.director.recovering_under_fire() || brain.siege_charge.is_some() {
        return None;
    }
    let battery = focus(brain,rules,obs)?;
    if counter_held(brain,rules,obs,battery,Counter::Standoff)
        >=desired_count(Counter::Standoff,battery.reach,battery.nearby_guns) {
        return None;
    }
    let picked = choice(brain,rules,obs,battery,free)?;
    if picked.kind==Counter::Heavy
        && counter_held(brain,rules,obs,battery,Counter::Air)
            >=desired_count(Counter::Air,battery.reach,battery.nearby_guns) {
        return None;
    }
    if brain.census.line(picked.category).busy()
        || obs.in_production(rules,picked.id)
        || !super::economy::can_save_for(free,picked.price,income)
        || counter_held(brain,rules,obs,battery,picked.kind)
            >= desired_count(picked.kind,battery.reach,battery.nearby_guns) {
        return None;
    }
    Some((picked.category,picked.ty,picked.id))
}

/// Prevent per-second micro from breaking the siege gate by giving a
/// short-ranged line unit a solo Attack on a live tower. Real synchronized
/// heavy charges and emergency defence remain owned by their commanders.
pub(super) fn avoid_solo_tower_attack(
    rules: &RuleSet, obs: &Observation<'_>, actor: u64, target: u64,
) -> bool {
    let Some(tower) = obs.entity_type(rules,target) else { return false; };
    if !dangerous_battery(rules, tower) || !obs.visible_enemy_building_operational(rules,target) {
        return false;
    }
    let Some(actor_ty) = obs.entity_type(rules,actor) else { return false; };
    if is_flying(actor_ty) { return false; }
    let hostile_range = super::tactics::actual_threat_reach(rules,obs,target,actor)
        .max(battery_reach(rules, tower));
    let friendly_range = super::tactics::actual_threat_reach(rules,obs,actor,target);
    hostile_range >= 7 && friendly_range <= hostile_range + 1
}

/// A proposal to move into a safe firing annulus or fire from it. The
/// native mission remains authoritative. Never replace a not-yet-in-range
/// Move with Attack, which would restart the chase through the gunline.
pub(super) fn work_battery(tracker: &mut super::tracked::Tracker, trace: Option<u64>,
    rules: &RuleSet, obs: &Observation<'_>, out: &mut Outbox,
    unit: &super::census::Unit, target: u64, at: (u16,u16), search: bool) -> bool {
    let id = unit.entity_id;
    if super::safety::firing_here(rules,obs,unit,target) {
        if obs.attack_target(id) == Some(target) { return false; }
        return orders::issue_tracked(tracker,trace,out,rules,obs,id,
            TrackedKind::Attack,Some(target),Some(at),Goal::Attack {target});
    }
    if let Some(post) = super::safety::firing_post(rules,obs,unit,target,at,search) {
        if obs.destination(id) == Some(post) && obs.attack_target(id).is_none() { return false; }
        if orders::issue_tracked(tracker,trace,out,rules,obs,id,
            TrackedKind::Avoid,Some(target),Some(post),Goal::Move {cell:post}) {
            log::info!("auto play: siege_post_request tick={} actor={} target={}",obs.tick(),id,target);
            return true;
        }
    } else if obs.attack_target(id) == Some(target) {
        // A prior legal shot may become an unsafe chase after a target moves
        // or the weapon is no longer in range. Stop the old pursuit.
        return orders::issue_tracked(tracker,trace,out,rules,obs,id,
            TrackedKind::Avoid,None,None,Goal::Stop);
    }
    false
}

/// Shell a live fixed battery *during* Stockpile/Contain, from a real
/// winning-range annulus. Reservists with short-range cannons remain behind
/// the screen; artillery which already reached its safe firing post should
/// not sit there idle waiting for the whole army to be released.
pub(super) fn standoff_strike(brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox) {
    let now=obs.tick();
    let guns=batteries(brain,rules,obs);
    if guns.is_empty(){return;}
    let Some(attack)=brain.squads.squad(Role::Attack)else{return;};
    let members=attack.members.clone();
    let mut issued=0;
    let len=brain.census.units.len();
    for unit in brain.census.units.iter().cycle().skip(now as usize%len.max(1)).take(len){
        if issued >= 3 { break; }
        if !members.contains(&unit.entity_id) || brain.joint_ops.reserves(unit.entity_id)
            || !brain.census.main_available(unit)
            || unit.health_permille<500
            ||orders::ordered_this_frame(out,unit.entity_id)
            ||brain.tracked.tasks.get(unit.entity_id).is_some()
        {continue;}
        let id=unit.entity_id;
        let Some(ty)=obs.entity_type(rules,id)else{continue;};
        if is_flying(ty)||ty.naval{continue;}
        if super::advance::fire_support::live_battery_shot(rules,obs,unit){continue;}
        // Review new approaches on the existing staggered cadence;
        // ready shots remain eligible without a search.
        let search_due=now%15==id%15;
        let authored=obs.observed_weapon_ranges(rules,id).0;
        let battery=guns.iter().filter(|battery|
            authored>battery.reach+1
            &&(!super::advance::ordinary::committed_elsewhere(brain,id,battery.cell)
                ||obs.engage(rules,id,battery.id)==crate::sim::control::observation::Engage::Ready)
            &&(cell_distance(unit.cell,battery.cell)<=battery.reach.saturating_add(24)
                ||super::advance::ordinary::assigned_target(brain,id)==Some(battery.id))
            &&(search_due||obs.engage(rules,id,battery.id)==crate::sim::control::observation::Engage::Ready))
            .filter(|battery|{
                let Some(tower)=obs.entity_type(rules,battery.id)else{return false;};
                let max=(0..if ty.gunner{1}else{ty.weapon_record_count()})
                    .filter_map(|slot|obs.observed_actor_weapon(rules,id,slot))
                    .filter(|w|!w.never_use&&!w.suicide&&w.damage>0
                        &&w.minimum_range_leptons<w.range_leptons
                        &&rules.weapon_projectile(w).is_some_and(|p|p.ag)
                        &&effective_ground_warhead(rules,ty,w,tower))
                    .map(max_range_cells).max().unwrap_or(0);
                max>battery.reach+1&&obs.can_hurt(rules,id,battery.id)
            }).min_by_key(|battery|(
                obs.engage(rules,id,battery.id)!=crate::sim::control::observation::Engage::Ready,
                cell_distance(unit.cell,battery.cell),battery.id));
        let Some(battery)=battery else{continue;};
        if obs.is_deployed(id)&&!super::safety::firing_here(rules,obs,unit,battery.id){continue;}
        let preparing=brain.campaign.preparation().is_some_and(|p|
            cell_distance(p.front,battery.cell)<=16);
        if preparing && !super::safety::firing_here(rules,obs,unit,battery.id) {continue;}
        let search = !brain.director.recovering_under_fire() && !brain.mobilization.active()
            && !preparing && !super::advance::ordinary::committed_elsewhere(brain,id,battery.cell)
            && obs.tick()%15 == unit.entity_id%15;
        // During recovery preserve safe fire, but do not advance the gun.
        if (brain.director.recovering_under_fire() || brain.mobilization.active())
            && !super::safety::firing_here(rules,obs,unit,battery.id) { continue; }
        if work_battery(&mut brain.tracked,brain.trace,rules,obs,out,
            unit,battery.id,battery.cell,search) { issued += 1; }
    }
}

/// Aircraft are not ground tanks: direct fire on the currently visible tower
/// can occur while short-range armour stays staged. The real L2 Attack and
/// flight engine still decide whether a sortie launches and hits.
fn next_air_cursor(cursor:usize,len:usize)->usize{
    if len==0{0}else{(cursor%len+1)%len}
}

/// Dedicated persistent-air target review. A native ready or genuinely
/// safe ongoing attack remains the first choice; ground rally changes
/// never enter this ranking. Limit expensive corridor checks on large maps.
fn mobile_air_operations(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox){
    use crate::sim::control::observation::Engage;
    let now=obs.tick();
    if now%15!=0{return;}
    let mut planes:Vec<_>=brain.census.units.iter().copied().filter(|u|
        mobile_air_available(brain,rules,obs,u)
        &&u.health_permille>=550&&!obs.out_of_ammo(u.entity_id)).collect();
    if planes.is_empty(){return;}
    planes.sort_by_key(|u|u.entity_id);
    let len=planes.len();
    let start=brain.safety.mobile_air_cursor%len;
    planes.rotate_left(start);
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut issued=0usize;
    for unit in planes.into_iter().take(12){
        if issued>=4{break;}
        // Advance even over an already ordered or safely firing unit.
        // A four-order budget may otherwise starve the tail of a 12-unit block.
        brain.safety.mobile_air_cursor=next_air_cursor(brain.safety.mobile_air_cursor,len);
        let id=unit.entity_id;
        if orders::ordered_this_frame(out,id){continue;}
        let home=brain.census.base_cell;
        let defend=!brain.director.field_operation()
            &&brain.squads.squad(Role::Defend).is_some_and(|s|s.members.contains(&id));
        let recovering=brain.director.recovering_under_fire()||brain.mobilization.active();
        let local_only=defend||recovering;
        let new_local_only=local_only||brain.director.under_attack_now();
        let local=|e:&EnemyEntity|home.is_none_or(|h|cell_distance(h,e.cell)<=24)
            ||(cell_distance(unit.cell,e.cell)<=12
                &&obs.engage(rules,id,e.entity_id)==Engage::Ready);
        let eligible=|e:&EnemyEntity|brain.safety.mobile_air_allowed(id,e.entity_id,now)
            &&!obs.visible_enemy_invulnerable(e.entity_id)
            &&!orders::active_capture_prize(brain,rules,obs,*e)
            &&!super::advanced::protect_controlled_friend(brain,rules,obs,id,e.entity_id)
            &&obs.can_hurt(rules,id,e.entity_id)
            &&obs.can_engage(rules,id,e.entity_id);
        let guns=super::safety::sortie_envelopes(brain,rules,obs,id);
        let safe=|e:&EnemyEntity|air_contact_safe(rules,obs,id,e.entity_id,unit.cell,e.cell,&guns)
            ||air_sortie_safe(rules,obs,id,unit.cell,e.cell,&guns);
        // Native target already in a useful operation beats a newly ranked
        // equal target. An emergency or actual AA risk is still interruptible.
        if obs.attack_target(id).is_some_and(|target|
            visible.iter().find(|e|e.entity_id==target)
                .is_some_and(|e|eligible(e)&&(!local_only||local(e))&&safe(e))){
            continue;
        }
        // Exact local spatial query plus a rotating, bounded strategic
        // sample. Do not perform weapon/prize checks on 119 houses'
        // entire visible population for every mobile aircraft.
        let mut nearby=obs.visible_enemies_in_box(unit.cell,24);
        nearby.sort_unstable_by_key(|e|(cell_distance(unit.cell,e.cell),e.entity_id));
        let near_head=nearby.len().min(48);
        let near_tail=nearby.len()-near_head;
        if near_tail>0{
            nearby[near_head..].rotate_left(((now/15) as usize).wrapping_mul(48)%near_tail);
        }
        nearby.truncate(96);
        if !new_local_only&&!visible.is_empty(){
            let start=((now/15) as usize).wrapping_mul(96)
                .wrapping_add(id as usize)%visible.len();
            nearby.extend(visible.iter().cycle().skip(start).take(visible.len().min(96)).copied());
        }
        nearby.sort_unstable_by_key(|e|e.entity_id);
        nearby.dedup_by_key(|e|e.entity_id);
        let mut targets:Vec<_>=nearby.into_iter().filter(|e|
            (!new_local_only||local(e))&&eligible(e)).collect();
        targets.sort_by_cached_key(|e|{
            let ready=obs.engage(rules,id,e.entity_id)==Engage::Ready;
            let incoming=obs.attack_target(e.entity_id)==Some(id)&&obs.can_hurt(rules,e.entity_id,id);
            let priority=obs.object_type(rules,e.type_id).map_or(4,|ty|
                if super::tactics::actor_control_reach(rules,obs,e.entity_id).is_some(){0}
                else if combat_air_actor(rules,obs,e.entity_id){1}
                else if dangerous_battery(rules,ty)&&obs.visible_enemy_building_operational(rules,e.entity_id){2}
                else if ty.factory_type().is_some()||ty.resource_destination||ty.resource_gatherer{3}
                else{4});
            (!ready,!incoming,priority,cell_distance(unit.cell,e.cell),e.entity_id)
        });
        let head=targets.len().min(12);
        let tail=targets.len()-head;
        if tail>0{targets[head..].rotate_left(((now/15) as usize).wrapping_mul(6)%tail);}
        // End the immutable policy borrow before journal mutation.
        let target=targets.into_iter().take(18).find(|e|safe(e)
            &&orders::admits(rules,obs,id,&Goal::Attack{target:e.entity_id}));
        if let Some(e)=target{
            if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),Goal::Attack{target:e.entity_id}){
                issued+=1;
                log::debug!("auto play: ap007_mobile_air tick={now} actor={id} target={}",e.entity_id);
            }
        }
    }
}

pub(super) fn air_strike(brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox) {
    // Fixed-wing aircraft use the same native target and service feedback
    // whether or not the ground army is assembling for an assault.
    let now=obs.tick();
    let planes:Vec<_>=brain.census.units.iter().copied().filter(|u|
        u.controllable() && u.traits.combat && !u.in_service()
            && fixed_wing_actor(rules,obs,u.entity_id)
            && now%30==u.entity_id%30
            && !brain.joint_ops.reserves(u.entity_id)
            && !brain.census.factory_handoffs.contains_key(&u.entity_id)).collect();
    if !planes.is_empty() {
        let visible:Vec<_>=obs.visible_enemy_entities().collect();
        let mut committed=std::collections::BTreeMap::<u64,u64>::new();
        for u in brain.census.units.iter().filter(|u|
            u.controllable()&&fixed_wing_actor(rules,obs,u.entity_id)&&!obs.out_of_ammo(u.entity_id)){
            if let Some(target)=obs.attack_target(u.entity_id).filter(|t|
                obs.visible_enemy_contains(*t)&&obs.can_hurt(rules,u.entity_id,*t)){
                let shot=obs.fire_estimate(rules,u.entity_id,target).output90_milli;
                let total=committed.entry(target).or_default();
                *total=total.saturating_add(shot);
            }
        }
        for unit in planes {
            let id=unit.entity_id;
            if super::orders::ordered_this_frame(out,id) || obs.out_of_ammo(id)
                || brain.tracked.tasks.get(id).is_some()
                || brain.tracked.held(now,id)
                || brain.specialist_shuttles.contains_key(&id)
                || brain.specialist_shuttles.values().any(|t|t.has_passenger(id))
                || obs.own_factory_handoff(rules,id).is_some()
                || unit.health_permille<500
                || (unit.mission.known()==Some(crate::sim::mission::MissionType::Enter)
                    &&obs.own_air_sortie_dock(rules,id).is_some_and(|(dock,_)|
                        obs.own_destination_object(id)==Some(dock)))
            {continue;}
            // A live valid native target owns the sortie, including turn,
            // approach, attack animation and release. Do not restart it.
            let guns=super::safety::sortie_envelopes(brain,rules,obs,id);
            if obs.attack_target(id).is_some_and(|target|
                obs.is_hostile(target)&&obs.can_hurt(rules,id,target)
                &&!brain.safety.air_attempt_stalled(id,target)
                &&obs.observed_object_cell(target).is_some_and(|cell|
                    brain.safety.air_target_allowed(obs,unit.type_id,target,cell)
                    &&(air_contact_safe(rules,obs,id,target,unit.cell,cell,&guns)
                    ||air_sortie_safe(rules,obs,id,unit.cell,cell,&guns)))) {continue;}
            if let Some(target)=obs.attack_target(id).filter(|t|
                obs.visible_enemy_contains(*t)&&obs.can_hurt(rules,id,*t)){
                if let Some(total)=committed.get_mut(&target){
                    *total=total.saturating_sub(obs.fire_estimate(rules,id,target).output90_milli);
                }
            }
            let mut targets:Vec<_>=visible.iter().copied().filter(|e|
                brain.safety.air_target_allowed(obs,unit.type_id,e.entity_id,e.cell)
                    &&!brain.safety.air_attempt_stalled(id,e.entity_id)
                    && !obs.visible_enemy_invulnerable(e.entity_id)
                    && obs.visible_liberation_target(e.entity_id).is_none()
                    && !orders::reclamation_reserved(rules,obs,&brain.census,&brain.tracked,*e)
                    && obs.can_hurt(rules,id,e.entity_id)).collect();
            targets.sort_by_cached_key(|e|{
                let priority=obs.object_type(rules,e.type_id).map_or(3,|ty|
                    if super::tactics::actor_control_reach(rules,obs,e.entity_id).is_some(){0}
                    else if ty.is_base_defense || ty.factory_type().is_some() || ty.resource_destination {1}
                    else if ty.category==ObjectCategory::Vehicle {2}else{3});
                let hp=obs.health(e.entity_id).unwrap_or(1).max(1) as u64;
                let enough=committed.get(&e.entity_id).copied().unwrap_or(0)>=hp.saturating_mul(1000);
                (enough,priority,cell_distance(unit.cell,e.cell),e.entity_id)
            });
            // Review a rotating suffix as well as the first choices. A
            // defended nearby target must not permanently mask a distant
            // reachable sortie.
            let head=targets.len().min(16);
            let tail=targets.len()-head;
            if tail>0{targets[head..].rotate_left(((now/30) as usize).wrapping_mul(8)%tail);}
            for e in targets.into_iter().take(24) {
                if !(air_contact_safe(rules,obs,id,e.entity_id,unit.cell,e.cell,&guns)
                    || air_sortie_safe(rules,obs,id,unit.cell,e.cell,&guns)) {continue;}
                let goal=Goal::Attack{target:e.entity_id};
                if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                    id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),goal) {
                    let shot=obs.fire_estimate(rules,id,e.entity_id).output90_milli;
                    let total=committed.entry(e.entity_id).or_default();
                    *total=total.saturating_add(shot);
                    log::debug!("auto play: stable_u3_sortie tick={now} actor={id} target={}",e.entity_id);
                    break;
                }
            }
        }
    }
    mobile_air_operations(brain,rules,obs,out);
    // Non-conventional flying specialists keep their old counter owner.
    if brain.director.under_attack_now() || brain.director.recovering_under_fire()
        || brain.mobilization.active() { return; }
    let Some(battery) = focus(brain,rules,obs) else { return; };
    let Some(squad) = brain.squads.squad(Role::Attack) else { return; };
    let attack_members = squad.members.clone();
    let mut issued = 0;
    for unit in &brain.census.units {
        if issued >= AIR_RAID_ORDERS { break; }
        if !attack_members.contains(&unit.entity_id)
            || fixed_wing_actor(rules,obs,unit.entity_id)
            || mobile_air_fighter(rules,obs,unit)
            || brain.joint_ops.reserves(unit.entity_id)
            || !brain.census.main_available(unit)
            || super::orders::ordered_this_frame(out, unit.entity_id)
            || obs.is_deployed(unit.entity_id)
        { continue; }
        let Some(ty) = obs.entity_type(rules,unit.entity_id) else { continue; };
        if !is_flying(ty) || !air_approach_clear(rules,obs,battery,ty,Some(unit.cell))
            || !obs.can_hurt(rules,unit.entity_id,battery.id)
            || obs.attack_target(unit.entity_id) == Some(battery.id)
        { continue; }
        let goal = Goal::Attack { target: battery.id };
        if !orders::admits(rules,obs,unit.entity_id,&goal) { continue; }
        if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            unit.entity_id,TrackedKind::Attack,Some(battery.id),Some(battery.cell),goal)
        { issued += 1; }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn psychic_tower_is_a_real_battery_even_without_is_base_defense() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let controller = rules.object("YAPSYT").expect("psychic tower");
        assert!(!controller.is_base_defense);
        assert!(dangerous_battery(&rules, controller));
        assert!(battery_reach(&rules, controller) >= 7);
        let prism = rules.object("ATESLA").expect("prism tower");
        assert!(dangerous_battery(&rules, prism));
        assert!(battery_reach(&rules, prism) >= 8);
    }

    #[test]
    fn retail_fragile_v3_and_prism_are_standoff_answers() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let tower = rules.object("ATESLA").expect("prism tower");
        let v3 = rules.object("V3").expect("v3 launcher");
        let prism = rules.object("SREF").expect("prism tank");
        let reach = ground_reach(&rules,tower);
        assert_eq!(viable(&rules,v3,tower,reach,false).map(|(k,_)| k),
            Some(Counter::Standoff));
        assert_eq!(viable(&rules,prism,tower,reach,false).map(|(k,_)| k),
            Some(Counter::Standoff));
    }

    #[test]
    fn grand_cannon_demands_true_standoff_not_line_tanks() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let tower = rules.object("GTGCAN").expect("grand cannon");
        let v3 = rules.object("V3").expect("v3 launcher");
        let apoc = rules.object("APOC").expect("apocalypse tank");
        let reach = ground_reach(&rules,tower);
        assert_eq!(viable(&rules,v3,tower,reach,false).map(|(k,_)| k),
            Some(Counter::Standoff));
        assert_eq!(viable(&rules,apoc,tower,reach,false).map(|(k,_)| k),
            Some(Counter::Heavy));
        assert_eq!(reach,15);
        assert_eq!(valid_ground_reach(&rules,v3,tower),18);
        let rangefinder = rules.weapon("V3Launcher").expect("V3 spawner");
        assert!(rangefinder.spawner);
        assert!(effective_ground_warhead(&rules,v3,rangefinder,tower),
            "the 200-damage spawned rocket's warhead, not Special, decides armour");
        assert_eq!(desired_count(Counter::Standoff,reach,1),3);
        assert_eq!(super::super::advance::weapon_reach_cells(
            rules.weapon("V3Launcher").expect("v3 launcher")),18);
        assert_eq!(super::super::advance::weapon_reach_cells(
            rules.weapon("GrandCannonWeapon").expect("grand cannon")),15);
    }

    #[test]
    fn magnetron_can_shake_prism_but_not_outrange_grand_cannon() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let magnetron = rules.object("TELE").expect("magnetron");
        let prism_tower = rules.object("ATESLA").expect("prism tower");
        let grand_cannon = rules.object("GTGCAN").expect("grand cannon");
        assert_eq!(valid_ground_reach(&rules,magnetron,prism_tower),10);
        assert_eq!(viable(&rules,magnetron,prism_tower,
            ground_reach(&rules,prism_tower),false).map(|(k,_)| k),
            Some(Counter::Standoff));
        assert_eq!(viable(&rules,magnetron,grand_cannon,
            ground_reach(&rules,grand_cannon),false),None);
    }

    #[test]
    fn ap010_mobile_air_cursor_visits_tail_when_order_budget_is_four(){
        let mut cursor=0;
        let mut seen=std::collections::BTreeSet::new();
        for _ in 0..3{
            for _ in 0..4{seen.insert(cursor);cursor=next_air_cursor(cursor,12);}
        }
        assert_eq!(seen.len(),12);
        assert_eq!(cursor,0);
        assert_eq!(next_air_cursor(23,5),4);
        assert_eq!(next_air_cursor(23,0),0);
    }

    #[test]
    fn ap007_persistent_ready_fire_does_not_require_overflying_target(){
        let guns=[super::super::safety::Envelope{at:(20,20),reach:6}];
        assert!(air_contact_leg(&guns,(10,20),(20,20),false));
        assert!(!air_contact_leg(&guns,(10,20),(20,20),true));
        assert!(!air_contact_leg(&guns,(16,20),(20,20),false));
        assert!(air_contact_leg(&guns,(10,8),(30,8),true));
    }

    #[test]
    fn v85_live_aa_blocks_crossing_and_the_aa_target_but_not_a_clear_lane() {
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[AircraftTypes]\n0=PLANE\n[BuildingTypes]\n0=AA\n1=LAND\n\
             [PLANE]\nStrength=150\nArmor=light\nSpeed=14\n\
             [AA]\nStrength=400\nFoundation=1x1\nPrimary=Flak\nPowered=no\n\
             [LAND]\nStrength=400\nFoundation=1x1\nPrimary=Gun\nPowered=no\n\
             [Flak]\nDamage=30\nRange=6\nROF=20\nWarhead=WH\nProjectile=AirShot\n\
             [Gun]\nDamage=30\nRange=6\nROF=20\nWarhead=WH\nProjectile=GroundShot\n\
             [AirShot]\nAA=yes\nAG=no\nInviso=yes\n\
             [GroundShot]\nAA=no\nAG=yes\nInviso=yes\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).unwrap();
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA850);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let plane=sim.spawn_object("PLANE","Americans",10,20,255,&rules).unwrap();
        let aa=sim.spawn_object("AA","Russians",20,20,255,&rules).unwrap();
        sim.spawn_object("LAND","Russians",20,8,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        assert!(combat_air_actor(&rules,&obs,plane));
        assert!(fixed_aa_type(&rules,rules.object("AA").unwrap()));
        assert!(!fixed_aa_type(&rules,rules.object("LAND").unwrap()));
        assert!(static_aa_reach(&rules,rules.object("AA").unwrap(),
            rules.object("PLANE").unwrap())>0);
        assert!(live_aa_reach(&rules,&obs,aa,plane)>0);
        assert!(!air_leg_clear(&rules,&obs,plane,(10,20),(30,20)));
        assert!(!air_leg_clear(&rules,&obs,plane,(10,20),(20,20)));
        assert!(air_leg_clear(&rules,&obs,plane,(10,8),(30,8)));
    }

    #[test]
    fn air_answer_requires_observed_airspace_clearance() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let tower = rules.object("ATESLA").expect("prism tower");
        let harrier = rules.object("ORCA").expect("harrier");
        let apoc = rules.object("APOC").expect("apocalypse");
        let reach = ground_reach(&rules,tower);
        assert_eq!(viable(&rules,harrier,tower,reach,false),None);
        assert_eq!(viable(&rules,harrier,tower,reach,true).map(|(k,_)| k),
            Some(Counter::Air));
        assert_eq!(viable(&rules,apoc,tower,reach,false).map(|(k,_)| k),
            Some(Counter::Heavy));
        assert!(static_aa_reach(&rules,rules.object("NASAM").expect("patriot"),harrier)>0);
    }
}
