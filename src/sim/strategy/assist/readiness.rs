//! Project the actual ownership/availability of the living army.
//!
//! No independent task state, no new command, no enemy truth. The raw census
//! remains the historical HP series for loss detection. This view is rebuilt
//! before strategic decisions and after the existing specialist owners run.
use std::collections::BTreeSet;

use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::Observation;
use super::{AssistBrain, census::Slot, squads::Role};

pub(super) fn refresh(brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>) {
    let now = obs.tick();
    let mut unavailable = BTreeSet::new();
    unavailable.extend(brain.charge_rotating.iter().filter(|(_, (_, until))| now < *until)
        .map(|(id, _)| *id));
    unavailable.extend(brain.crate_claims.keys().copied());
    unavailable.extend(brain.crate_returns.keys().copied());
    unavailable.extend(brain.specialist_shuttles.keys().copied());
    unavailable.extend(brain.specialist_shuttles.values().flat_map(|trip|trip.passenger_ids()));
    brain.census.ferry_capture_prizes=brain.specialist_shuttles.iter()
        .filter(|(carrier,_)|obs.owns_object(**carrier)&&!obs.owned_by_hand(**carrier))
        .filter_map(|(_,trip)|trip.capture_prize(obs)).collect();
    let mut borrowed: BTreeSet<_> = brain.escorts.values().map(|escort| escort.guard).collect();
    borrowed.extend(brain.asset_guards.keys().copied());
    unavailable.extend(brain.tracked.tasks.entries().map(|(actor, _)| actor));
    unavailable.extend(super::super_ops::reserved_actors(brain));
    unavailable.extend(brain.specialist_waypoints.keys().copied());
    unavailable.extend(brain.census.units.iter().filter(|u|
        (u.traits.engineer||u.traits.spy)&&brain.safety.specialist_returning(u.entity_id))
        .map(|u|u.entity_id));
    unavailable.extend(brain.cover_detail.values().map(|(actor,_,_)|*actor));
    borrowed.extend(brain.mine_clearance.iter().filter(|(_,lease)|now<lease.until)
        .map(|(actor,_)|*actor));
    unavailable.extend(brain.repair_ifv_pending.iter().filter(|(_, until)| now < **until)
        .map(|(id, _)| *id));
    unavailable.extend(brain.census.units.iter().filter(|u|
        u.slot==Slot::Vehicle&&obs.own_tank_bunker(u.entity_id).is_some()).map(|u|u.entity_id));
    let mut exclusive=unavailable.clone();
    let mut detached = BTreeSet::new();
    for unit in brain.census.combat_units().filter(|unit| unit.controllable()) {
        let id = unit.entity_id;
        if brain.joint_ops.reserves(id) { detached.insert(id); }
        if brain.asset_ops.has_muster(id) { borrowed.insert(id); }
        let service=brain.safety.reserved(rules,obs,unit)
            || (unit.slot == Slot::Aircraft && obs.out_of_ammo(id))
            || super::advanced::field_healer(rules,obs,id)
            || (unit.slot == Slot::Vehicle && obs.own_repair_service(rules,id));
        if service {exclusive.insert(id);}
        if service || brain.tracked.held(now,id)
            || brain.avoid_retreat_until.get(&id).is_some_and(|until|now<*until) {
            unavailable.insert(id);
        }
    }
    // A dead, human-controlled or recovering guard must not keep an old
    // lease alive solely because the specialist table has not reconciled.
    let borrowed_defenders: BTreeSet<_> = brain.census.combat_units()
        .filter(|u| u.controllable() && !u.in_service() && u.points > 0
            && !unavailable.contains(&u.entity_id) && borrowed.contains(&u.entity_id))
        .map(|u| u.entity_id).collect();
    unavailable.extend(borrowed.iter().copied());
    // Reconcile other owners first. All surviving observation leases
    // use the same availability projection as repairs, transports, etc.
    exclusive.extend(borrowed.iter().copied());
    brain.recon.reconcile_owners(now,&exclusive,&detached,&mut brain.tracked);
    exclusive.extend(brain.recon.actors());
    unavailable.extend(brain.recon.actors());
    for unit in &brain.census.units {
        // A planned source click is a temporary hold. Native warp transit
        // itself is exclusive until the real arrival; an old ordinary
        // roster must not continue owning it simply because it is alive.
        if obs.own_warp_in_progress(unit.entity_id){
            exclusive.insert(unit.entity_id);
            unavailable.insert(unit.entity_id);
        }else if super::super_ops::transitioning(brain,obs,unit.entity_id){
            unavailable.insert(unit.entity_id);
        }
    }
    brain.census.exclusive=exclusive;
    brain.census.unavailable = unavailable;
    brain.census.detached = detached;
    brain.census.borrowed_defenders = borrowed_defenders;
}

