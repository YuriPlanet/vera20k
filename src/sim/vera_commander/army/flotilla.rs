//! Gather idle reinforcements in each connected sea before a sortie. Leave emergencies and nearby contacts to the interceptors.
use super::*;

const WAIT_FOR_FLEET: u8 = 32;
const MAX_WAIT: u32 = 2700;

pub(super) fn assemble(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &mut Vec<&Own>,
) {
    if fleet.is_empty() {
        return;
    }
    let mut seas = Vec::new();
    for yard in view.own.iter().filter(|u| {
        profiles.get(u.type_id).is_some_and(|p| {
            p.naval_factory && p.factory == Some(crate::rules::object_type::FactoryType::UnitType)
        })
    }) {
        let Some(at) = zone_cell(sim, MovementZone::Water, yard.cell) else {
            continue;
        };
        let here = |cell| counterbattery::same_sea(sim, at, cell);
        if seas.iter().copied().any(here) {
            continue;
        }
        seas.push(at);
        let opposition: Vec<_> = view
            .contacts()
            .filter(|e| {
                e.kind == Kind::Naval
                    && !e.invulnerable
                    && profiles.get(e.type_id).is_some_and(|p| p.hits_ships)
                    && here(e.cell)
            })
            .collect();
        let funded = crate::sim::credit_income::available_money(sim.houses(), view.owner) >= 8000;
        let waiting = |id| {
            state
                .orders
                .get(&id)
                .copied()
                .filter(|o| o.kind == WAIT_FOR_FLEET)
        };
        // A single local fight must not release every reserve in the sea.
        // Reinforcements already taking part in an operation stay with it.
        let mut fresh = Vec::new();
        let mut released = Vec::new();
        for &s in fleet.iter() {
            if s.docked || orders.held(s.id) || !here(s.cell) {
                continue;
            }
            let Some(gun) = profiles
                .get(s.type_id)
                .filter(|p| p.hits_ships && !p.hits_air() && p.speed > 0)
            else {
                continue;
            };
            let prior = waiting(s.id);
            let idle = matches!(
                s.mission,
                None | Some(
                    MissionType::Guard
                        | MissionType::AreaGuard
                        | MissionType::Stop
                        | MissionType::Sleep
                )
            );
            let busy = !idle && !(prior.is_some() && s.mission == Some(MissionType::Move));
            let local = opposition.iter().any(|e| {
                let range = profiles
                    .get(e.type_id)
                    .map_or(0, |p| p.ground_range.clamp(0, 64));
                distance_sq(s.cell, e.cell) <= (range + 2).max(gun.ground_range.clamp(0, 64)).pow(2)
            });
            if busy || local {
                if prior.is_some() {
                    released.push(s.id);
                }
                continue;
            }
            fresh.push(s);
        }
        for id in released {
            state.orders.remove(&id);
        }
        if fresh.is_empty() {
            continue;
        }
        let first = fresh
            .iter()
            .filter_map(|s| state.orders.get(&s.id))
            .filter(|o| o.kind == WAIT_FOR_FLEET)
            .min_by_key(|o| (o.frame, o.target))
            .copied();
        // Keep the same station as reinforcements arrive. Start with the
        // largest existing group, even when it is far from any port.
        let near = |cell, at| distance_sq(cell, at) <= 8 * 8;
        let station = first
            .map(|o| decode_cell_key(o.target))
            .filter(|&c| here(c))
            .unwrap_or_else(|| {
                fresh
                    .iter()
                    .min_by_key(|s| {
                        (
                            std::cmp::Reverse(
                                fresh.iter().filter(|u| near(u.cell, s.cell)).count(),
                            ),
                            s.id,
                        )
                    })
                    .unwrap()
                    .cell
            });
        let arrived = fresh.iter().filter(|s| near(s.cell, station)).count();
        let desired = wave_size(opposition.len(), funded);
        let urgent = view.contacts().any(|e| {
            e.kind == Kind::Naval && here(e.cell) && counterbattery::urgency(e, view, profiles) >= 2
        });
        let limit = if funded { MAX_WAIT * 2 } else { MAX_WAIT };
        let expired = first.is_some_and(|o| view.frame.saturating_sub(o.frame) >= limit);
        if !urgent && (arrived >= desired || (expired && arrived >= 3)) {
            // Do not hand a ready wave straight back to unrelated patrol
            // and bombardment objectives before it leaves the station.
            let group: Vec<_> = fresh
                .iter()
                .copied()
                .filter(|s| near(s.cell, station))
                .collect();
            let attacks = |s: &Own, e: &Seen| {
                profiles
                    .get(s.type_id)
                    .zip(profiles.get(e.type_id))
                    .is_some_and(|(gun, target)| {
                        counterbattery::hunter(gun, target)
                            && !strikes::shore_blocked(view, profiles, gun, station, e.cell)
                    })
            };
            if let Some(e) = opposition
                .iter()
                .copied()
                .filter(|e| {
                    group.iter().filter(|s| attacks(s, e)).count() >= 3.max(group.len().div_ceil(2))
                })
                .min_by_key(|e| (distance_sq(station, e.cell), e.hp, e.id))
            {
                let wave: Vec<_> = group.into_iter().filter(|s| attacks(s, e)).collect();
                orders.attack(state, &wave, e);
                for u in &wave {
                    orders.hold(u.id);
                }
                fleet.retain(|u| !orders.held(u.id));
            }
        }
        if urgent
            || expired
            || arrived >= desired
            || (first.is_none() && opposition.len() < 2 && !funded)
        {
            for s in &fresh {
                if state
                    .orders
                    .get(&s.id)
                    .is_some_and(|o| o.kind == WAIT_FOR_FLEET)
                {
                    state.orders.remove(&s.id);
                }
            }
            continue;
        }
        let mut occupied: BTreeSet<_> = view
            .own
            .iter()
            .filter(|u| u.kind == Kind::Naval)
            .map(|s| s.cell)
            .collect();
        for &s in &fresh {
            let old = state
                .orders
                .get(&s.id)
                .filter(|o| o.kind == WAIT_FOR_FLEET)
                .copied();
            if !near(s.cell, station)
                && s.mission != Some(MissionType::Move)
                && let Some(dest) = strikes::firing_water(s.cell, station, 5, |c| {
                    !occupied.contains(&c)
                        && here(c)
                        && profiles
                            .get(s.type_id)
                            .is_some_and(|p| !strikes::shore_blocked(view, profiles, p, s.cell, c))
                })
            {
                occupied.insert(dest);
                orders.move_to_exact(state, s, dest);
            }
            state.orders.insert(
                s.id,
                LastOrder {
                    kind: WAIT_FOR_FLEET,
                    target: cell_key(station),
                    frame: old.map_or(view.frame, |o| o.frame),
                },
            );
            orders.hold(s.id);
        }
        fleet.retain(|s| !fresh.iter().any(|w| w.id == s.id));
    }
}

