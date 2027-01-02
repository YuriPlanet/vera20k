//! Prepare a dispersed screen before armour or aircraft enter weapon range.
use super::*;

type Cell = (u16, u16);
const TO_POST: u8 = 60;
const HOME: i32 = 17;
// Count outlying economic buildings in the same base, not a distant expansion.
const PERIMETER: i32 = 30;

pub(in super::super) fn enabled(tuning: &BrainTuning) -> bool {
    tuning.next_gen && tuning.guard && tuning.home_guard_percent > 0 && tuning.deploy_infantry
}

pub(super) fn guard(p: &Profile) -> bool {
    let heavy = crate::rules::armor::armor_index("heavy").index();
    p.kind == Kind::Infantry
        && p.deploys
        && !p.flies
        && p.hits_land
        && !p.only_submerged
        && p.deployed_range > 0
        && p.deployed_auto[heavy]
        && p.deployed_vs[heavy] > p.walking_vs[heavy]
        && p.deployed_vs_air
            .iter()
            .enumerate()
            .any(|(armor, &rate)| rate > 0 && p.deployed_auto[armor])
}

// The engine temporarily points base_center at an expansion while placing
// a building there. Guard the established production cluster through that
// change. If it is destroyed, surviving factories can anchor the next one.
fn production_center(view: &View, ps: &Profiles) -> Cell {
    let sites: Vec<_> = view
        .own
        .iter()
        .filter_map(|b| {
            if !b.kind.building() || b.hp <= 0 {
                return None;
            }
            let p = ps.get(b.type_id)?;
            (!p.naval_factory && (p.construction_yard || p.factory.is_some() || p.refinery))
                .then_some((b.cell, p.construction_yard, b.id))
        })
        .collect();
    sites
        .iter()
        .max_by_key(|&&(cell, yard, id)| {
            let neighbours = sites
                .iter()
                .filter(|other| distance_sq(cell, other.0) <= HOME * HOME)
                .count();
            (neighbours, yard, std::cmp::Reverse(id))
        })
        .map_or(view.base_center, |site| site.0)
}

// Cover the strongest known opponent or a combined raid, not the sum of
// every distant army on a large map. Count actual members of formations.
fn demand(view: &View, ps: &Profiles, p: &Profile, home: Cell) -> usize {
    let mut armies = BTreeMap::new();
    let mut close = 0;
    for e in view.contacts() {
        if !matches!(e.kind, Kind::Vehicle | Kind::Air) {
            continue;
        }
        let Some(their) = ps.get(e.type_id) else {
            continue;
        };
        if !their.hits_ground() || !p.deployed_auto[their.armor] || p.deploy_gain(their) <= 0 {
            continue;
        }
        *armies.entry(e.owner).or_insert(0usize) += 1;
        if distance_sq(e.cell, home) <= 24 * 24 {
            close += 1;
        }
    }
    let threats = close.max(armies.into_values().max().unwrap_or(0));
    (2 * threats).min(36)
}

pub(in super::super) fn needed(
    sim: &Simulation,
    view: &View,
    ps: &Profiles,
    p: &Profile,
    spare: i32,
    cost: i32,
) -> bool {
    if !guard(p) || cost > spare {
        return false;
    }
    // A small screen on a tight budget. Expand it only with spare cash.
    let affordable = (spare / cost.max(1) / 2).max(4) as usize;
    let home = production_center(view, ps);
    let wanted = demand(view, ps, p, home).min(affordable);
    let mut suitable = BTreeMap::new();
    wanted > 0
        && super::super::supply::supplied(sim, view, ps, |u| {
            distance_sq(home, u.cell) <= HOME * HOME
        })
        .filter(|&id| {
            *suitable.entry(id).or_insert_with(|| {
                ps.get(id).is_some_and(|q| {
                    std::ptr::eq(p, q) || (guard(q) && demand(view, ps, q, home) > 0)
                })
            })
        })
        .take(wanted)
        .count()
            < wanted
}