pub(super) fn attack_members(brain: &AssistBrain) -> usize {
    brain.squads.squad(Role::Attack).map_or(0, |team| brain.census.units.iter()
        .filter(|unit| team.members.contains(&unit.entity_id)
            && brain.census.main_available(unit)).count())
}

/// The same log cadence as the historical census. A missing field in an
/// older run is not evidence of a zero strength deficit.
pub(super) fn idle_diagnostics(brain:&AssistBrain,obs:&Observation<'_>){
    if obs.tick()%600!=0||!obs.forces_enabled(){return;}
    let(mut ready,mut attack,mut travel,mut idle,mut assigned,mut excluded)=(0,0,0,0,0,0);
    for u in brain.census.units.iter().filter(|u|u.traits.combat&&u.controllable()){
        let id=u.entity_id;
        if !brain.census.available(u)||brain.census.detached.contains(&id){
            excluded+=1;continue;
        }
        ready+=1;
        if obs.attack_target(id).is_some(){attack+=1;}
        else if obs.destination(id).is_some()||obs.own_destination_object(id).is_some(){travel+=1;}
        else{idle+=1;}
        if super::advance::ordinary::assigned_target(brain,id).is_some(){assigned+=1;}
    }
    log::info!("auto play: ap005_idle tick={} available={} native_target={} native_destination={} no_target_or_destination={} assigned_front={} excluded={}",
        obs.tick(),ready,attack,travel,idle,assigned,excluded);
}

pub(super) fn report(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let tick=obs.tick();
    if tick%600!=0{return;}
    log::info!("auto play: readiness tick={} roster={} available={} raw_hp={} available_hp={} attack={}",
        tick, brain.census.fighters, brain.census.available_fighters(),
        brain.census.army_points(), brain.census.available_points(), attack_members(brain));
    let mut owners=std::collections::BTreeMap::<&'static str,(usize,i64)>::new();
    let strike:BTreeSet<_>=super::super_ops::reserved_actors(brain).into_iter().collect();
    let transport:BTreeSet<_>=brain.specialist_shuttles.keys().copied()
        .chain(brain.specialist_shuttles.values().flat_map(|t|t.passenger_ids())).collect();
    let mut ready_fire_hp=0i64;
    let mut guard_fire_hp=0i64;
    let mut idle_available_hp=0i64;
    for u in brain.census.units.iter().filter(|u|
        u.orderable||brain.census.factory_handoffs.contains_key(&u.entity_id)){
        let id=u.entity_id;
        let hp=i64::from(u.points);
        let available=brain.census.available(u);
        // Precedence makes the buckets a partition. They explain the
        // projection, not exclusive causal attribution of a defeat.
        let reason=if available{"available"}
            else if !u.controllable(){"scope"}
            else if !u.traits.combat||u.points<=0||u.traits.yard_maker||u.traits.harvester{"noncombat"}
            else if brain.census.factory_handoffs.contains_key(&id){"handoff"}
            else if u.in_service()||obs.own_warp_in_progress(id){"native_service"}
            else if brain.safety.reserved(rules,obs,u)
                ||(u.slot==Slot::Aircraft&&obs.out_of_ammo(id))
                ||(u.slot==Slot::Vehicle&&obs.own_repair_service(rules,id)){"recovery"}
            else if transport.contains(&id){"transport"}
            else if strike.contains(&id){"superweapon"}
            else if brain.asset_guards.contains_key(&id){"asset_guard"}
            else if brain.tracked.tasks.get(id).is_some(){"specialist"}
            else if brain.recon.sweeping(id)||brain.recon.destination(id).is_some(){"recon"}
            else if brain.census.borrowed_defenders.contains(&id){"other_loan"}
            else if brain.census.exclusive.contains(&id){"other_exclusive"}
            else {"temporary"};
        let entry=owners.entry(reason).or_default();
        entry.0+=1;entry.1=entry.1.saturating_add(hp);
        if u.controllable()&&u.traits.combat&&u.points>0&&!u.in_service(){
            let ready=obs.attack_target(id).is_some_and(|target|
                obs.visible_enemy_contains(target)&&obs.can_hurt(rules,id,target)
                &&!obs.out_of_ammo(id)
                &&obs.engage(rules,id,target)==crate::sim::control::observation::Engage::Ready);
            if ready{
                ready_fire_hp=ready_fire_hp.saturating_add(hp);
                if brain.asset_guards.contains_key(&id){guard_fire_hp=guard_fire_hp.saturating_add(hp);}
            }
            if available&&obs.attack_target(id).is_none()&&obs.destination(id).is_none(){
                idle_available_hp=idle_available_hp.saturating_add(hp);
            }
        }
    }
    let summary=owners.iter().map(|(name,(n,hp))|format!("{name}:{n}/{hp}"))
        .collect::<Vec<_>>().join(",");
    log::info!("auto play: stable_u26_ownership tick={tick} buckets={summary} in_range_hp={ready_fire_hp} guard_in_range_hp={guard_fire_hp} available_without_target_or_dest_hp={idle_available_hp}");
}
