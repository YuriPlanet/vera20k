//! A walled enclosure can look like an island to an engineer or miner.
//! Look outward from the actual entrance. Require a land approach on the
//! far side of a breakable wall, never a nearby tile across a channel.
use super::*;
type Cell=(u16,u16);

fn neighbours((x,y): Cell) -> impl Iterator<Item=Cell>{
    [(-1,0),(1,0),(0,-1),(0,1)].into_iter().filter_map(move |(a,b)|Some((x.checked_add_signed(a)?,y.checked_add_signed(b)?)))
}

fn barrier<'r>(sim:&Simulation,rules:&'r RuleSet,owner:InternedId,at:Cell)->Option<&'r crate::rules::overlay_types::OverlayTypeFlags>{
    let grid=sim.overlay_grid()?;
    if at.0>=grid.width() || at.1>=grid.height(){return None;}
    let cell=grid.cell(at.0,at.1);
    let flags=rules.overlay_registry().flags(cell.overlay_id?)?;
    (flags.wall && cell.wall_owner.is_none_or(|id| id!=owner && !sim.house_alliances().is_allied(sim.interner(),owner,id))).then_some(flags)
}

pub(super) fn opening(sim:&Simulation,rules:&RuleSet,view:&View,home:Reach,site:Cell)->Option<Cell>{
    if !sim.overlay_grid()?.has_any_wall(rules.overlay_registry()){return None;}
    let at_home=|c|reach_at(sim, home.zone(),c)==Some(home);
    let mut queue=std::collections::VecDeque::new();
    if let Some(id)=sim.occupancy().first_building_on_layer(site.0,site.1,MovementLayer::Ground)
        && let Some(b)=sim.entities().get(id) {
        for pos in crate::sim::occupancy::entity_occupancy_cells(b) {
            queue.extend(neighbours(pos));
        }
    } else {
        queue.push_back(site);
    }
    let mut seen=BTreeSet::new();
    let mut choices=BTreeSet::new();
    while let Some(pos)=queue.pop_front(){
        if distance_sq(pos,site)>12*12 || !seen.insert(pos)
            || sim.occupancy().first_building_on_layer(pos.0,pos.1,MovementLayer::Ground).is_some(){continue;}
        if barrier(sim,rules,view.owner,pos).is_some(){
            if neighbours(pos).any(at_home){choices.insert((distance_sq(view.base_center,pos),pos));}
            continue;
        }
        if at_home(pos){return None;}
        if reach_at(sim,home.zone(),pos).is_some(){queue.extend(neighbours(pos));}
    }
    choices.first().map(|&(_,cell)|cell)
}

fn can_crush(sim:&Simulation,rules:&RuleSet,u:&Own,flags:&crate::rules::overlay_types::OverlayTypeFlags)->bool {
    let Some(b)=sim.interner().object_type(u.type_id,rules) else {return false;};
    sim.entities().get(u.id).is_some_and(|e|crate::sim::combat::veterancy::is_crusher(e.veterancy.rank_kind(),b))
        && (flags.crushable || b.movement_zone==MovementZone::CrusherAll)
}

pub(super) fn clear(sim:&Simulation,rules:&RuleSet,view:&View,ps:&Profiles,state:&mut ArmyState,orders:&mut Orders<'_>,busy:&mut BTreeSet<u64>){
    let Some(home)=infantry_reach_near(sim,view.base_center) else {return;};
    if !sim.overlay_grid().is_some_and(|g|g.has_any_wall(rules.overlay_registry())) || state.mode==Mode::Retreat{return;}
    let sites=view.tech.iter().map(|&(_,at)|(true,at)).chain(state.ore.iter().map(|&at|(false,at)));
    let Some((_,_,at))=sites.filter_map(|(tech,site)|{
        if !tech && (distance_sq(site,view.base_center)>65*65 || reach_at(sim,home.zone(),site)==Some(home)){return None;}
        let at=opening(sim,rules,view,home,site)?;
        if view.contacts().any(|e| (e.kind.fights()||e.kind==Kind::Defense||!e.cargo.is_empty()) && distance_sq(e.cell,at)<=10*10){return None;}
        Some((!tech,distance_sq(view.base_center,at),at))
    }).min() else {return;};
    let Some(flags)=barrier(sim,rules,view.owner,at) else {return;};
    let Some((_,_,_,id))=view.army().filter_map(|unit|{
        if unit.kind!=Kind::Vehicle || unit.passengers!=0 || unit.deployed || orders.held(unit.id)
            || busy.contains(&unit.id) || !oil_post::available(view,state,unit){return None;}
        let p=ps.get(unit.type_id)?;
        if p.flies || p.naval || p.speed<=0 || unit.hp<p.hp/2 || !unit_reaches(sim,ps,unit,at,1){return None;}
        let crush=can_crush(sim,rules,unit,flags) && unit_reaches(sim,ps,unit,at,0);
        if !crush && (p.bridge_blow<=0 || !p.hits_land || p.only_submerged){return None;}
        Some((sim.entities().attack_target_of(unit.id)!=Some(crate::sim::combat::TargetKind::Cell(at.0,at.1)),distance_sq(unit.cell,at),!crush,unit.id))
    }).min() else {return;};
    let Some(unit)=view.unit(id) else {return;};
    if can_crush(sim,rules,unit,flags) && unit_reaches(sim,ps,unit,at,0) {
        orders.move_to_exact(state,unit,at);
    }else{
        orders.fire_at_cell(state,&[unit],at);
    }
    orders.hold(id);
    busy.insert(id);
}
