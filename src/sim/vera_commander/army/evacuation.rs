//! Emergency orders take precedence over routine movement, including
//! harvesting and the last-stand planner. The engine receives ordinary clicks.
use super::*;
use crate::map::entities::EntityCategory;
use crate::sim::command::CommandEnvelope;
use crate::sim::commander_bridge::{NuclearImpact, nuclear_impacts};
use crate::sim::production::can_sell_building;

mod fallout;
use fallout::Field;

const EVACUATE: u8 = 36;
/// Room for the largest foundations, measured from their own cell.
const MOST_FOUNDATION: i32 = 12;
type Cell = (u16, u16);

fn outside(cell: Cell, blasts: &[NuclearImpact<'_>]) -> bool {
    blasts
        .iter()
        .all(|b| distance_sq(cell, b.cell) > (b.radius + 1).pow(2))
}

fn escape(from: Cell, bound: i32, valid: impl Fn(Cell) -> bool) -> Option<Cell> {
    let mut best = None;
    for r in 1..=bound {
        if best.is_some_and(|(d, _)| r * r > d) {
            break;
        }
        for x in -r..=r {
            for y in [-r, r] {
                for (dx, dy) in [(x, y), (y, x)] {
                    let (Some(a), Some(b)) = (
                        from.0.checked_add_signed(dx as i16),
                        from.1.checked_add_signed(dy as i16),
                    ) else {
                        continue;
                    };
                    let cell = (a, b);
                    let key = (dx * dx + dy * dy, cell);
                    if best.is_none_or(|old| key < old) && valid(cell) {
                        best = Some(key);
                    }
                }
            }
        }
    }
    best.map(|(_, c)| c)
}

#[derive(Default)]
pub(crate) struct Response<'a> {
    field: Option<Field<'a>>,
    assigned: BTreeSet<u64>,
    trips: Vec<(u64, LastOrder)>,
    emergency: Vec<CommandEnvelope>,
}

