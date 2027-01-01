//! A walled enclosure can look like an island to an engineer or miner.
//! Look outward from the actual entrance. Require a land approach on the
//! far side of a breakable wall, never a nearby tile across a channel.
use super::*;
type Cell = (u16, u16);

pub(super) fn neighbours((x, y): Cell) -> impl Iterator<Item = Cell> {
    [(-1, 0), (1, 0), (0, -1), (0, 1)]
        .into_iter()
        .filter_map(move |(a, b)| Some((x.checked_add_signed(a)?, y.checked_add_signed(b)?)))
}

pub(super) fn barrier<'r>(
    sim: &Simulation,
    rules: &'r RuleSet,
    owner: InternedId,
    at: Cell,
) -> Option<&'r crate::rules::overlay_types::OverlayTypeFlags> {
    let grid = sim.overlay_grid()?;
    if at.0 >= grid.width() || at.1 >= grid.height() {
        return None;
    }
    let cell = grid.cell(at.0, at.1);
    let flags = rules.overlay_registry().flags(cell.overlay_id?)?;
    (flags.wall
        && cell.wall_owner.is_none_or(|id| {
            id != owner && !sim.house_alliances().is_allied(sim.interner(), owner, id)
        }))
    .then_some(flags)
}

pub(super) fn opening(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    home: Reach,
    site: Cell,
) -> Option<Cell> {
    if !sim.overlay_grid()?.has_any_wall(rules.overlay_registry()) {
        return None;
    }
    let at_home = |c| reach_at(sim, home.zone(), c) == Some(home);
    let mut queue = std::collections::VecDeque::new();
    if let Some(id) = sim
        .occupancy()
        .first_building_on_layer(site.0, site.1, MovementLayer::Ground)
        && let Some(b) = sim.entities().get(id)
    {
        for pos in crate::sim::occupancy::entity_occupancy_cells(b) {
            queue.extend(neighbours(pos));
        }
    } else {
        queue.push_back(site);
    }
    let mut seen = BTreeSet::new();
    let mut choices = BTreeSet::new();
    while let Some(pos) = queue.pop_front() {
        if distance_sq(pos, site) > 12 * 12
            || !seen.insert(pos)
            || sim
                .occupancy()
                .first_building_on_layer(pos.0, pos.1, MovementLayer::Ground)
                .is_some()
        {
            continue;
        }
        if barrier(sim, rules, view.owner, pos).is_some() {
            if neighbours(pos).any(at_home) {
                choices.insert((distance_sq(view.base_center, pos), pos));
            }
            continue;
        }
        if at_home(pos) {
            return None;
        }
        if reach_at(sim, home.zone(), pos).is_some() {
            queue.extend(neighbours(pos));
        }
    }
    choices.first().map(|&(_, cell)| cell)
}

fn can_crush(
    sim: &Simulation,
    rules: &RuleSet,
    u: &Own,
    flags: &crate::rules::overlay_types::OverlayTypeFlags,
) -> bool {
    let Some(b) = sim.interner().object_type(u.type_id, rules) else {
        return false;
    };
    sim.entities()
        .get(u.id)
        .is_some_and(|e| crate::sim::combat::veterancy::is_crusher(e.veterancy.rank_kind(), b))
        && (flags.crushable || b.movement_zone == MovementZone::CrusherAll)
}

// The normal zone of a crushable overlay can be invalid. A Move
// *onto* it then stops short. Drive between two open cells, along the
// fence if the building occupies the entire enclosed area.
fn run_up(
    sim: &Simulation,
    rules: &RuleSet,
    ps: &Profiles,
    unit: &Own,
    wall: Cell,
) -> Option<(Cell, Cell)> {
    let unit_owner = sim.entities().get(unit.id)?.owner();
    let reach = reach_of(sim, ps, unit)?;
    let end = |dx: i16, dy: i16| {
        let mut at = wall;
        for _ in 0..=8 {
            at = (at.0.checked_add_signed(dx)?, at.1.checked_add_signed(dy)?);
            if let Some(f) = barrier(sim, rules, unit_owner, at) {
                if !can_crush(sim, rules, unit, f) {
                    return None;
                }
                continue;
            }
            return (reach_at(sim, reach.zone(), at) == Some(reach)
                && sim
                    .occupancy()
                    .first_building_on_layer(at.0, at.1, MovementLayer::Ground)
                    .is_none()
                && !sim
                    .overlay_grid()?
                    .cell(at.0, at.1)
                    .overlay_id
                    .and_then(|id| rules.overlay_registry().flags(id))
                    .is_some_and(|f| f.wall))
            .then_some(at);
        }
        None
    };
    [(1, 0), (0, 1)]
        .into_iter()
        .filter_map(|(x, y)| {
            let a = end(x, y)?;
            let b = end(-x, -y)?;
            Some(if distance_sq(unit.cell, a) <= distance_sq(unit.cell, b) {
                (a, b)
            } else {
                (b, a)
            })
        })
        .min_by_key(|&(a, b)| distance_sq(unit.cell, a) + distance_sq(a, b))
}

