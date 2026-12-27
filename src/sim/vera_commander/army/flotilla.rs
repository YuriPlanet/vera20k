//! Keep idle reinforcements at a contested port until they can sail
//! together. Leave emergencies and nearby contacts to the interceptors.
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
        // Cloaking between salvos must not prematurely release a waiting pair.
        if opposition.len() < 2
            && !fleet.iter().any(|s| {
                state
                    .orders
                    .get(&s.id)
                    .is_some_and(|o| o.kind == WAIT_FOR_FLEET && here(s.cell))
            })
        {
            continue;
        }
        let fresh: Vec<_> = fleet
            .iter()
            .copied()
            .filter(|s| {
                !s.docked
                    && !orders.held(s.id)
                    && here(s.cell)
                    && profiles
                        .get(s.type_id)
                        .is_some_and(|p| p.hits_ships && !p.hits_air())
                    && matches!(
                        s.mission,
                        None | Some(
                            MissionType::Guard | MissionType::AreaGuard | MissionType::Stop
                        )
                    )
                    && state.orders.get(&s.id).is_none_or(|o| {
                        o.kind == WAIT_FOR_FLEET || view.frame.saturating_sub(o.frame) > 180
                    })
                    && view.own.iter().any(|u| {
                        profiles.get(u.type_id).is_some_and(|p| p.naval_factory)
                            && distance_sq(u.cell, s.cell) <= 14 * 14
                    })
            })
            .collect();
        if fresh.is_empty() {
            continue;
        }
        let desired = (opposition.len() + 1).clamp(4, 8);
        let threatened = view
            .contacts()
            .filter(|e| e.kind == Kind::Naval && !e.invulnerable && here(e.cell))
            .any(|e| {
                fresh.iter().any(|s| {
                    let range = profiles
                        .get(e.type_id)
                        .map_or(0, |p| p.ground_range.clamp(0, 64));
                    let own = profiles
                        .get(s.type_id)
                        .map_or(0, |p| p.ground_range.clamp(0, 64));
                    distance_sq(s.cell, e.cell) <= (range + 4).max(14).max(own).pow(2)
                })
            });
        let expired = fresh.iter().any(|s| {
            state.orders.get(&s.id).is_some_and(|o| {
                o.kind == WAIT_FOR_FLEET && view.frame.saturating_sub(o.frame) >= MAX_WAIT
            })
        });
        let urgent = view.contacts().any(|e| {
            e.kind == Kind::Naval && here(e.cell) && counterbattery::urgency(e, view, profiles) >= 2
        });
        if fresh.len() >= desired || threatened || expired || urgent {
            for s in fresh {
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
        for s in &fresh {
            if state
                .orders
                .get(&s.id)
                .is_none_or(|o| o.kind != WAIT_FOR_FLEET)
            {
                state.orders.insert(
                    s.id,
                    LastOrder {
                        kind: WAIT_FOR_FLEET,
                        target: yard.id,
                        frame: view.frame,
                    },
                );
            }
            orders.hold(s.id);
        }
        fleet.retain(|s| !fresh.iter().any(|w| w.id == s.id));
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
    let ships: Vec<_> = (2..6)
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
    for (frame, size, x, expected) in [
        (90, 2, 68, 0),
        (110, 2, 68, 0),
        (120, 4, 68, 4),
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
        assert_eq!(fleet.len(), expected, "frame {frame}");
    }
}