pub(crate) fn prepare<'a>(
    sim: &'a Simulation,
    rules: &'a RuleSet,
    profiles: &Profiles,
    view: &View,
    state: &ArmyState,
    production: bool,
) -> Response<'a> {
    let blasts = nuclear_impacts(sim, rules);
    let mut field = Field::new(sim, rules);
    if blasts.is_empty() && field.is_none() {
        return Response::default();
    }
    // Room to get around the edge of a building or another overlapping site.
    let bound = blasts
        .iter()
        .map(|b| b.radius)
        .chain(sim.radiation().sites().map(|s| s.spread().clamp(0, 64)))
        .max()
        .unwrap_or(0)
        .saturating_add(9);
    let avoid = StructureAvoidance::new(sim, rules, view, profiles);
    let mut trips = Vec::new();
    let mut assigned = BTreeSet::new();
    let mut used = BTreeSet::new();
    let mut emergency = Vec::new();
    for u in &view.own {
        if u.invulnerable || u.hp <= 0 || u.docked || u.airborne || u.in_team {
            continue;
        }
        let building = u.kind.building();
        let infantry = u.category == EntityCategory::Infantry;
        if !infantry && (blasts.is_empty() || (!building && u.category != EntityCategory::Unit)) {
            continue;
        }
        // A worker attached to its miner cannot receive player orders.
        if infantry
            && sim
                .entities()
                .get(u.id)
                .is_some_and(|e| e.seldom.slave.owner().is_some())
        {
            continue;
        }
        let on_path = field.as_mut().filter(|_| infantry).and_then(|field| {
            let p = profiles
                .get(u.type_id)
                .filter(|p| p.speed > 0 && !p.flies)?;
            field.watch(u, p);
            field.navigation(u.id)
        });
        let hot = |c| infantry && field.as_ref().is_some_and(|f| f.hot(u.id, c));
        let exposed = hot(u.cell);
        let trip = state.orders.get(&u.id).filter(|o| {
            o.kind == EVACUATE
                && view.frame.saturating_sub(o.frame) <= 90
                && outside(decode_cell_key(o.target), &blasts)
                && !hot(decode_cell_key(o.target))
                && (!blasts.is_empty() || exposed)
        });
        if let Some(o) = trip
            && ((!exposed && outside(u.cell, &blasts))
                || (u.mission == Some(MissionType::Move)
                    && (!exposed || on_path == Some(decode_cell_key(o.target)))))
        {
            used.insert(decode_cell_key(o.target));
            assigned.insert(u.id);
            trips.push((
                u.id,
                LastOrder {
                    frame: view.frame,
                    ..*o
                },
            ));
            continue;
        }
        // Movement can stop one cell short. Finish the escape even if
        // the tank has already crossed the damage threshold on its way out.
        let danger = exposed
            || trip.is_some()
            || blasts.iter().any(|b| {
                // A building's cell is a corner of it: leave room for the
                // largest foundation before walking the blast cell by cell.
                let margin = if building { MOST_FOUNDATION } else { 1 };
                if distance_sq(u.cell, b.cell) > (b.radius + margin).pow(2) {
                    return false;
                }
                if building {
                    // Only the actual descending payload can justify a sale.
                    return production
                        && b.descending
                        && !bridges::deck_at(sim, b.cell)
                        && b.forecast(sim, rules, u.id).is_some_and(|d| d >= u.hp);
                }
                // Underwater armor can hide the threat in the damage
                // forecast. Leave the impact area even at full health.
                infantry
                    || profiles.get(u.type_id).is_some_and(|p| p.naval)
                    || b.forecast(sim, rules, u.id)
                        .is_some_and(|d| d >= u.hp - u.hp / 3)
            });
        let payload = if !danger {
            // Cancel an existing unsafe march even when no other tactic
            // issues orders this turn. The field can appear mid-journey.
            if !on_path
                .is_some_and(|to| field.as_ref().is_some_and(|f| f.crosses(u.id, u.cell, to)))
            {
                continue;
            }
            Command::Stop { entity_id: u.id }
        } else if building {
            if !can_sell_building(sim, rules, u.id) {
                continue;
            }
            Command::SellBuilding { entity_id: u.id }
        } else {
            // A normal move starts undeployment and retains the destination.
            // A separate deploy click can leave a survivor guarding the field.
            if infantry && u.deploy_transitioning {
                assigned.insert(u.id);
                continue;
            }
            let Some(p) = profiles.get(u.type_id) else {
                continue;
            };
            if p.speed <= 0 || p.flies {
                continue;
            }
            let Some(zone) = reach_of(sim, profiles, u) else {
                continue;
            };
            let legal = |c| {
                outside(c, &blasts)
                    && reaches(sim, zone, c, 0)
                    && !avoid.cell_blocks_ground_move(c, infantry)
                    && !hot(c)
            };
            let Some(at) = escape(u.cell, bound, |c| !used.contains(&c) && legal(c))
                .or_else(|| escape(u.cell, bound, legal))
            else {
                continue;
            };
            used.insert(at);
            trips.push((
                u.id,
                LastOrder {
                    kind: EVACUATE,
                    target: cell_key(at),
                    frame: view.frame,
                },
            ));
            Command::Move {
                entity_id: u.id,
                target_rx: at.0,
                target_ry: at.1,
            }
        };
        assigned.insert(u.id);
        emergency.push(CommandEnvelope::new(
            view.owner,
            sim.session().tick(),
            payload,
        ));
    }
    Response {
        field,
        assigned,
        trips,
        emergency,
    }
}