/// Leave specialized detectors, demolition infantry and heavy guards to
/// their own jobs.
pub(in super::super) fn sentry(p: &Profile) -> bool {
    p.kind == Kind::Infantry
        && !p.flies
        && p.hits_land
        && !p.only_submerged
        && p.speed > 0
        && p.cost <= 400
        && p.ground_range >= 3
        && p.vs_ground[crate::rules::armor::armor_index("none").index()] > 0
        && !p.charges_buildings
        && !p.detect_disguise
        && !p.spy
        && !p.c4
        && !guard(p)
}

// Place one rifle at each core entrance, then cover isolated clusters of
// economy or tech. Avoid buying another sentry for every adjacent building.
fn anchors(view: &View, ps: &Profiles, home: Cell) -> Vec<(Cell, Cell)> {
    use crate::rules::object_type::FactoryType;
    let mut sites = Vec::new();
    for b in &view.own {
        if !b.kind.building() || b.hp <= 0 || distance_sq(home, b.cell) > PERIMETER * PERIMETER {
            continue;
        }
        let Some(p) = ps.get(b.type_id) else { continue };
        if p.naval_factory {
            continue;
        }
        let rank = if p.construction_yard {
            0
        } else if p.factory == Some(FactoryType::UnitType) {
            1
        } else if p.refinery {
            2
        } else if p.is_tech_building || p.factory.is_some() {
            3
        } else if p.is_power_plant {
            4
        } else {
            continue;
        };
        sites.push((rank, distance_sq(home, b.cell), b.cell, p.foundation));
    }
    sites.sort_unstable();
    let mut posts = Vec::new();
    for rank in [0, 1] {
        if let Some(&(_, _, at, size)) = sites.iter().find(|s| s.0 == rank) {
            posts.push((at, size));
        }
    }
    if posts.is_empty() {
        return posts;
    }
    while posts.len() < 4 {
        let far = sites
            .iter()
            .filter_map(|&(rank, _, at, size)| {
                let gap = posts.iter().map(|p| distance_sq(at, p.0)).min()?;
                (gap > 10 * 10).then_some((std::cmp::Reverse(rank), gap, at, size))
            })
            .max();
        let Some((_, _, at, size)) = far else { break };
        posts.push((at, size));
    }
    posts
}

pub(in super::super) fn short_of_cover(sim: &Simulation, v: &View, ps: &Profiles) -> bool {
    let home = production_center(v, ps);
    super::super::supply::supplied(sim, v, ps, |u| {
        !u.in_team && distance_sq(u.cell, home) <= HOME * HOME
    })
    .filter(|&id| ps.get(id).is_some_and(guard))
    .take(2)
    .count()
        < 2
}

pub(in super::super) fn short_of_rifles(sim: &Simulation, v: &View, ps: &Profiles) -> bool {
    let home = production_center(v, ps);
    let wanted = anchors(v, ps, home).len();
    wanted > 0
        && super::super::supply::supplied(sim, v, ps, |u| {
            !u.in_team && distance_sq(u.cell, home) <= PERIMETER * PERIMETER
        })
        .filter(|&id| ps.get(id).is_some_and(sentry))
        .take(wanted)
        .count()
            < wanted
}

