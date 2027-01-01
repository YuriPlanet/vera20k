//! Prepare a dispersed screen before armour or aircraft enter weapon range.
use super::*;

type Cell = (u16, u16);
const TO_POST: u8 = 60;
const HOME: i32 = 17;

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

// Cover the strongest known opponent or a combined raid, not the sum of
// every distant army on a large map. Count actual members of formations.
fn demand(view: &View, ps: &Profiles, p: &Profile) -> usize {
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
        if distance_sq(e.cell, view.base_center) <= 24 * 24 {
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
    let wanted = demand(view, ps, p).min(affordable);
    let mut suitable = BTreeMap::new();
    wanted > 0
        && super::super::supply::supplied(sim, view, ps, |u| {
            distance_sq(view.base_center, u.cell) <= HOME * HOME
        })
        .filter(|&id| {
            *suitable.entry(id).or_insert_with(|| {
                ps.get(id)
                    .is_some_and(|q| std::ptr::eq(p, q) || (guard(q) && demand(view, ps, q) > 0))
            })
        })
        .take(wanted)
        .count()
            < wanted
}

fn posts(view: &View, orders: &Orders<'_>) -> Vec<Cell> {
    let home = view.base_center;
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
    units.retain(|u| {
        !u.on_bridge
            && distance_sq(view.base_center, u.cell) <= HOME * HOME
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
            .or_insert_with(|| demand(view, ps, p));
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
                    distance_sq(at, view.base_center) <= HOME * HOME
                        && !orders.blocks_ground_cell(at, true)
                        && open(&at)
                })
                .or_else(|| {
                    slots
                        .get_or_insert_with(|| posts(view, orders))
                        .iter()
                        .copied()
                        .find(open)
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
        assert_eq!(demand(&view, &ps, p), 0);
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
        assert_eq!(demand(&view, &ps, p), 4);
        enemy.id = 22;
        enemy.type_id = id("JUMPJET");
        enemy.kind = Kind::Air;
        view.seen.push(enemy);
        assert_eq!(demand(&view, &ps, p), 6);
        let mut restricted = p.clone();
        restricted.deployed_auto[ps.get(id("JUMPJET")).unwrap().armor] = false;
        assert_eq!(demand(&view, &ps, &restricted), 4);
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
        for u in &mut view.own[2..] {
            let o = state.orders.get(&u.id).unwrap();
            assert_eq!(o.kind, TO_POST);
            u.cell = decode_cell_key(o.target);
            assert!(slots.insert(u.cell));
        }
        view.own[2].cell.0 += 1;
        view.own[2].mission = Some(MissionType::Guard);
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
            for u in &mut view.own[2..] {
                u.deployed = true;
            }
        }
    }
}
