//! Keep a short route into the launch square without leaving a single
//! profitable target for an earlier hostile charge.
use super::*;

type Cell = (u16, u16);

// Include the time between two commander decisions as well as the warp
// animation. A marginal lead is not enough to risk the whole source.
const LEAD: i32 = 90;
const PREPARE: i32 = 450;
const STANDOFF: i32 = 60;

fn contest(ours: i32, enemy: Option<i32>, ready_age: i32) -> bool {
    enemy.is_some_and(|eta| eta <= PREPARE && eta <= ours.saturating_add(LEAD))
        && ready_age < STANDOFF
}

pub(super) fn contested(sim: &Simulation, rules: &RuleSet, view: &View) -> bool {
    let Some(ours) = sphere_eta(sim, rules, view.owner) else {
        return false;
    };
    let enemy = view
        .enemies
        .iter()
        .filter_map(|&owner| sphere_eta(sim, rules, owner))
        .min();
    // Bound the wait even if both players hold. Use our own ready time, never
    // the enemy's planned destination or the contents of its command queue.
    contest(ours, enemy, ready_age(sim, rules, view.owner))
}

fn ready_age(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> i32 {
    find_ready_super(sim, rules, owner, SuperWeaponKind::ChronoSphere)
        .and_then(|(id, _)| sim.super_weapons().get(&owner)?.get(&id))
        .map_or(0, |sw| {
            (sim.session().binary_frame() as i32)
                .saturating_sub(sw.ready_tick())
                .max(0)
        })
}

// Allow an almost finished gun to clear the factory. A stalled exit,
// unpaid order or another full production cycle must not block a raid.
pub(super) fn leaving_factory(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &ArmyState,
    crew: &[&Own],
    center: Cell,
) -> bool {
    let Some(plan) = state.warp_plan.filter(|p| p.net > 0) else {
        return false;
    };
    let Some(gun) = plan.striker else {
        return false;
    };
    let Some(p) = profiles.get(gun).filter(|p| p.chrono_striker) else {
        return false;
    };
    let Some(zone) = reach_at(sim, p.zone, center) else {
        return false;
    };
    let age = ready_age(sim, rules, view.owner);
    let exit = (128 / p.speed.max(1)).max(1) * 4;
    if age >= exit
        || !view.own.iter().any(|b| {
            b.kind.building()
                && profiles
                    .get(b.type_id)
                    .is_some_and(|p| p.is_weapons_factory)
                && distance_sq(b.cell, center) <= 36 * 36
                && reaches(sim, zone, b.cell, 4)
        })
    {
        return false;
    }
    let money = crate::sim::credit_income::available_money(sim.houses(), view.owner);
    sim.production()
        .factories()
        .holders_insertion_ordered()
        .any(|(_, f)| {
            f.owner() == view.owner
                && !f.on_hold()
                && !f.suspended()
                && f.balance() <= money
                && f.object().is_some_and(|o| {
                    o.type_id == gun
                        && !o
                            .entity_id
                            .is_some_and(|id| crew.iter().any(|u| u.id == id))
                })
                && i32::from(crate::sim::production::PRODUCTION_STEPS.saturating_sub(f.progress()))
                    * i32::from(f.step_rate_frames().max(1))
                    < exit - age
        })
}

// Limit the remaining travel of a reinforcement when the formed
// square itself is exposed. Nearby moving guns can still fill all nine
// cells. A distant gun must not hold a ready squad under a loaded sphere.
pub(super) fn window(life: Option<i64>, enemy: Option<i32>) -> Option<i64> {
    let danger = enemy.filter(|&eta| eta <= PREPARE).map(|eta| i64::from(eta + 2 * LEAD));
    life.into_iter().chain(danger).min()
}

fn launcher(sim: &Simulation, rules: &RuleSet, id: InternedId) -> bool {
    sim.interner().object_type(id, rules).is_some_and(|ty| {
        ty.super_weapon
            .iter()
            .chain(&ty.super_weapon2)
            .chain(ty.additional_super_weapons())
            .any(|name| {
                rules
                    .super_weapon(name)
                    .is_some_and(|s| s.kind == SuperWeaponKind::ChronoSphere)
            })
    })
}

fn threatens(
    sim: &Simulation,
    profiles: &Profiles,
    enemy: &Seen,
    cell: Cell,
    asset: &Profile,
) -> bool {
    enemy.hp > 0
        && profiles.get(enemy.type_id).is_some_and(|p| {
            p.ground_range > 0
                && p.rate_vs(asset) > 0
                && distance_sq(cell, enemy.cell) <= (p.ground_range.min(64) + 2).pow(2)
                && !relocation::in_transit(sim, enemy.id)
        })
}

#[derive(Default)]
pub(super) struct Pressure {
    pub remaining: Option<i64>,
    pub attackers: BTreeSet<u64>,
}

// Look at visible threats, regardless of whether they got here by warp or
// under their own power. An invulnerable raid threatens the launcher but
// cannot be selected for a counter-warp.
pub(super) fn pressure(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
) -> Pressure {
    let mut result = Pressure::default();
    for b in view
        .own
        .iter()
        .filter(|b| b.kind.building() && !b.invulnerable)
    {
        let Some(asset) = profiles.get(b.type_id) else {
            continue;
        };
        let source = launcher(sim, rules, b.type_id);
        if !source && !asset.construction_yard {
            continue;
        }
        let mut rate = 0i64;
        for e in view
            .contacts()
            .filter(|e| threatens(sim, profiles, e, b.cell, asset))
        {
            if source && let Some(p) = profiles.get(e.type_id) {
                rate = rate.saturating_add(p.rate_vs(asset));
            }
            if !e.invulnerable && !e.on_bridge && e.kind == Kind::Vehicle {
                result.attackers.insert(e.id);
            }
        }
        if rate > 0 {
            let life = i64::from(b.hp) * 1000 / rate;
            result.remaining = Some(result.remaining.map_or(life, |prior| prior.min(life)));
        }
    }
    result
}

// A shielded raid cannot be sent away. Keep a charging launcher alive
// long enough to reply, without shielding the attackers or our own crew.
pub(super) fn shield_site(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
) -> Option<Cell> {
    use crate::sim::commander_bridge::strike_partners;
    let duration = rules.general.iron_curtain_duration;
    if duration <= 0
        || !view
            .contacts()
            .any(|e| e.invulnerable && e.kind == Kind::Vehicle)
    {
        return None;
    }
    let allies = strike_partners(sim, rules, view.owner);
    if allies
        .iter()
        .any(|&ally| allied::request(sim, ally).is_some())
    {
        return None;
    }
    let store = sim.entities();
    for owner in std::iter::once(view.owner).chain(allies) {
        if sphere_eta(sim, rules, owner).is_none_or(|eta| eta >= duration) {
            continue;
        }
        // Only one ready ally spends a charge on this building.
        if owner != view.owner
            && strike_partners(sim, rules, owner).into_iter().find(|&id| {
                find_ready_super(sim, rules, id, SuperWeaponKind::IronCurtain).is_some()
            }) != Some(view.owner)
        {
            continue;
        }
        for &id in store.owned_ids(owner, EntityCategory::Structure) {
            let Some(b) = store.get(id) else { continue };
            if !launcher(sim, rules, b.type_ref())
                || store.in_limbo(id)
                || crate::sim::superweapon::invulnerability::is_invulnerable(
                    store.invulnerability(id).as_ref(),
                    sim.session().binary_frame(),
                )
            {
                continue;
            }
            let Some(asset) = profiles.get(b.type_ref()) else {
                continue;
            };
            let cell = (b.position.rx(), b.position.ry());
            if friendly_infantry_in_3x3(view, profiles, cell)
                || view
                    .own
                    .iter()
                    .any(|u| !u.kind.building() && grid::inside(u.cell, cell))
                || view
                    .allies
                    .iter()
                    .any(|u| !u.category.is_structure() && grid::inside(u.cell, cell))
                || view.contacts().any(|e| {
                    if e.kind.building() {
                        building_overlaps_3x3(sim, rules, e.cell, e.type_id, cell)
                    } else {
                        grid::inside(e.cell, cell)
                    }
                })
            {
                continue;
            }
            if view.contacts().any(|e| {
                e.invulnerable
                    && threatens(sim, profiles, e, cell, asset)
                    && sim
                        .entities()
                        .attack_target_of(e.id)
                        .and_then(|t| t.object_id())
                        == Some(id)
            }) {
                return Some(cell);
            }
        }
    }
    None
}

// A timer reset wakes the defense, but never reveals the other player's
// destination. Only spend a charge on a visible, vulnerable formation
// already in range of one of our buildings.
fn intercept(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    memory: &Memory,
    arrivals: &[InternedId],
) -> Option<(Cell, Cell)> {
    let assets: Vec<_> = view.own.iter()
        .filter(|b| b.kind.building() && b.hp > 0 && !b.invulnerable)
        .filter(|b| sim.interner().object_type(b.type_id, rules).is_some_and(|t| !t.wall))
        .filter_map(|b| Some((b.cell, profiles.get(b.type_id)?)))
        .collect();
    let threats: BTreeSet<_> = view.contacts()
        .filter(|e| arrivals.contains(&e.owner) && !e.invulnerable && !e.on_bridge)
        .filter(|e| profiles.get(e.type_id).is_some_and(is_sinkable_enemy_vehicle))
        .filter(|e| assets.iter().any(|&(cell, asset)| threatens(sim, profiles, e, cell, asset)))
        .map(|e| e.id)
        .collect();
    if threats.len() < 2 {
        return None;
    }
    let group = cluster_in_square(view, profiles, false, true, true, |id| threats.contains(&id))?;
    if group.2 < 2 {
        return None;
    }
    let ((src, _, _), dest, _) = removal(sim, rules, view, memory, profiles, group, true)?;
    Some((src, dest))
}

// A new charge can mean construction or power restoration as well as
// firing. Ignore the first charge. The ordinary strategic pass still
// scores older threats and other uses for the weapon.
fn retry(age: i32, span: i32) -> bool {
    (1..=span).contains(&age) && (age - 1) % 4 == 0
}

pub(super) fn respond(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) -> bool {
    use crate::sim::commander_bridge::plans_strikes;
    use SuperWeaponKind::{ChronoSphere, IronCurtain};
    let frame = sim.session().binary_frame() as i32;
    let mut arrivals = Vec::new();
    let mut shield = false;
    for (&owner, list) in sim.super_weapons() {
        for (&id, sw) in list {
            if !sw.is_active() || sw.is_ready() || sw.ready_tick() < 0 || sw.charge_start_tick() <= 0 {
                continue;
            }
            let age = frame.saturating_sub(sw.charge_start_tick());
            match rules.super_weapon(sim.interner().resolve(id)).map(|s| s.kind) {
                Some(ChronoSphere) if retry(age, LEAD * 2) => arrivals.push(owner),
                Some(IronCurtain) if retry(age, rules.general.iron_curtain_duration) => shield = true,
                _ => {}
            }
        }
    }
    if arrivals.is_empty() && !shield {
        return false;
    }
    let mut spawned = false;
    for index in 0..sim.houses().order().len() {
        let owner = sim.houses().order()[index];
        let curtain = shield.then(|| find_ready_super(sim, rules, owner, IronCurtain)).flatten();
        let sphere = (!arrivals.is_empty()).then(|| find_ready_super(sim, rules, owner, ChronoSphere)).flatten();
        if (sphere.is_none() && curtain.is_none()) || !plans_strikes(sim, rules, owner) {
            continue;
        }
        let profiles = Profiles::new(sim.interner(), rules);
        let Some(view) = View::read(sim, rules, &profiles, owner, true, true) else { continue };
        let mut orders = Orders::new(owner, sim.session().tick(), view.frame);
        if let Some((id, sw)) = sphere
            && let Some(warp) = find_chrono_warp(sim, rules, sw)
            && let Some(state) = sim.houses().get(&owner).and_then(|h| h.vera_commander())
            && let Some((src, dest)) = intercept(sim, rules, &view, &profiles, &state.memory, &arrivals)
        {
            orders.launch_super_weapon(id, src);
            orders.launch_super_weapon(warp, dest);
        } else if let Some((id, _)) = curtain
            && let Some(cell) = shield_site(sim, rules, &view, &profiles)
        {
            orders.launch_super_weapon(id, cell);
        } else {
            continue;
        }
        spawned |= sim.apply_house_order_groups(orders.into_groups(), rules, effects);
    }
    spawned
}

fn slots(center: Cell) -> impl Iterator<Item = Cell> {
    [-3i16, 0, 3].into_iter().flat_map(move |x| {
        [-3i16, 0, 3].into_iter().filter_map(move |y| {
            Some((
                center.0.checked_add_signed(x)?,
                center.1.checked_add_signed(y)?,
            ))
        })
    })
}

// The waiting positions are three cells apart. No 3x3 spell can hit
// two of them, yet each gun is only two steps from a matching raid slot.
pub(super) fn screen(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    crew: &[&Own],
) -> bool {
    let Some(lead) = crew.first() else {
        return false;
    };
    let Some(reach) = reach_of(sim, profiles, lead) else {
        return false;
    };
    let occupied = |cell| {
        view.allies.iter().any(|u| u.cell == cell)
            || view
                .own
                .iter()
                .any(|u| u.cell == cell && !crew.iter().any(|t| t.id == u.id))
    };
    let safe = |cell| {
        !orders.blocks_ground_cell(cell, false)
            && reaches(sim, reach, cell, 0)
            && !view.contacts().any(|e| {
                e.cell == cell
                    || profiles.get(e.type_id).is_some_and(|p| {
                        p.ground_range > 0
                            && distance_sq(e.cell, cell) <= (p.ground_range.min(64) + 1).pow(2)
                    })
            })
    };
    let clear = |cell| safe(cell) && !occupied(cell);
    let valid = |c| grid::square(c).count() == 9 && grid::square(c).all(clear);
    let previous = crew.iter().find_map(|u| {
        state
            .orders
            .get(&u.id)
            .filter(|o| grid::screened(o, view.frame))
            .map(|o| decode_cell_key(o.target))
    });
    let center =
        previous
            .filter(|&c| {
                // Passing traffic must not redirect the whole squad. The
                // gathering pass checks actual occupancy again before launch.
                grid::square(c).all(safe)
                    && slots(c).filter(|&s| clear(s)).count() >= crew.len().saturating_sub(1).max(1)
            })
            .or_else(|| {
                let assets: Vec<_> =
                    view.own
                        .iter()
                        .filter(|b| {
                            b.kind.building()
                                && (launcher(sim, rules, b.type_id)
                                    || sim.interner().object_type(b.type_id, rules).is_some_and(
                                        |ty| ty.construction_yard || ty.factory_type().is_some(),
                                    ))
                        })
                        .map(|b| b.cell)
                        .collect();
                let origin = lead.cell;
                let mut centers = vec![origin];
                for r in [4i16, 8, 12] {
                    for dx in [-r, 0, r] {
                        for dy in [-r, 0, r] {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            if let (Some(x), Some(y)) = (
                                origin.0.checked_add_signed(dx),
                                origin.1.checked_add_signed(dy),
                            ) {
                                centers.push((x, y));
                            }
                        }
                    }
                }
                centers.into_iter().filter(|&c| valid(c)).max_by_key(|&c| {
                    let room = slots(c).filter(|&s| clear(s)).count().min(crew.len());
                    let gap = assets
                        .iter()
                        .map(|&b| distance_sq(b, c))
                        .min()
                        .unwrap_or(0)
                        .min(12 * 12);
                    (room, gap, std::cmp::Reverse(distance_sq(origin, c)))
                })
            });
    let Some(center) = center else { return false };
    let mut free: Vec<_> = slots(center).filter(|&s| clear(s)).collect();
    if free.len() < crew.len().saturating_sub(1).max(1) {
        return false;
    }
    let mut assigned = Vec::new();
    let mut staying = crew.to_vec();
    staying.sort_by_key(|u| (!free.contains(&u.cell), u.id));
    for u in staying {
        let Some(r) = reach_of(sim, profiles, u) else {
            continue;
        };
        let nav = sim
            .entities()
            .get(u.id)
            .and_then(|e| e.navigation.nav_com());
        let Some((i, _)) = free
            .iter()
            .enumerate()
            .filter(|&(_, &s)| reaches(sim, r, s, 0))
            .min_by_key(|&(_, &s)| {
                (
                    u.cell != s,
                    nav != Some(crate::sim::components::NavTargetRef::cell(s.0, s.1)),
                    crew.iter().any(|other| other.id != u.id && other.cell == s),
                    distance_sq(u.cell, s),
                )
            })
        else {
            continue;
        };
        assigned.push((u, free.remove(i)));
    }
    if assigned.is_empty() {
        return false;
    }
    grid::park(sim.entities(), state, orders, center, view.frame, assigned);
    true
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_second_enemy_can_keep_the_source_open_but_not_forever() {
    assert!(!contest(0, Some(400), 0));
    assert!(contest(90, Some(100), 0));
    assert!(contest(300, Some(0), 0));
    assert!(!contest(300, Some(6000), 0));
    assert!(!contest(0, None, 0));
    assert!(contest(0, [6000, 0].into_iter().min(), 30));
    assert!(!contest(0, Some(0), STANDOFF));
    assert_eq!(window(None, None), None);
    assert_eq!(window(Some(22), Some(0)), Some(22));
    assert!(window(None, Some(0)).is_some_and(|limit| 2 * 25 + 30 < limit && 35 * 25 > limit));
    let points: Vec<_> = slots((40, 40)).collect();
    assert_eq!(points.len(), 9);
    for &s in &points {
        for c in grid::square(s) {
            assert_eq!(points.iter().filter(|&&t| grid::inside(t, c)).count(), 1);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests;