// Respond to a landing before the raiders have a building under fire.
// Pick nearby riflemen, never take a deployed gun off a live target.
fn reinforce(
    sim: &Simulation,
    v: &View,
    ps: &Profiles,
    home: Cell,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &mut Vec<&Own>,
) {
    let mut raids = Vec::new();
    for e in v.contacts() {
        if e.kind != Kind::Infantry
            || e.invulnerable
            || e.hp <= 0
            || distance_sq(e.cell, home) > (PERIMETER + 7).pow(2)
            || !ps.get(e.type_id).is_some_and(|p| !p.flies && p.hits_land)
            || !v.own.iter().any(|b| {
                b.kind.building()
                    && b.hp > 0
                    && distance_sq(home, b.cell) <= PERIMETER * PERIMETER
                    && distance_sq(e.cell, b.cell) <= 7 * 7
            })
        {
            continue;
        }
        raids.push(e);
    }
    if raids.is_empty() {
        return;
    }
    let mut candidates = Vec::new();
    for u in units.iter().copied() {
        let Some(p) = ps.get(u.type_id) else { continue };
        if let Some(target) = sim.entities().attack_target_of(u.id) {
            if raids.iter().any(|e| Some(e.id) == target.object_id()) {
                orders.hold(u.id);
            }
            continue;
        }
        if let Some((d, _, e)) = raids
            .iter()
            .filter_map(|&e| {
                let d = distance_sq(u.cell, e.cell);
                (d <= 24 * 24
                    && ps.get(e.type_id).is_some_and(|t| p.rate_vs(t) > 0)
                    && unit_reaches(sim, ps, u, e.cell, 1))
                .then_some((d, e.id, e))
            })
            .min_by_key(|&(d, id, _)| (d, id))
        {
            candidates.push((d, u.id, u, e));
        }
    }
    candidates.sort_by_key(|x| (x.0, x.1));
    for (d, _, u, e) in candidates.into_iter().take(2) {
        let p = ps.get(u.type_id).unwrap();
        if u.deployed {
            if d > p.deployed_range.pow(2)
                && !state
                    .orders
                    .get(&u.id)
                    .is_some_and(|o| o.kind == DEPLOY && v.frame.saturating_sub(o.frame) < 45)
            {
                orders.deploy(state, u);
            }
        } else {
            orders.attack(state, &[u], e);
        }
        orders.hold(u.id);
    }
    units.retain(|u| !orders.held(u.id));
}

pub(super) fn doors(
    sim: &Simulation,
    view: &View,
    ps: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    mut units: Vec<&Own>,
) {
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    let home = production_center(view, ps);
    let threats: Vec<_> = ps
        .production_candidates(UnitChoiceKind::Infantry)
        .iter()
        .map(|&(_, _, i)| ps.profile_at(i))
        .filter(|p| p.kind == Kind::Engineer || p.spy || (p.kind == Kind::Infantry && !p.flies))
        .collect();
    units.retain(|u| {
        !orders.held(u.id)
            && !u.on_bridge
            && !u.deploy_transitioning
            && !insertion::reserved(state, u.id)
            && !home_guard::busy_with_task(state, u.id)
            && !state.boarding.contains_key(&u.id)
            && distance_sq(home, u.cell) <= PERIMETER * PERIMETER
            && ps
                .get(u.type_id)
                .is_some_and(|p| threats.iter().any(|t| p.rate_vs(t) > 0))
    });
    if units.is_empty() {
        return;
    }
    reinforce(sim, view, ps, home, state, orders, &mut units);
    let mut used = Vec::new();
    for (origin, (w, h)) in anchors(view, ps, home) {
        if units.is_empty() {
            break;
        }
        let center = (
            origin.0.saturating_add(w / 2),
            origin.1.saturating_add(h / 2),
        );
        let mut options = Vec::new();
        // Leave the approach lane and the first ring clear.
        for x in [
            origin.0.checked_sub(2),
            origin.0.checked_add(w.saturating_add(1)),
        ]
        .into_iter()
        .flatten()
        {
            for y in origin.1..origin.1.saturating_add(h) {
                let pos = (x, y);
                if !used.contains(&pos) && !orders.blocks_ground_cell(pos, true) {
                    options.push(pos);
                }
            }
        }
        let mut best = None;
        for (i, u) in units.iter().enumerate() {
            let prior = state
                .orders
                .get(&u.id)
                .filter(|o| o.kind == TO_POST)
                .map(|o| decode_cell_key(o.target));
            let p = ps.get(u.type_id).unwrap();
            for &at in &options {
                if distance_sq(at, center) > p.ground_range.pow(2)
                    || (u.cell != at
                        && (u.deployed
                            || u.mission == Some(MissionType::Attack)
                            || !unit_reaches(sim, ps, u, at, 0)))
                {
                    continue;
                }
                let key = (
                    u.cell != at,
                    Some(at) != prior,
                    distance_sq(at, u.cell),
                    at,
                    i,
                );
                if best.is_none_or(|b| key < b) {
                    best = Some(key);
                }
            }
        }
        let Some((_, _, _, at, i)) = best else {
            continue;
        };
        let u = units.remove(i);
        let p = ps.get(u.type_id).unwrap();
        if u.cell != at {
            orders.issue(state, &[u], TO_POST, cell_key(at), None, |entity_id| {
                Command::Move {
                    entity_id,
                    target_rx: at.0,
                    target_ry: at.1,
                }
            });
        } else if !u.deployed && p.deploys && threats.iter().any(|t| p.deploy_gain(t) > 0) {
            orders.deploy(state, u);
        }
        used.push(at);
        orders.hold(u.id);
    }
}

