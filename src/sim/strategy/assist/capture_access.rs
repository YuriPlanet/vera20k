//! Shared, fog-safe capture entrance and wall-breach evidence.
//!
//! A legal Capture requires a connected infantry perimeter. A wall is an
//! overlay, not a hostile Entity, and a wall's *unwalkable* cell is a force-fire
//! target, never a movement destination. This module only assesses an existing
//! visible site: asset, joint clearance and engineer owners share one fact.

use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::Observation;
use super::census::{Census, Slot, Unit};
use super::{advance, orders};

const WALL_SEARCH_RING:i32=3;
const SHOOTERS_INSPECTED:usize=96;
// Short bounded exterior post search. An artillery unit's MinimumRange or
// an occupied adjacent tile may require a non-adjacent safe wall shot.
const FIRING_RADII:[i32;5]=[1,2,3,4,6];
const NEIGHBORS:[(i32,i32);8]=[(0,-1),(1,0),(0,1),(-1,0),
    (1,-1),(1,1),(-1,1),(-1,-1)];

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(super) struct WallPlan {
    pub actor:u64,
    pub wall:(u16,u16),
    pub post:(u16,u16),
}

fn footprint_distance(origin:(u16,u16),size:(u16,u16),point:(u16,u16))->i32 {
    let x=i32::from(point.0);let y=i32::from(point.1);
    let ox=i32::from(origin.0);let oy=i32::from(origin.1);
    let w=i32::from(size.0.max(1));let h=i32::from(size.1.max(1));
    (ox-x).max(x-(ox+w-1)).max(0).max((oy-y).max(y-(oy+h-1)).max(0))
}

fn wall_coordinates(rules:&RuleSet,obs:&Observation<'_>,prize:u64)
    ->Vec<(u16,u16)> {
    let Some(origin)=obs.observed_object_cell(prize) else{return Vec::new();};
    if !obs.is_cell_visible(origin.0,origin.1){return Vec::new();}
    let Some(ty)=obs.entity_type(rules,prize)else{return Vec::new();};
    let size=ty.foundation.dimensions();
    let mut result=Vec::new();
    for dy in -WALL_SEARCH_RING..i32::from(size.1.max(1))+WALL_SEARCH_RING {
        for dx in -WALL_SEARCH_RING..i32::from(size.0.max(1))+WALL_SEARCH_RING {
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(origin.0)+dx),
                u16::try_from(i32::from(origin.1)+dy))else{continue;};
            let cell=(x,y);
            if footprint_distance(origin,size,cell)>WALL_SEARCH_RING
                ||!obs.is_cell_in_playfield(x,y)||!obs.is_cell_visible(x,y)
                ||!obs.wall_at(rules,x,y)
                ||obs.wall_owner_at(x,y)==Some(obs.house()) {continue;}
            result.push(cell);
        }
    }
    result.sort_by_key(|cell|(footprint_distance(origin,size,*cell),*cell));
    result
}

pub(super) fn visible_wall_near(rules:&RuleSet,obs:&Observation<'_>,prize:u64)->bool{
    !wall_coordinates(rules,obs,prize).is_empty()
}

/// A wall nearby is not necessarily the reason a prize is unreachable.
/// When an infantry-compatible route from a presently owned ground position
/// already reaches the real perimeter, this building does not require a breach.
pub(super) fn looks_walled(rules:&RuleSet,obs:&Observation<'_>,
    prize:u64,census:&Census)->bool {
    if !obs.has_zone_grid() {return false;}
    let walls=wall_coordinates(rules,obs,prize);
    if walls.is_empty(){return false;}
    let perimeter=orders::building_perimeter(rules,obs,prize);
    // Every immediate perimeter cell may itself be a blocked wall overlay.
    // The absence of a walkable entry is precisely the case to investigate.
    let open=census.units.iter().filter(|u|
        u.controllable() && matches!(u.slot,Slot::Infantry|Slot::Vehicle)
            &&obs.is_ground_walkable(u.cell.0,u.cell.1)).take(SHOOTERS_INSPECTED)
        .any(|u|perimeter.iter().any(|p|
            obs.can_reach(MovementZone::Infantry,u.cell,*p)));
    !open
}

/// Whether this exact *current position* is inside a real weapon firing
/// annulus. A force-fire at a wall is never a Move onto its blocked cell.
/// The native engine remains authoritative for facing, projectile, LOS and
/// the selected slot; this prevents our safety gate from licensing a long
/// unsafe auto-approach on the strength of a target cell alone.
fn within_wall_weapon_annulus(
    post:(u16,u16),wall:(u16,u16),minimum_leptons:i32,range_leptons:i32,
)->bool {
    if range_leptons<=0{return false;}
    let dx=i64::from(post.0)-i64::from(wall.0);
    let dy=i64::from(post.1)-i64::from(wall.1);
    let unit=i64::from(crate::util::lepton::LEPTONS_PER_CELL_I32);
    let distance_sq=(dx*dx+dy*dy)*unit*unit;
    let inner=i64::from(minimum_leptons.max(0));
    let outer=i64::from(range_leptons);
    distance_sq>inner*inner && distance_sq<=outer*outer
}