impl Response<'_> {
    pub(crate) fn apply(self, state: &mut ArmyState, groups: &mut Vec<Vec<CommandEnvelope>>) {
        let Self {
            field,
            assigned,
            trips,
            emergency,
        } = self;
        for e in &emergency {
            if let Command::Stop { entity_id } = e.payload {
                state.orders.remove(&entity_id);
            }
        }
        state.orders.extend(trips);
        if assigned.is_empty() && field.is_none() {
            return;
        }
        for group in groups.iter_mut() {
            group.retain(|e| {
                let Some(id) = e.payload.ordered_object() else {
                    return true;
                };
                if assigned.contains(&id) {
                    return false;
                }
                if field.as_ref().is_some_and(|f| f.blocks(id, &e.payload)) {
                    // Do not leave a vetoed order in the deduplication cache.
                    state.orders.remove(&id);
                    return false;
                }
                true
            });
        }
        groups.retain(|g| !g.is_empty());
        if !emergency.is_empty() {
            groups.push(emergency);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn only_launched_missiles_preempt_orders_and_only_lethal_payloads_sell() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::projectile::{ProjectilePayload, ProjectileTarget};
    let mut rules=RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=LIGHT\n1=HEAVY\n2=DIVER\n[Water]\nFloat=100%\n[DIVER]\nNaval=yes\nUnderwater=yes\nMovementZone=Water\nSpeedType=Float\nStrength=1400\nSpeed=6\n[InfantryTypes]\n0=WALK\n[BuildingTypes]\n0=SITE\n1=FORT\n\
        [LIGHT]\nSpeed=6\nStrength=300\nPrimary=NukePayload\n[HEAVY]\nSpeed=4\nStrength=1200\n\
        [WALK]\nSpeed=4\nStrength=900\n[SITE]\nStrength=100\nCost=500\n[FORT]\nStrength=1500\nCost=700\n\
        [Warheads]\n0=BURST\n1=LIFT\n[LIFT]\nNukeMaker=yes\n\
        [BURST]\nCellSpread=5\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
        [NukePayload]\nDamage=500\nRange=5\nROF=30\nProjectile=Shell\nWarhead=BURST\n[Shell]\nAG=yes\n")).unwrap();
    for name in ["SITE", "FORT"] {
        rules.set_buildup_control_for_test(name, [0, 8, 1]);
    }
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let mut x = 19;
    let [light, heavy, walk, site, fort] = ["LIGHT", "HEAVY", "WALK", "SITE", "FORT"].map({
        |name| {
            x += 1;
            sim.spawn_object(name, "Russians", x, 22, 0, &rules)
                .unwrap()
        }
    });
    crate::sim::arena_fixture::flood(&mut sim, &rules, 64,
        (25..45).flat_map(|x| (12..36).map(move |y| (x,y))));
    let diver = sim.spawn_object("DIVER", "Russians", 26, 22, 0, &rules).unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let mut state = ArmyState::default();
    let mut groups = vec![vec![CommandEnvelope::new(
        owner,
        0,
        Command::Move {
            entity_id: light,
            target_rx: 22,
            target_ry: 22,
        },
    )]];
    for (n, wh) in ["BURST", "LIFT", "BURST"].into_iter().enumerate() {
        let mut p =
            ProjectilePayload::new(500, sim.interner_mut_for_test().intern(wh), None, false);
        if n == 2 {
            p = p.with_installed_weapon(Some(sim.interner_mut_for_test().intern("NukePayload")));
        }
        sim.projectiles_mut_for_test().construct(
            100 + n as u64,
            100 + n as i32,
            0,
            0,
            ProjectileTarget::Cell { rx: 22, ry: 22 },
            p,
        );
        sim.set_logic_order_for_test(vec![100 + n as u64]);
        if n == 2 {
            assert!(nuclear_impacts(&sim, &rules).is_empty());
            sim.projectiles_mut_for_test()
                .get_mut(102)
                .unwrap()
                .set_velocity_for_test(crate::sim::projectile::ProjectileVelocity::new(0, 0, -100));
        }
        let result = prepare(&sim, &rules, &profiles, &view, &state, true);
        if n == 0 {
            assert!(result.assigned.is_empty());
            continue;
        }
        assert!(result.assigned.contains(&light) && result.assigned.contains(&walk));
        assert!(!result.assigned.contains(&heavy) && !result.assigned.contains(&fort));
        assert_eq!(result.assigned.contains(&site), n == 2);
        assert!(
            !prepare(&sim, &rules, &profiles, &view, &state, false)
                .assigned
                .contains(&site)
        );
        state.orders.clear();
        result.apply(&mut state, &mut groups);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].len(), n + 2);
        let to = decode_cell_key(state.orders[&diver].target);
        assert!(distance_sq(to, (22,22)) > 36);
        assert!(reach_at(&sim, MovementZone::Water, to).is_some());
        for id in [light, walk] {
            assert!(distance_sq(decode_cell_key(state.orders[&id].target), (22, 22)) > 36);
        }
    }

    let saved = state.orders[&light];
    view.own.iter_mut().find(|u| u.id == light).unwrap().hp = 5000;
    let retry = prepare(&sim, &rules, &profiles, &view, &state, true);
    assert!(
        retry
            .emergency
            .iter()
            .any(|e| e.payload.ordered_object() == Some(light))
    );

    view.own.iter_mut().find(|u| u.id == light).unwrap().cell = decode_cell_key(saved.target);
    let held = prepare(&sim, &rules, &profiles, &view, &state, true);
    assert!(held.assigned.contains(&light));
    assert!(
        held.emergency
            .iter()
            .all(|e| e.payload.ordered_object() != Some(light))
    );
    sim.set_logic_order_for_test(Vec::new());
    assert!(
        prepare(&sim, &rules, &profiles, &view, &state, true)
            .assigned
            .is_empty()
    );
}

#[cfg(all(test, tests_sim_commander))]
mod tests;