pub(crate) fn wave_size(threats: usize, funded: bool) -> usize {
    if funded {
        (threats + 2).clamp(6, 12)
    } else {
        (threats + 1).clamp(4, 8)
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn pairs_wait_at_port_but_a_wave_or_local_alarm_sails() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        96,
        (20..80).flat_map(|x| (20..80).map(move |y| (x, y))),
    );
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |name| sim.interner().get(name).unwrap();
    let yard = Own {
        kind: Kind::Building,
        type_id: key("YAYARD"),
        ..engineer_at(1, (30, 30))
    };
    let mut ships: Vec<_> = (2..6)
        .map(|id| Own {
            kind: Kind::Naval,
            type_id: key("BSUB"),
            mission: Some(MissionType::Guard),
            ..engineer_at(id, (32, 30))
        })
        .collect();
    let mut view = huts_view(90, vec![yard], vec![]);
    view.seen = (10..13)
        .map(|id| Seen {
            id,
            type_id: key("SUB"),
            kind: Kind::Naval,
            owner: key("Russians"),
            hp: 500,
            cell: (68, 63),
            cargo: vec![],
            invulnerable: false,
            on_bridge: false,
        })
        .collect();
    let mut state = ArmyState::default();
    ships[3].cell = (53, 30);
    let mut split: Vec<_> = ships.iter().collect();
    let mut orders = Orders::new(view.owner, 0, view.frame);
    assemble(&sim, &view, &profiles, &mut state, &mut orders, &mut split);
    assert!(split.is_empty());
    assert!(
        orders
            .groups()
            .iter()
            .flatten()
            .any(|o| matches!(o.payload, Command::Move { entity_id: 5, .. }))
    );
    ships[3].cell = (31, 31);
    state.orders.clear();
    assert_eq!(wave_size(1, true), 6);
    assert_eq!(wave_size(11, true), 12);
    for (frame, size, x, expected) in [
        (90, 2, 68, 0),
        (110, 2, 68, 0),
        (120, 4, 68, 0),
        (180, 2, 68, 0),
        (210, 2, 33, 2),
        (300, 2, 68, 0),
        (3000, 2, 68, 2),
    ] {
        view.frame = frame;
        view.seen[0].cell = (x, x);
        let hidden = (frame == 110).then(|| std::mem::take(&mut view.seen));
        let mut orders = Orders::new(view.owner, 0, frame);
        let mut fleet: Vec<_> = ships.iter().take(size).collect();
        assemble(&sim, &view, &profiles, &mut state, &mut orders, &mut fleet);
        if let Some(seen) = hidden {
            view.seen = seen;
        }
        if frame == 120 {
            assert_eq!(
                orders
                    .groups()
                    .iter()
                    .flatten()
                    .filter(|o| matches!(o.payload, Command::Attack { target_id: 11, .. }))
                    .count(),
                4
            );
        }
        assert_eq!(fleet.len(), expected, "frame {frame}");
    }
}