fn wall_weapon_available(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    wall:(u16,u16),post:Option<(u16,u16)>)->bool {
    if !obs.owns_object(actor) || !obs.is_cell_visible(wall.0,wall.1)
        || !obs.wall_at(rules,wall.0,wall.1)
        || obs.wall_owner_at(wall.0,wall.1)==Some(obs.house()) {return false;}
    let Some(ty)=obs.entity_type(rules,actor) else{return false;};
    let wood=obs.overlay_id_at(wall.0,wall.1)
        .and_then(|id|rules.overlay_registry().flags(id))
        .is_some_and(|flags|flags.armor_is_wood);
    let count=if ty.gunner {1}else{ty.weapon_record_count()};
    (0..count).filter_map(|slot|obs.observed_actor_weapon(rules,actor,slot))
        .any(|weapon|weapon.damage>0 && !weapon.never_use
            &&weapon.warhead.as_deref().and_then(|name|rules.warhead(name))
                .is_some_and(|wh|wh.wall||wh.wall_absolute_destroyer||(wood&&wh.wood))
            &&post.is_none_or(|from|within_wall_weapon_annulus(
                from,wall,weapon.minimum_range_leptons,weapon.range_leptons)))
}

/// A verified firing *position*, not a reachability query to the wall tile.
/// Safety reviewers reuse exactly the wall-compatibility check of the
/// capture planner and then check enemy fire at this actor's position.
pub(super) fn can_fire_wall_from(rules:&RuleSet,obs:&Observation<'_>,
    actor:u64,post:(u16,u16),wall:(u16,u16))->bool {
    wall_weapon_available(rules,obs,actor,wall,Some(post))
}

fn can_break_wall(rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,wall:(u16,u16))->bool {
    unit.controllable() && !unit.in_service() && unit.traits.armed
        &&matches!(unit.slot,Slot::Infantry|Slot::Vehicle)
        &&!unit.traits.aircraft &&!unit.traits.suicide &&!unit.traits.irreplaceable
        &&!obs.is_deployed(unit.entity_id)
        &&wall_weapon_available(rules,obs,unit.entity_id,wall,None)
}

/// Choose an *outside* firing post the named fighter can actually reach,
/// and a currently visible enemy wall that its existing weapon can damage.
/// Does not predict a route through the wall until the overlay really changes.
pub(super) fn plan_for(rules:&RuleSet,obs:&Observation<'_>,
    prize:u64,units:&[Unit])->Option<WallPlan>{
    if !obs.has_zone_grid(){return None;}
    let walls=wall_coordinates(rules,obs,prize);
    if walls.is_empty(){return None;}
    let perimeter=orders::building_perimeter(rules,obs,prize);
    // A complete ring of overlays has no walkable footprint neighbors yet.
    // No entrance is an expected pre-breach state, not a reason to give up.
    // Do not shoot an unrelated wall if this site's entrance is already open.
    if units.iter().filter(|u|u.controllable()
        &&matches!(u.slot,Slot::Infantry|Slot::Vehicle)
        &&obs.is_ground_walkable(u.cell.0,u.cell.1)).take(SHOOTERS_INSPECTED)
        .any(|u|perimeter.iter().any(|post|
            obs.can_reach(MovementZone::Infantry,u.cell,*post))) {return None;}
    let mut best=None;
    for unit in units.iter().filter(|u|u.controllable()
        &&matches!(u.slot,Slot::Infantry|Slot::Vehicle))
        .take(SHOOTERS_INSPECTED) {
        let Some(ty)=obs.entity_type(rules,unit.entity_id) else{continue;};
        for &wall in &walls {
            if !can_break_wall(rules,obs,unit,wall){continue;}
            for radius in FIRING_RADII {
              for (dx,dy) in NEIGHBORS {
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(wall.0)+dx*radius),
                    u16::try_from(i32::from(wall.1)+dy*radius)) else{continue;};
                let post=(x,y);
                if !obs.is_cell_visible(x,y)||!obs.is_ground_walkable(x,y)
                    ||!can_fire_wall_from(rules,obs,unit.entity_id,post,wall)
                    ||!obs.can_reach(ty.movement_zone,unit.cell,post)
                    ||!obs.can_reach(MovementZone::Infantry,unit.cell,post)
                    ||super::tactics::unsafe_post(rules,obs,unit.entity_id,post)
                    ||super::tactics::lethal_approach(rules,obs,
                        unit.entity_id,unit.cell,post).is_some()
                {continue;}
                let score=(advance::cell_distance(unit.cell,post),
                    advance::cell_distance(wall,obs.observed_object_cell(prize)?),
                    unit.entity_id,wall,post);
                if best.as_ref().is_none_or(|(prev,_)|score<*prev){
                    best=Some((score,WallPlan{actor:unit.entity_id,wall,post}));
                }
              }
            }
        }
    }
    best.map(|(_,plan)|plan)
}

#[cfg(all(test,tests_sim_p_s))]
mod tests{
    use super::*;
    #[test]
    fn a_wall_shot_checks_real_weapon_range_and_minimum_range(){
        let a=(20,20);
        let wall=(21,20);
        assert!(within_wall_weapon_annulus(a,wall,0,256));
        assert!(!within_wall_weapon_annulus(a,wall,256,1024));
        assert!(!within_wall_weapon_annulus(a,(25,20),0,768));
        assert!(within_wall_weapon_annulus(a,(23,20),256,1024));
        assert!(!within_wall_weapon_annulus(a,(23,20),800,1024));
    }
    #[test]
    fn wall_ring_geometry_distinguishes_adjacent_from_unrelated(){
        assert_eq!(footprint_distance((20,20),(2,2),(19,20)),1);
        assert_eq!(footprint_distance((20,20),(2,2),(21,21)),0);
        assert_eq!(footprint_distance((20,20),(2,2),(20,28)),7);
        assert_eq!(footprint_distance((20,20),(3,3),(23,23)),1);
    }
}