// Distinguish the drive through a barrier from the approach to its edge.
// Never drive back and forth if pathfinding went around it.
const DRIVE_THROUGH: u8 = 61;

pub(super) fn clear(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    ps: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    busy: &mut BTreeSet<u64>,
) {
    let Some(home) = infantry_reach_near(sim, view.base_center) else {
        return;
    };
    if !sim
        .overlay_grid()
        .is_some_and(|g| g.has_any_wall(rules.overlay_registry()))
        || state.mode == Mode::Retreat
    {
        return;
    }
    let sites = view
        .tech
        .iter()
        .filter(|&&(id, _)| {
            state
                .tech_ride
                .is_none_or(|r| r.returning || r.target != id)
        })
        .map(|&(_, at)| (true, at))
        .chain(state.ore.iter().map(|&at| (false, at)));
    let Some((_, _, at)) = sites
        .filter_map(|(tech, site)| {
            if !tech
                && (distance_sq(site, view.base_center) > 65 * 65
                    || reach_at(sim, home.zone(), site) == Some(home))
            {
                return None;
            }
            let at = opening(sim, rules, view, home, site)?;
            if view.contacts().any(|e| {
                (e.kind.fights() || e.kind == Kind::Defense || !e.cargo.is_empty())
                    && distance_sq(e.cell, at) <= 10 * 10
            }) {
                return None;
            }
            Some((!tech, distance_sq(view.base_center, at), at))
        })
        .min()
    else {
        return;
    };
    let Some((_, _, _, id, run)) = view
        .army()
        .filter_map(|unit| {
            if unit.kind != Kind::Vehicle
                || unit.passengers != 0
                || unit.deployed
                || orders.held(unit.id)
                || busy.contains(&unit.id)
                || !oil_post::available(view, state, unit)
            {
                return None;
            }
            let p = ps.get(unit.type_id)?;
            if p.flies || p.naval || p.speed <= 0 || unit.hp < p.hp / 2 {
                return None;
            }
            let run = planned_drive(sim, rules, ps, state, unit, at);
            let last = state.orders.get(&unit.id);
            if run.is_none()
                && (p.bridge_blow <= 0
                    || !p.hits_land
                    || p.only_submerged
                    || !unit_reaches(sim, ps, unit, at, 1))
            {
                return None;
            }
            let committed = sim.entities().attack_target_of(unit.id)
                == Some(crate::sim::combat::TargetKind::Cell(at.0, at.1))
                || run.is_some_and(|(a, b)| {
                    last.is_some_and(|l| {
                        (l.kind == MOVE && l.target == cell_key(a))
                            || (l.kind == DRIVE_THROUGH && l.target == cell_key(b))
                    })
                });
            Some((
                !committed,
                run.is_none(),
                distance_sq(unit.cell, at),
                unit.id,
                run,
            ))
        })
        .min()
    else {
        return;
    };
    let Some(unit) = view.unit(id) else {
        return;
    };
    issue(state, orders, unit, at, run);
    orders.hold(id);
    busy.insert(id);
}

pub(super) fn drive(
    sim: &Simulation,
    rules: &RuleSet,
    ps: &Profiles,
    unit: &Own,
    at: Cell,
) -> Option<(Cell, Cell)> {
    let flags = barrier(sim, rules, sim.entities().get(unit.id)?.owner(), at)?;
    can_crush(sim, rules, unit, flags)
        .then(|| run_up(sim, rules, ps, unit, at))
        .flatten()
}

pub(super) fn planned_drive(
    sim: &Simulation,
    rules: &RuleSet,
    ps: &Profiles,
    state: &ArmyState,
    unit: &Own,
    at: Cell,
) -> Option<(Cell, Cell)> {
    // The vehicle can be on the wall for a tick before the overlay
    // disappears. Its ordinary zone is invalid there. Preserve the actual
    // navigation target instead of falling back to a shot under its hull.
    let last = state
        .orders
        .get(&unit.id)
        .filter(|o| o.kind == DRIVE_THROUGH);
    if let Some(order) = last
        && unit.mission == Some(MissionType::Move)
        && let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) =
            sim.entities().get(unit.id)?.navigation.nav_com()
        && order.target == cell_key((rx, ry))
        && unit.cell != (rx, ry)
        && distance_to_way_sq(at, unit.cell, (rx, ry)) <= 1
    {
        return Some((unit.cell, (rx, ry)));
    }
    let (a, b) = drive(sim, rules, ps, unit, at)?;
    if last.is_some_and(|o| [cell_key(a), cell_key(b)].contains(&o.target)) {
        return None;
    }
    Some((a, b))
}

pub(super) fn issue(
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    unit: &Own,
    at: Cell,
    run: Option<(Cell, Cell)>,
) {
    match run {
        Some((from, _)) if unit.cell != from => orders.move_to_exact(state, unit, from),
        Some((_, to)) => {
            orders.issue(
                state,
                &[unit],
                DRIVE_THROUGH,
                cell_key(to),
                None,
                |entity_id| Command::Move {
                    entity_id,
                    target_rx: to.0,
                    target_ry: to.1,
                },
            );
        }
        None => orders.fire_at_cell(state, &[unit], at),
    }
}
