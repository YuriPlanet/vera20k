//! Which behaviour a type runs, chosen by its capabilities.
//!
//! A pilot is a name, not a state machine yet: the table answers "what is this
//! unit for" from the capability tags (`rules::capabilities`), so the layers
//! below can be written one pilot at a time instead of one type at a time.
//! Today two of them are dispatched (crush, and the engage every armed unit
//! gets); the rest are named so the next slice has a place to land rather than
//! another `if` in a pass.

use std::collections::{BTreeMap,BTreeSet};
use crate::rules::capabilities::{Capabilities, Tag};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;

/// What a type does when the brain has nothing more specific for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pilot {
    /// Flatten what it drives over: a tank beside a soldier.
    Crush,
    /// Put a passenger in the turret and choose the round (the IFV).
    Gunner,
    /// Carry infantry to where they are needed.
    Transport,
    /// Walk into a building and take it (the engineer).
    Capture,
    /// Walk into a `Spyable=` building and do what the spy does there.
    Infiltrate,
    /// Enter a civilian building and hold it.
    Garrison,
    /// Take the deployed pose and fire from it.
    Deploy,
    /// Enter a `UnitRepair=` shed and come back repaired.
    Repair,
    /// Jump onto a vehicle and eat it (the terror drone).
    Parasite,
    /// Take a vehicle whole (the mind-control unit): the target is the prize.
    Subdue,
    /// Walk onto ore, and back.
    Harvest,
    /// Shoot what is in reach, and go where it is told.
    Engage,
    /// Keep its distance from what out-ranges it while reloading.
    Kite,
    /// Nothing a unit pilot does: a structure, or a type the brain has no use
    /// for yet.
    Structure,
}

/// What a pilot goes for first when several hostiles are in reach.
///
/// The one thing a capability changes about an ordinary fight: what the unit
/// is worth against. A terror drone's jump eats a vehicle; an IFV without a
/// passenger carries an anti-aircraft rocket. Both are facts about the pilot,
/// so both are answered here rather than in the target loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Preference {
    /// Anything: the ordinary soldier's answer.
    Any,
    /// Vehicles and aircraft first: what a parasite eats.
    Armour,
    /// Aircraft first: the IFV's own rocket.
    Air,
}

impl Pilot {
    /// What this pilot prefers in reach.
    pub(super) fn preference(self) -> Preference {
        match self {
            Pilot::Parasite | Pilot::Subdue => Preference::Armour,
            Pilot::Gunner => Preference::Air,
            _ => Preference::Any,
        }
    }

    /// The pilot for a type, by the tags it carries. Order is the decision:
    /// a specialist outranks the ordinary fight, and the fight outranks the
    /// march.
    pub(super) fn of(rules: &RuleSet, ty: &ObjectType) -> Self {
        let caps = Capabilities::of(rules, ty);
        if ty.category == crate::rules::object_type::ObjectCategory::Building {
            return Self::Structure;
        }
        if caps.has(Tag::Harvester) {
            return Self::Harvest;
        }
        if caps.has(Tag::MindControl) {
            return Self::Subdue;
        }
        if caps.has(Tag::Infiltrator) && caps.has(Tag::Spy) {
            return Self::Infiltrate;
        }
        if caps.has(Tag::Engineer) || caps.has(Tag::Infiltrator) {
            return Self::Capture;
        }
        if caps.has(Tag::Gunner) {
            return Self::Gunner;
        }
        if caps.has(Tag::Transport) {
            return Self::Transport;
        }
        if caps.has(Tag::Parasite) {
            return Self::Parasite;
        }
        if caps.has(Tag::Deployer) && caps.has(Tag::DeployFire) {
            return Self::Deploy;
        }
        if caps.has(Tag::Crusher) {
            return Self::Crush;
        }
        // A soldier that can hold a building still fights: garrisoning is a
        // tactic the policy orders, not the unit's whole job. Only an unarmed
        // occupier is a garrison first.
        if caps.has(Tag::Armed) {
            return Self::Engage;
        }
        if caps.has(Tag::Occupier) {
            return Self::Garrison;
        }
        Self::Structure
    }
}

/// Observed execution of a *native* attack, not a reservation or a proposal.
type Cell=(u16,u16);
const NO_PROGRESS:u64=900;
const RETRY:u64=450;
const MAX_SAMPLE_GAP:u64=120;

#[derive(Debug,Clone,Copy)]
struct AttackSample {
    target:u64,
    last_cell:Cell,
    progress_cell:Cell,
    best:i32,
    progress:u64,
    sampled:u64,
    rearm:Option<i32>,
    ammo:Option<i32>,
}

/// Shared by persistent aviation and sea combat. Each owner decides whether
/// to replace an expired attack; this book cannot issue or cancel orders.
#[derive(Debug,Default)]
pub(super) struct AttackWatch {
    active:BTreeMap<u64,AttackSample>,
    retry:BTreeMap<(u64,u64),u64>,
}
impl AttackWatch {
    pub(super) fn allowed(&self,actor:u64,target:u64,now:u64)->bool{
        self.retry.get(&(actor,target)).is_none_or(|end|now>=*end)
    }

