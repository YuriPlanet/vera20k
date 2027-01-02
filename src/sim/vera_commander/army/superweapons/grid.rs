//! Form the source square with individual moves. The original spell checks
//! still decide on actual occupants, including late arrivals and bystanders.
use super::*;
#[cfg(test)]
use crate::map::entities::EntityCategory;

const SHIELD: u8 = 20;
const WARP: u8 = 21;
const SCREEN: u8 = 66;
const REGROUP: u8 = 67;

pub(super) fn closing(order: &LastOrder, frame: u32) -> bool {
    order.kind == REGROUP && warp_slot(order, frame)
}

pub(super) fn screened(order: &LastOrder, frame: u32) -> bool {
    order.kind == SCREEN && frame.saturating_sub(order.frame) <= 450
}

pub(super) fn warp_slot(order: &LastOrder, frame: u32) -> bool {
    matches!(order.kind, WARP | SCREEN | REGROUP) && frame.saturating_sub(order.frame) <= 450
}

pub(super) fn staging(order: &LastOrder, frame: u32) -> bool {
    matches!(order.kind, WARP | SHIELD | SCREEN | REGROUP) && frame.saturating_sub(order.frame) <= 450
}
type Cell = (u16, u16);

pub(super) fn mark_assembled(state: &mut ArmyState, id: u64, center: Cell, frame: u32) {
    state.orders.insert(id, LastOrder { kind: WARP, target: cell_key(center), frame });
}

pub(super) fn inside(a: Cell, b: Cell) -> bool {
    a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1
}

/// Only the warp assembly is absent from a new attack wave. Units under
/// the Iron Curtain keep their existing wave.
pub(super) fn assembling(main: &[&Own], state: &ArmyState, orders: &Orders<'_>) -> Vec<u64> {
    main.iter().filter_map(|unit| {
        (orders.held(unit.id) && state.orders.get(&unit.id).is_some_and(|o| matches!(o.kind, WARP | SCREEN | REGROUP)))
            .then_some(unit.id)
    }).collect()
}

pub(super) fn park(
    entities: &crate::sim::entity_store::EntityStore, state: &mut ArmyState, orders: &mut Orders<'_>,
    center: Cell, frame: u32, assigned: Vec<(&Own, Cell)>,
) {
    for (u, c) in assigned {
        if u.cell == c {
            if u.mission == Some(MissionType::Move) {
                orders.push([Command::Stop { entity_id: u.id }]);
            }
        } else if u.mission != Some(MissionType::Move)
            || entities.get(u.id).and_then(|e| e.navigation.nav_com())
                != Some(crate::sim::components::NavTargetRef::cell(c.0, c.1))
        {
            orders.push([Command::Move { entity_id: u.id, target_rx: c.0, target_ry: c.1 }]);
        }
        state.orders.insert(u.id, LastOrder { kind: SCREEN, target: cell_key(center), frame });
        orders.hold(u.id);
    }
}

// Reset the stall timer only on measurable progress towards the square.
// LastOrder already stores a cell key in the low 41 bits. The upper 16
// are private to this order, so no new commander save data is needed.
fn approach(last: Option<&LastOrder>, center: Cell, cell: Cell, now: u32) -> LastOrder {
    let steps = cell.0.abs_diff(center.0).max(cell.1.abs_diff(center.1)).saturating_sub(1);
    if let Some(&old) = last
        && old.kind == REGROUP && decode_cell_key(old.target) == center
        && (old.target >> 48) <= u64::from(steps)
    {
        return old;
    }
    LastOrder { kind: REGROUP, target: cell_key(center) | (u64::from(steps) << 48), frame: now }
}

pub(super) fn can_grow(
    sim: &Simulation, view: &View, profiles: &Profiles, state: &ArmyState,
    crew: &[&Own], center: Cell, deadline: Option<i64>,
) -> bool {
    let center = crew.iter().filter_map(|u| state.orders.get(&u.id))
        .find(|o| warp_slot(o, view.frame)).map_or(center, |o| decode_cell_key(o.target));
    crew.iter().any(|u| {
        if inside(u.cell, center) || distance_sq(u.cell, center) > 36 * 36 { return false; }
        let Some(p) = profiles.get(u.type_id) else { return false };
        let Some(r) = reach_of(sim, profiles, u) else { return false };
        let order = approach(state.orders.get(&u.id), center, u.cell, view.frame);
        let step = (128 / p.speed.max(1)).max(1);
        let trip = i64::from(step) * i64::from(u.cell.0.abs_diff(center.0).max(u.cell.1.abs_diff(center.1)) - 1);
        view.frame.saturating_sub(order.frame) < (step * 4).max(90) as u32
            && deadline.is_none_or(|time| trip + 30 < time)
            && square(center).any(|c| reaches(sim, r, c, 0))
    })
}