fn posts(view: &View, orders: &Orders<'_>, home: Cell) -> Vec<Cell> {
    let front = toward(home, view.rival_start().unwrap_or(home), 9);
    let mut cells = Vec::new();
    for dx in -4i16..=4 {
        for dy in -4i16..=4 {
            if dx.abs().max(dy.abs()) < 2 || dx * dx + dy * dy > 16 {
                continue;
            }
            let (Some(x), Some(y)) = (
                home.0.checked_add_signed(3 * dx),
                home.1.checked_add_signed(3 * dy),
            ) else {
                continue;
            };
            let at = (x, y);
            if orders.blocks_ground_cell(at, true)
                || view
                    .own
                    .iter()
                    .any(|b| b.kind.building() && distance_sq(at, b.cell) <= 4)
            {
                continue;
            }
            cells.push(at);
        }
    }
    cells.sort_by_key(|&at| distance_sq(at, front));
    cells
}

pub(super) fn post(
    sim: &Simulation,
    view: &View,
    ps: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    mut units: Vec<&Own>,
) {
    let home = production_center(view, ps);
    units.retain(|u| {
        !u.on_bridge
            && distance_sq(home, u.cell) <= HOME * HOME
            && !insertion::reserved(state, u.id)
            && !home_guard::busy_with_task(state, u.id)
    });
    let en_route = |state: &ArmyState, id| {
        state
            .orders
            .get(&id)
            .filter(|o| o.kind == TO_POST)
            .map(|o| decode_cell_key(o.target))
    };
    units.sort_by_key(|u| (!u.deployed, en_route(state, u.id).is_none(), u.id));
    let mut targets = BTreeMap::new();
    let mut slots = None;
    let mut used = Vec::new();
    let mut posted = 0;
    for u in units {
        let p = ps.get(u.type_id).unwrap();
        let wanted = *targets
            .entry(u.type_id)
            .or_insert_with(|| demand(view, ps, p, home));
        if posted >= wanted {
            continue;
        }
        let prior = en_route(state, u.id);
        let at = if u.deployed || u.deploy_transitioning {
            u.cell
        } else {
            let open = |&at: &Cell| {
                used.iter().all(|&other| distance_sq(at, other) >= 4)
                    && unit_reaches(sim, ps, u, at, 0)
            };
            let Some(at) = prior
                .filter(|&at| {
                    distance_sq(at, home) <= HOME * HOME
                        && !orders.blocks_ground_cell(at, true)
                        && open(&at)
                })
                .or_else(|| {
                    slots
                        .get_or_insert_with(|| posts(view, orders, home))
                        .iter()
                        .copied()
                        .filter(|&at| open(&at))
                        .max_by_key(|&at| {
                            // Cover distinct sectors first. Once two fields of fire
                            // no longer overlap, favor the existing front ordering.
                            let gap = used
                                .iter()
                                .map(|&other| distance_sq(at, other))
                                .min()
                                .unwrap_or(0);
                            let cover = view
                                .own
                                .iter()
                                .filter(|b| {
                                    b.kind.building()
                                        && distance_sq(b.cell, at) <= p.deployed_range.pow(2)
                                })
                                .count();
                            (
                                gap.min(10 * 10),
                                cover,
                                std::cmp::Reverse(distance_sq(
                                    at,
                                    toward(home, view.rival_start().unwrap_or(home), 9),
                                )),
                            )
                        })
                })
            else {
                continue;
            };
            // A stopped soldier one step from a blocked post can cover it.
            if at == u.cell
                || (prior == Some(at)
                    && distance_sq(at, u.cell) <= 2
                    && matches!(
                        u.mission,
                        Some(MissionType::Guard | MissionType::AreaGuard | MissionType::Stop)
                    ))
            {
                orders.deploy(state, u);
                used.push(u.cell);
            } else {
                orders.issue(state, &[u], TO_POST, cell_key(at), None, |entity_id| {
                    Command::Move {
                        entity_id,
                        target_rx: at.0,
                        target_ry: at.1,
                    }
                });
            }
            at
        };
        used.push(at);
        posted += 1;
        orders.hold(u.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::tests::{engineer_at, huts_view};
    use super::*;

    #[test]
    fn line_guard_needs_both_weapons_and_keeps_its_post() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut defender = rules.object("GGI").unwrap().clone();
        defender.id = "RESERVIST".into();
        let mut p = Profile::of(&defender, rules);
        assert!(guard(&p));
        defender.land_targeting = 2;
        assert!(!guard(&Profile::of(&defender, rules)));
        defender.land_targeting = 0;
        p.deployed_vs_air.fill(0);
        assert!(!guard(&p));
        defender.weapon_list[1] = defender.weapon_list[0].clone();
        assert!(!guard(&Profile::of(&defender, rules)));

        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let ps = Profiles::new(sim.interner(), rules);
        let id = |name: &str| sim.interner().get(name).unwrap();
        let mut u = engineer_at(1, (51, 51));
        u.type_id = id("GGI");
        u.kind = Kind::Infantry;
        let mut view = huts_view(
            120,
            (1..=8).map(|i| Own { id: i, ..u.clone() }).collect(),
            vec![],
        );
        view.base_center = (51, 51);
        view.starts = vec![(51, 51), (86, 51)];
        view.enemies.push(id("Russians"));
        let p = ps.get(u.type_id).unwrap();
        assert_eq!(demand(&view, &ps, p, view.base_center), 0);
        let mut enemy = Seen {
            id: 20,
            owner: id("Russians"),
            type_id: id("HTNK"),
            kind: Kind::Vehicle,
            cell: (82, 51),
            hp: 300,
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        };
        view.seen.push(enemy.clone());
        view.add_grouped_contact(Seen {
            id: 21,
            ..enemy.clone()
        });
        assert_eq!(demand(&view, &ps, p, view.base_center), 4);
        enemy.id = 22;
        enemy.type_id = id("JUMPJET");
        enemy.kind = Kind::Air;
        view.seen.push(enemy);
        assert_eq!(demand(&view, &ps, p, view.base_center), 6);
        let mut restricted = p.clone();
        restricted.deployed_auto[ps.get(id("JUMPJET")).unwrap().armor] = false;
        assert_eq!(demand(&view, &ps, &restricted, view.base_center), 4);
        let mut state = ArmyState::default();
        state.raiders.insert(1, 120);
        state.mode = Mode::Advance;
        state.wave.push(2);
        let mut orders = Orders::new(view.owner, 120, 120);
        post(
            &sim,
            &view,
            &ps,
            &mut state,
            &mut orders,
            view.army().collect(),
        );
        assert!((3..=8).all(|id| orders.held(id)));
        assert!(!orders.held(1) && !orders.held(2));
        let mut slots = BTreeSet::new();
        for u in &mut view.own[2..8] {
            let o = state.orders.get(&u.id).unwrap();
            assert_eq!(o.kind, TO_POST);
            u.cell = decode_cell_key(o.target);
            assert!(slots.insert(u.cell));
            if slots.len() == 2 {
                assert!(distance_sq(*slots.first().unwrap(), *slots.last().unwrap()) >= 100);
            }
        }
        view.own[2].cell.0 += 1;
        view.own[2].mission = Some(MissionType::Guard);
        let yard = Own {
            id: 40,
            type_id: id("GACNST"),
            kind: Kind::Building,
            cell: (51, 51),
            ..u.clone()
        };
        view.own.extend([
            yard.clone(),
            Own {
                id: 41,
                type_id: id("GAWEAP"),
                cell: (54, 51),
                ..yard.clone()
            },
            Own {
                id: 42,
                cell: (81, 81),
                ..yard
            },
        ]);
        view.base_center = (81, 81);
        assert_eq!(production_center(&view, &ps), (51, 51));
        assert!(!needed(&sim, &view, &ps, p, 20000, 400));
        for frame in [150, 180] {
            let mut orders = Orders::new(view.owner, u64::from(frame), frame);
            post(
                &sim,
                &view,
                &ps,
                &mut state,
                &mut orders,
                view.army().collect(),
            );
            assert!((3..=8).all(|id| orders.held(id)));
            let toggles = orders
                .into_groups()
                .into_iter()
                .flatten()
                .filter(|e| matches!(e.payload, Command::ToggleInfantryDeploy { .. }))
                .count();
            assert_eq!(toggles, if frame == 150 { 6 } else { 0 });
            for u in &mut view.own[2..8] {
                u.deployed = true;
            }
        }
    }

    #[test]
    fn door_posts_use_spare_rifles_and_leave_raiders_alone() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let r = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 96);
        sim.intern_rule_type_ids(r);
        sim.resolve_type_handles(r);
        let ps = Profiles::new(sim.interner(), r);
        let mut units = Vec::new();
        for (name, id, at, kind) in [
            ("GACNST", 1, (45, 48), Kind::Building),
            ("GAWEAP", 2, (55, 48), Kind::Building),
            ("E1", 3, (50, 48), Kind::Infantry),
            ("E2", 4, (53, 49), Kind::Infantry),
            ("E1", 5, (50, 49), Kind::Infantry),
        ] {
            let mut u = engineer_at(id, at);
            u.type_id = sim.interner().get(name).unwrap();
            u.kind = kind;
            u.hp = 100;
            if !kind.building() {
                assert!(sentry(ps.get(u.type_id).unwrap()), "{name}");
            }
            units.push(u);
        }
        let v = huts_view(120, units, vec![]);
        let mut state = ArmyState::default();
        state.raiders.insert(5, 120);
        let mut orders = Orders::new(v.owner, 120, 120);
        doors(&sim, &v, &ps, &mut state, &mut orders, v.army().collect());
        assert!(orders.held(3) && orders.held(4) && !orders.held(5));
    }

    #[test]
    fn separate_economic_clusters_get_a_rifle_and_local_foot_raids_call_the_nearest_two() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let r = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 96);
        sim.intern_rule_type_ids(r);
        sim.resolve_type_handles(r);
        let ps = Profiles::new(sim.interner(), r);
        let id = |name: &str| sim.interner().get(name).unwrap();
        let unit = |name: &str, i, cell, kind| {
            let mut u = engineer_at(i, cell);
            u.kind = kind;
            u.type_id = id(name);
            u.hp = 100;
            u
        };
        let mut v = huts_view(
            120,
            vec![
                unit("GACNST", 1, (48, 48), Kind::Building),
                unit("GAWEAP", 2, (54, 47), Kind::Building),
                unit("GAREFN", 3, (31, 51), Kind::Building),
                unit("GAPOWR", 4, (33, 51), Kind::Building),
                unit("E1", 5, (47, 49), Kind::Infantry),
                unit("E1", 6, (56, 45), Kind::Infantry),
            ],
            vec![],
        );
        let home = production_center(&v, &ps);
        let sites = anchors(&v, &ps, home);
        assert_eq!(sites.len(), 3);
        assert_eq!(sites[2].0, (31, 51));
        assert!(short_of_rifles(&sim, &v, &ps));
        v.own.push(unit("E1", 7, (37, 51), Kind::Infantry));
        assert!(!short_of_rifles(&sim, &v, &ps));
        assert!(short_of_cover(&sim, &v, &ps));
        let mut lost = ps.get(id("E1")).unwrap().clone();
        lost.vs_ground.fill(0);
        assert!(!sentry(&lost));
        assert!(!sentry(ps.get(id("GGI")).unwrap()));
        v.seen.push(Seen {
            id: 50,
            owner: id("Russians"),
            type_id: id("E2"),
            kind: Kind::Infantry,
            cell: (32, 49),
            hp: 100,
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        });
        let mut state = ArmyState::default();
        let mut orders = Orders::new(v.owner, 120, 120);
        doors(&sim, &v, &ps, &mut state, &mut orders, v.army().collect());
        for i in [5, 7] {
            assert_eq!(
                state.orders.get(&i).map(|o| (o.kind, o.target)),
                Some((ATTACK, 50))
            );
        }
        assert!(state.orders.get(&6).is_none_or(|o| o.kind != ATTACK));
    }
}