    pub(super) fn retain(&mut self,eligible:&BTreeSet<u64>,now:u64){
        self.active.retain(|id,_|eligible.contains(id));
        self.retry.retain(|(id,_),end|eligible.contains(id)&&now<*end);
    }

    pub(super) fn sample(&mut self,now:u64,actor:u64,cell:Cell,
        target:Option<(u64,Cell)>,rearm:Option<i32>,ammo:Option<i32>)->Option<u64>{
        use super::advance::cell_distance;
        let Some((target,at))=target else{
            self.active.remove(&actor);
            return None;
        };
        let distance=cell_distance(cell,at);
        let mut next=AttackSample{target,last_cell:cell,progress_cell:cell,
            best:distance,progress:now,sampled:now,rearm,ammo};
        if let Some(old)=self.active.get(&actor).copied().filter(|old|
            now.saturating_sub(old.sampled)<=MAX_SAMPLE_GAP){
            next.progress=old.progress;
            next.progress_cell=old.progress_cell;
            let same=old.target==target;
            if same{next.best=old.best.min(distance);}
            let travel=cell!=old.last_cell&&distance<cell_distance(old.last_cell,at)
                &&((same&&distance<old.best)||cell_distance(cell,old.progress_cell)>=3);
            let fire=same&&(rearm.zip(old.rearm).is_some_and(|(a,b)|a>b)
                ||ammo.zip(old.ammo).is_some_and(|(a,b)|a>=0&&b>=0&&a<b));
            if travel||fire{next.progress=now;next.progress_cell=cell;}
        }
        self.active.insert(actor,next);
        if now.saturating_sub(next.progress)>=NO_PROGRESS&&self.allowed(actor,target,now){
            self.retry.insert((actor,target),now.saturating_add(RETRY));
            // The owner gets one expiry notice per retry term. A new target
            // must get an actual work window after this bounded handoff.
            self.active.remove(&actor);
            Some(target)
        }else{None}
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn ap007_attack_watch_is_actor_local_and_target_churn_is_not_progress(){
        let mut w=AttackWatch::default();
        for now in (0..=900).step_by(15){
            let target=if now%30==0{(8,(30,20))}else{(9,(10,20))};
            let stalled=w.sample(now,7,(20,20),Some(target),Some(1),Some(-1));
            if now<900{assert_eq!(stalled,None);}
            else{assert_eq!(stalled,Some(8));}
            assert_eq!(w.sample(now,10,(20,21),Some((8,(30,20))),
                Some(now as i32),Some(-1)),None);
        }
        assert!(!w.allowed(7,8,900));
        assert!(w.allowed(10,8,900));
        assert!(w.allowed(7,9,900));
        assert!(w.allowed(7,8,1350));
    }

    #[test]
    fn ap007_attack_watch_counts_observed_motion_and_ignores_unlimited_ammo(){
        let mut w=AttackWatch::default();
        for now in (0..=900).step_by(15){
            let at=(10+(now/150) as u16,20);
            assert_eq!(w.sample(now,1,at,Some((8,(40,20))),Some(0),Some(-1)),None);
            let ammo=if now==900{-1}else{5};
            let stalled=w.sample(now,2,(10,21),Some((8,(40,20))),Some(0),Some(ammo));
            if now<900{assert_eq!(stalled,None);}else{assert_eq!(stalled,Some(8));}
        }
        // Paused/disabled observations do not accumulate a false stall.
        assert_eq!(w.sample(5000,1,(10,20),Some((8,(40,20))),Some(0),Some(-1)),None);
        assert!(w.allowed(1,8,5000));
        w.retain(&BTreeSet::new(),5000);
        assert!(w.active.is_empty()&&w.retry.is_empty());
    }

    fn pilot(name: &str) -> Option<Pilot> {
        let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules()?;
        let ty = rules.object(name)?;
        Some(Pilot::of(&rules, ty))
    }

    /// The table is read off the keys, so a mod's tank is a Crush without a
    /// name list here and a mod's spy is an Infiltrate the same way.
    #[test]
    fn the_pilot_follows_the_capabilities() {
        assert_eq!(pilot("MTNK"), Some(Pilot::Crush));
        assert_eq!(pilot("FV"), Some(Pilot::Gunner));
        assert_eq!(pilot("CMIN"), Some(Pilot::Harvest));
        assert_eq!(pilot("SPY"), Some(Pilot::Infiltrate));
        assert_eq!(pilot("ENGINEER"), Some(Pilot::Capture));
        assert_eq!(pilot("GGI"), Some(Pilot::Deploy));
        assert_eq!(pilot("E1"), Some(Pilot::Deploy));
        assert_eq!(pilot("ADOG"), Some(Pilot::Parasite));
        // A mind-control unit is its own pilot: the target is the prize, so
        // its preference is what it can take, not the nearest thing.
        assert_eq!(pilot("YURI"), Some(Pilot::Subdue));
        assert_eq!(Pilot::Subdue.preference(), Preference::Armour);
        assert_eq!(pilot("E2"), Some(Pilot::Engage));
        assert_eq!(pilot("DRON"), Some(Pilot::Parasite));
        assert_eq!(pilot("GADEPT"), Some(Pilot::Structure));
    }
}