pub(super) fn gather(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &[&Own],
    warp: bool,
) -> bool {
    let kind = if warp { WARP } else { SHIELD };
    if warp && state.mode == Mode::Retreat {
        return false;
    }
    let saved = |u: &Own| state.orders.get(&u.id).filter(|o| o.kind == kind || warp && (screened(o, view.frame) || o.kind == REGROUP)).copied();
    let mut tanks: Vec<_> = main
        .iter()
        .copied()
        .filter(|u| {
            u.kind == Kind::Vehicle
                && (!warp || !out_with_attack(state, u.id))
                && !u.docked
                && !u.deployed
                && !u.deploy_transitioning
                && !u.invulnerable
                && !u.on_bridge
                && !orders.held(u.id)
                && profiles
                    .get(u.type_id)
                    .is_some_and(|p| !p.organic && !p.flies && p.speed > 0 && !p.naval)
        })
        .collect();
    let artillery = |id| profiles.get(id).is_some_and(|p| p.chrono_striker);
    tanks.sort_by_key(|u| {
        (
            warp && !artillery(u.type_id),
            warp && !profiles.get(u.type_id).is_some_and(|t|t.disguise_when_still),
            saved(u).is_none(),
            if warp {
                0
            } else {
                distance_sq(u.cell, state.target_cell)
            },
            u.id,
        )
    });
    let danger = |cell| {
        view.contacts().any(|e| {
            profiles.get(e.type_id).is_some_and(|p| {
                p.ground_range > 0 && distance_sq(cell, e.cell) <= p.ground_range.saturating_add(1).saturating_pow(2)
            })
        })
    };
    let previous = tanks
        .iter()
        .filter_map(|u| saved(u))
        .min_by_key(|o| o.frame);
    // Allow normal combat orders between assembly attempts, even if they replace the saved move.
    if !warp && tanks.len() < 6 && previous.is_none() && view.frame % 450 >= 300
    {
        return false;
    }
    let blocked = |cell| {
        friendly_infantry_in_3x3(view, profiles, cell)
            || view.contacts().any(|e| inside(e.cell, cell))
            || view.allies.iter().any(|a| inside(a.cell, cell))
            || view
                .own
                .iter()
                .any(|u| inside(u.cell, cell) && !tanks.iter().any(|t| t.id == u.id))
    };
    let prior = previous.map(|o| decode_cell_key(o.target));
    if !warp && tanks.iter().any(|u|
        square(u.cell).any(|c| tanks.iter().filter(|v| inside(v.cell,c)).count() >= 9)) {
        return false;
    }
    // A tank parked next to a factory rarely has nine open cells around
    // it. If every occupied center is obstructed, try a nearby empty square.
    let charging = warp && state.warp_plan.is_some_and(|p| p.net > 0 && p.eta > 0);
    // A lone gun can leave for the rally point before the second rolls
    // out. Reserve it now, keeping the factory exit clear for the next one.
    let starting = charging && tanks.len() < 3 && tanks.iter().any(|u| artillery(u.type_id));
    let factories: Vec<_> = if starting {
        view.own.iter().filter(|u| u.kind.building()
            && profiles.get(u.type_id).is_some_and(|p| p.is_weapons_factory))
            .map(|u| u.cell).collect()
    } else { Vec::new() };
    let fits = |c| {
        !factories.iter().any(|&f| distance_sq(f, c) < 6 * 6) && !blocked(c) && square(c).count() == 9 && square(c).all(|cell| {
            !orders.blocks_ground_cell(cell, false) && !danger(cell)
        }) && tanks.iter().take(9).any(|u| {
            reach_of(sim, profiles, u).is_some_and(|r| square(c).all(|cell| reaches(sim,r,cell,0)))
        })
    };
    let rank = |&c: &Cell| {
        (
            !danger(c),
            charging.then(|| std::cmp::Reverse(distance_sq(c, view.base_center))),
            warp.then(|| tanks.iter().filter(|u| inside(u.cell, c)).count()),
            tanks.iter().filter(|u| distance_sq(c,u.cell)<=10*10).count().min(9),
            tanks.iter().filter(|u| inside(u.cell, c)).count(),
            warp && tanks.iter().any(|u| u.cell==c && artillery(u.type_id)),
            std::cmp::Reverse(c),
        )
    };
    let center = prior.filter(|&c| !warp || fits(c)).or_else(|| {
        let occupied = tanks.iter().take(32).map(|u| u.cell);
        if warp || tanks.len() >= 6 {
            if let Some(c) = occupied.clone().filter(|&c| fits(c)).max_by_key(rank) {
                return Some(c);
            }
            for ring in 1i16..=if warp {6} else {2} {
                let nearby = tanks.iter().take(9).flat_map(|u| {
                    (-ring..=ring).flat_map(move |dx| (-ring..=ring).filter_map(move |dy| {
                        if dx.abs().max(dy.abs()) != ring { return None; }
                        Some((u.cell.0.checked_add_signed(dx)?, u.cell.1.checked_add_signed(dy)?))
                    }))
                });
                if let Some(c) = nearby.filter(|&c| fits(c)).max_by_key(rank) {
                    return Some(c);
                }
            }
        }
        occupied.filter(|&c| !starting && !blocked(c)).max_by_key(rank)
    });
    let Some(center) = center else { return false };
    let hot = danger(center);
    // Early reservations must not consume the final assembly timeout.
    let start = if charging || previous.is_some_and(|o| o.kind == SCREEN) { view.frame } else { previous.map_or(view.frame, |o| o.frame) };
    let age = view.frame.saturating_sub(start);
    let kind = if warp && state.warp_plan.is_some_and(|p| p.eta == 0 && p.net > 0)
        && tanks.iter().any(|u| orders.warp_member(u.id)) { REGROUP } else { kind };
    if age
        >= if hot {
            45
        } else if warp {
            1800
        } else {
            300
        }
    {
        state.orders.retain(|_, o| o.kind != kind);
        return false;
    }
    if (blocked(center) && (warp || prior.is_none() || friendly_infantry_in_3x3(view,profiles,center)
        || view.contacts().any(|e| inside(e.cell,center)))) || (hot && warp) {
        return false;
    }
    tanks.retain(|u| {
        distance_sq(center, u.cell)
            <= if hot {
                9
            } else if warp {
                36 * 36
            } else {
                14 * 14
            }
    });
    if !warp {
        // Preserve occupied slots and previous assignments; fill from
        // close by instead of calling distant tanks through the formation.
        tanks.sort_by_key(|u| (saved(u).is_none(),
            std::cmp::Reverse(profiles.get(u.type_id).map(|p|p.value(u.hp))),
            distance_sq(u.cell,center), u.id));
    }
    let slots = [
        (0, 0),
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (-1, 1),
        (1, -1),
        (1, 1),
    ];
    let mut free: Vec<_> = slots
        .into_iter()
        .filter_map(|(dx, dy)| {
            Some((
                center.0.checked_add_signed(dx)?,
                center.1.checked_add_signed(dy)?,
            ))
        })
        .filter(|&c| {
            !orders.blocks_ground_cell(c, false)
                && (hot || !danger(c))
                && !view.own.iter().any(|u| u.cell == c) && !view.allies.iter().any(|u| u.cell == c)
        })
        .collect();
    let mut moves = Vec::new();
    let mut present = Vec::new();
    for u in tanks {
        if inside(u.cell, center) {
            present.push(u);
            continue;
        }
        let Some(r) = reach_of(sim, profiles, u) else {
            continue;
        };
        let Some((i, _)) = free
            .iter()
            .enumerate()
            .filter(|&(_, &c)| reaches(sim, r, c, 0))
            .min_by_key(|&(_, &c)| distance_sq(u.cell, c))
        else {
            continue;
        };
        moves.push((u, free.remove(i)));
    }
    // An empty center surrounded by eight hulls is inaccessible from
    // outside. Slide the near edge inward and let the last gun follow.
    let mut sliding = None;
    if (charging || kind == REGROUP) && present.len() == 8 && moves.len() == 1 && moves[0].1 == center
        && let Some((slot, _)) = present.iter().enumerate().min_by_key(|(_, u)| {
            let going_in = sim.entities().get(u.id).and_then(|e| e.navigation.nav_com())
                == Some(crate::sim::components::NavTargetRef::cell(center.0, center.1));
            (!going_in, distance_sq(u.cell, moves[0].0.cell), u.id)
        })
    {
        let edge = present.remove(slot);
        sliding = Some(edge.id);
        moves[0].1 = edge.cell;
        moves.insert(0, (edge, center));
    }
    // A compact partial squad still needs a reservation while the
    // factory supplies reinforcements. Leave a complete square free to fire.
    if (moves.is_empty() && kind == REGROUP && present.len() >= strike::MIN_GUNS)
        || (moves.is_empty() && !(warp && present.len() < 9 && age < 1200))
        || (present.is_empty() && moves.is_empty())
        || (!starting && (present.len() + moves.len() < 3
            || present.iter().copied().chain(moves.iter().map(|&(u, _)| u))
                .filter_map(|u| profiles.get(u.type_id))
                .map(|p| i64::from(p.cost))
                .sum::<i64>() < MIN_CLUSTER_VALUE))
        || (hot
            && present
                .iter()
                .any(|u| profiles.get(u.type_id).is_some_and(|p| i64::from(u.hp) * 2 < i64::from(p.hp))))
    {
        return false;
    }
    for (u, c) in moves {
        let going_to_slot = u.mission == Some(MissionType::Move)
            && sim.entities().get(u.id).and_then(|e| e.navigation.nav_com())
                == Some(crate::sim::components::NavTargetRef::cell(c.0, c.1));
        if !going_to_slot {
            orders.push([Command::Move {
                entity_id: u.id,
                target_rx: c.0,
                target_ry: c.1,
            }]);
        }
        present.push(u);
    }
    for u in present {
        if inside(u.cell, center) && sliding != Some(u.id)
            && matches!(u.mission, Some(MissionType::Move | MissionType::Attack))
            && !hot
        {
            orders.push([Command::Stop { entity_id: u.id }]);
        }
        let order = if kind == REGROUP {
            approach(state.orders.get(&u.id), center, u.cell, view.frame)
        } else {
            LastOrder { kind, target: cell_key(center), frame: start }
        };
        state.orders.insert(u.id, order);
        orders.hold(u.id);
    }
    true
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn spread_armor_fills_the_square_and_releases_stalled_assemblies() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=LANCE\n1=SREF\n2=ORGANIC\n3=SHORT\n4=ARTY\n5=SWITCH\n6=MORTAR\n7=CARRIER\n8=RANKED\n\
         [LANCE]\nStrength=200\nCost=1200\nSpeed=5\nTurretCount=4\nWeaponCount=1\nWeapon1=Beam\nEliteWeapon1=Beam\nIsChargeTurret=yes\n\
         [SREF]\nStrength=300\nCost=800\nSpeed=6\nPrimary=Gun\n\
         [ORGANIC]\nStrength=300\nSpeed=6\nPrimary=Beam\nOrganic=yes\n\
         [SHORT]\nStrength=300\nSpeed=6\nPrimary=Close\nSecondary=Beam\n\
         [ARTY]\nStrength=200\nCost=1200\nSpeed=5\nPrimary=Beam\n\
         [SWITCH]\nStrength=200\nSpeed=5\nPrimary=Beam\nSecondary=Close\nLandTargeting=2\n\
         [MORTAR]\nStrength=200\nSpeed=5\nPrimary=Lob\n\
         [CARRIER]\nStrength=200\nSpeed=5\nPrimary=Beam\nGunner=yes\nPassengers=1\n\
         [RANKED]\nStrength=200\nSpeed=5\nPrimary=Beam\nElitePrimary=Close\n\
         [Lob]\nDamage=100\nRange=20\nMinimumRange=15\nROF=100\nWarhead=Siege\n\
         [Beam]\nDamage=100\nRange=10\nROF=100\nWarhead=Siege\n\
         [Gun]\nDamage=100\nRange=10\nROF=100\nWarhead=AP\n\
         [Close]\nDamage=100\nRange=4\nROF=100\nWarhead=Siege\n\
         [Warheads]\n0=Siege\n1=AP\n\
         [Siege]\nVerses=100%,100%,100%,75%,50%,50%,200%,200%,200%,100%,100%\n\
         [AP]\nVerses=20%,20%,20%,100%,100%,100%,75%,50%,50%,100%,100%\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 4, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    for (name, preferred) in [
        ("LANCE", true), ("ARTY", true), ("SREF", false), ("ORGANIC", false), ("SHORT", false),
        ("SWITCH", false), ("MORTAR", false), ("CARRIER", false), ("RANKED", false),
    ] {
        assert_eq!(profiles.get(sim.interner().get(name).unwrap()).unwrap().chrono_striker, preferred, "{name}");
    }
    let mut view = huts_view(
        100,
        (0..9)
            .map(|i| Own {
                kind: Kind::Vehicle,
                category: EntityCategory::Unit,
                type_id: sim
                    .interner()
                    .get(if i == 4 { "LANCE" } else { "SREF" })
                    .unwrap(),
                ..engineer_at(i as u64 + 1, (20 + 3 * (i % 3), 20 + 3 * (i / 3)))
            })
            .collect(),
        vec![],
    );
    // Prioritize a home square during the long charge, even if the
    // preferred gun stands farther forward. Starting early must not
    // exhaust the final assembly timer.
    let mut early = ArmyState::default();
    early.warp_plan = Some(crate::sim::commander_state::WarpPlan {
        net: 5000, eta: 4000, ..Default::default()
    });
    let base = view.base_center;
    view.base_center = (26, 26);
    let mut first = early.clone();
    let mut orders = Orders::new(view.owner, 100, 100);
    assert!(gather(&sim, &view, &profiles, &mut first, &mut orders, &[&view.own[4]], true));
    assert!(orders.held(view.own[4].id));
    assert!(!super::strike::ready(1, 1));
    // A short recharge in a custom ruleset must not stop the very first
    // gun from staging before the launcher has finished construction.
    let mut pending = early.clone();
    let plan = pending.warp_plan.as_mut().unwrap();
    plan.eta = 600;
    plan.striker = Some(view.own[4].type_id);
    let mut queue = Orders::new(view.owner, 100, 100);
    super::countdown::claim(&sim, &view, &profiles, &pending, &mut queue);
    assert!(queue.warp_member(view.own[4].id));
    assert!(!queue.warp_member(view.own[0].id));
    let staged = queue.direct_warp(|o| {
        super::try_chronosphere(
            &sim, &rules, &view, &Memory::default(), &profiles,
            &BrainTuning { next_gen: true, ..Default::default() },
            &mut pending, o, &[&view.own[4]], &[], &[], &mut Vec::new(),
        )
    });
    assert_eq!(staged, [view.own[4].id]);
    for frame in [100, 2200] {
        view.frame = frame;
        let mut orders = Orders::new(view.owner, frame.into(), frame);
        assert!(gather(&sim, &view, &profiles, &mut early, &mut orders,
            &view.army().collect::<Vec<_>>(), true));
        assert!(early.orders.values().filter(|o|o.kind == WARP)
            .all(|o| decode_cell_key(o.target) == (26, 26)));
        assert_eq!(assembling(&view.army().collect::<Vec<_>>(), &early, &orders).len(), 9);
    }
    view.frame = 100;
    view.base_center = base;
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 100, 100);
    assert!(gather(
        &sim,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &view.army().collect::<Vec<_>>(),
        true
    ));
    let cells: BTreeSet<_> = orders
        .groups()
        .iter()
        .flatten()
        .filter_map(|e| match e.payload {
            Command::Move {
                target_rx,
                target_ry,
                ..
            } => Some((target_rx, target_ry)),
            _ => None,
        })
        .collect();
    assert_eq!(cells.len(), 8);
    assert_eq!(assembling(&view.army().collect::<Vec<_>>(), &state, &orders).len(), 9);
    assert!(cells.iter().all(|&c| inside(c, (23, 23))));
    view.frame += 180;
    view.own[0].mission = Some(MissionType::Move);
    state.orders.remove(&view.own[0].id);
    let mut orders = Orders::new(view.owner, view.frame.into(), view.frame);
    assert!(gather(
        &sim,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &view.army().collect::<Vec<_>>(),
        true
    ));
    assert!(orders.groups().iter().flatten().any(|e| matches!(
        e.payload, Command::Move { entity_id: 1, .. }
    )));
    state.mode = Mode::Retreat;
    let mut withdrawing = Orders::new(view.owner, 281, 281);
    assert!(!gather(&sim, &view, &profiles, &mut state, &mut withdrawing,
        &view.army().collect::<Vec<_>>(), true));
    assert!(withdrawing.into_groups().is_empty());
    state.mode = Mode::Advance;
    state.wave.push(1);
    let mut active = Orders::new(view.owner, 282, 282);
    gather(&sim, &view, &profiles, &mut state, &mut active,
        &view.army().collect::<Vec<_>>(), true);
    assert!(!active.held(1));
    state.wave.clear();
    view.frame = 2000;
    let mut orders = Orders::new(view.owner, view.frame.into(), view.frame);
    assert!(!gather(
        &sim,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &view.army().collect::<Vec<_>>(),
        true
    ));
    assert!(!state.orders.values().any(|o| o.kind == WARP));
    assert!(gather(
        &sim,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &view.army().collect::<Vec<_>>(),
        true
    ));
    for (i, u) in view.own.iter_mut().enumerate() {
        let x = if (3..6).contains(&i) { 30 } else { 20 };
        u.cell = (x + (i % 3) as u16, 20 + (i / 6) as u16);
    }
    let main = view.army().collect::<Vec<_>>();
    let pick = |preferred| {
        find_friendly_chrono_cluster(&view, &profiles, &main, preferred)
            .unwrap()
            .1
    };
    assert_eq!(pick(false).len(), 6);
    assert_eq!(pick(true).len(), 6);
    // A blocked landing for the artillery must leave the disjoint
    // six-vehicle armor option available, even when it costs less.
    let mut both = huts_view(100, view.own.clone(), vec![]);
    for i in 3..6 {
        both.own[i].type_id = sim.interner().get("LANCE").unwrap();
    }
    both.own.push(Own {
        kind: Kind::Vehicle,
        category: EntityCategory::Unit,
        type_id: sim.interner().get("LANCE").unwrap(),
        ..engineer_at(10, (31, 21))
    });
    let armor = both.army().collect::<Vec<_>>();
    let first = source_square(&both, &profiles, &armor, true, false).unwrap();
    let other = source_square(&both, &profiles, &armor, true, true).unwrap();
    assert_eq!(first.1.len(), 4);
    assert_eq!(other.1.len(), 6);
    assert!(other.1.iter().all(|id| !first.1.contains(id)));
    // A full mixed square must not displace a group with more siege
    // guns, even if those guns are a different type with the same role.
    let mut squads = huts_view(100, vec![], vec![]);
    for (x, count, guns) in [(20, 9, 4), (40, 5, 5)] {
        for i in 0..count {
            let name = if i >= guns { "SREF" } else if x == 20 { "LANCE" } else { "ARTY" };
            squads.own.push(Own {
                kind: Kind::Vehicle,
                category: EntityCategory::Unit,
                type_id: sim.interner().get(name).unwrap(),
                ..engineer_at(u64::from(x + i), (x + i % 3, 20 + i / 3))
            });
        }
    }
    let teams = squads.army().collect::<Vec<_>>();
    let chosen = find_friendly_chrono_cluster(&squads, &profiles, &teams, true).unwrap();
    assert_eq!(chosen.1.len(), 5);
    assert!(chosen.1.iter().all(|&id| id >= 40));
    for u in &mut squads.own[..9] {
        u.type_id = sim.interner().get("LANCE").unwrap();
    }
    let teams = squads.army().collect::<Vec<_>>();
    let chosen = find_friendly_chrono_cluster(&squads, &profiles, &teams, true).unwrap();
    assert_eq!(chosen.1.len(), 9);

    for (u, cell) in view.own.iter_mut().zip(square((25, 25))) {
        u.cell = cell;
    }
    let main = view.army().collect::<Vec<_>>();
    let choice = find_friendly_chrono_cluster(&view, &profiles, &main, true).unwrap();
    assert_eq!((choice.0, choice.1.len()), ((25, 25), 9));
    let mut reserve = huts_view(700, view.own.clone(), vec![]);
    reserve.base_center = (25,25);
    let ty = sim.interner().get("LANCE").unwrap();
    reserve.own.push(Own {kind: Kind::Vehicle, category: EntityCategory::Unit,
        type_id: ty, ..engineer_at(100, (28,25))});
    for u in &mut reserve.own {u.type_id=ty;}
    let mut raid=ArmyState::default();
    raid.warp_plan=Some(crate::sim::commander_state::WarpPlan { net: 5000, eta: 600,
        striker:Some(ty), ..Default::default() });
    let reserved = |state: &ArmyState| {
        let mut o = Orders::new(reserve.owner, 700, 700);
        super::countdown::claim(&sim, &reserve, &profiles, state, &mut o);
        reserve.own.iter().filter(|u| o.warp_member(u.id)).map(|u|u.id).collect::<Vec<_>>()
    };
    // The same squad owns the entire build and recharge, even before
    // the final assembly. Excess vehicles remain available to the army.
    for eta in [6300, 4506, 600, 0] {
        raid.warp_plan.as_mut().unwrap().eta = eta;
        assert_eq!(reserved(&raid).len(), 9);
        assert!(!reserved(&raid).contains(&100));
    }
    mark_assembled(&mut raid, 100, choice.0, 699);
    assert!(reserved(&raid).contains(&100));
    let mut expanded = huts_view(700, reserve.own.clone(), vec![]);
    expanded.base_center = (61, 61);
    let mut after_move = Orders::new(expanded.owner, 700, 700);
    super::countdown::claim(&sim, &expanded, &profiles, &raid, &mut after_move);
    assert!(after_move.warp_member(100));
    assert_eq!(super::strike::payload(&expanded, &profiles, &after_move), [100]);
    assert!(!after_move.warp_member(choice.1[0]));
    raid.warp_plan.as_mut().unwrap().net = 0;
    assert!(reserved(&raid).is_empty());
    raid.warp_plan=None;
    assert!(reserved(&raid).is_empty());
    let mut complete = ArmyState::default();
    for &id in &choice.1 {
        mark_assembled(&mut complete, id, choice.0, 100);
        assert!(!staging(&complete.orders[&id], 700));
        mark_assembled(&mut complete, id, choice.0, 700);
        assert!(staging(&complete.orders[&id], 730));
        assert!(!staging(&complete.orders[&id], 1200));
    }
    // A bystander next to every possible tank anchor forces a clear
    // empty center. The bystanders themselves must never be moved.
    let mut crowded = huts_view(2000, view.own.clone(), vec![]);
    for (i,u) in crowded.own.iter_mut().enumerate() {
        u.cell=(20+i as u16,25);
    }
    for x in 20..29 {
        crowded.own.push(engineer_at(100 + u64::from(x), (x,26)));
    }
    let mut fresh = ArmyState::default();
    let mut orders = Orders::new(crowded.owner,2000,2000);
    assert!(gather(&sim,&crowded,&profiles,&mut fresh,&mut orders,
        &crowded.army().collect::<Vec<_>>(),true));
    assert_eq!(fresh.orders.len(),9);
    assert!(fresh.orders.iter().all(|(&id,order)| id<100 && decode_cell_key(order.target).1<25));
    view.own.retain(|u| u.cell != (25, 25));
    let ring = view.army().collect::<Vec<_>>();
    let choice = find_friendly_chrono_cluster(&view, &profiles, &ring, true).unwrap();
    assert_eq!((choice.0, choice.1.len()), ((25, 25), 8));
    view.own.push(Own {
        kind: Kind::Vehicle, category: EntityCategory::Unit,
        type_id: sim.interner().get("ARTY").unwrap(),
        ..engineer_at(150, (25, 21))
    });
    let mut ring_state = ArmyState::default();
    ring_state.warp_plan = early.warp_plan;
    for u in &mut view.own {
        u.type_id = sim.interner().get("ARTY").unwrap();
        ring_state.orders.insert(u.id, LastOrder {kind: WARP, target: cell_key((25,25)), frame: 1});
    }
    let mut ring_orders = Orders::new(view.owner, 100, 100);
    assert!(gather(&sim,&view,&profiles,&mut ring_state,&mut ring_orders,
        &view.army().collect::<Vec<_>>(),true));
    let shifts: Vec<_> = ring_orders.groups().iter().flatten().filter_map(|e| match e.payload {
        Command::Move {entity_id, target_rx, target_ry} => Some((entity_id,(target_rx,target_ry))),
        _ => None,
    }).collect();
    assert!(shifts.iter().any(|&(id, cell)| id != 150 && cell == (25,25)));
    assert!(shifts.contains(&(150,(25,24))));
}

pub(super) fn square(center: Cell) -> impl Iterator<Item = Cell> {
    (-1i16..=1).flat_map(move |x| (-1i16..=1).filter_map(move |y| {
        Some((center.0.checked_add_signed(x)?, center.1.checked_add_signed(y)?))
    }))
}
