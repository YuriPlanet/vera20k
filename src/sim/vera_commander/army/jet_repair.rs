//! Alt-click a repair building while the aircraft is returning. During a
//! plain Move the same object order would just send it past the building.
use super::*;

const APPROACH: u8 = 17;
const SERVICE: u8 = 18;
const APPROACH_TIMEOUT: u32 = 450;
const SERVICE_TIMEOUT: u32 = 900;

fn deadline(kind: u8) -> u32 {
    if kind == SERVICE { SERVICE_TIMEOUT } else { APPROACH_TIMEOUT }
}

pub(super) fn reserved_bay(order: &LastOrder, frame: u32) -> Option<u64> {
    (matches!(order.kind, APPROACH | SERVICE)
        && frame.saturating_sub(order.frame) < deadline(order.kind)).then_some(order.target)
}

fn landed(jet: &Own, contact: bool) -> bool {
    contact && !jet.airborne && matches!(jet.mission, Some(MissionType::Sleep | MissionType::Guard))
}

pub(super) fn route(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    strike: &mut Vec<&Own>,
) {
    let mut claimed: BTreeSet<_> = state
        .orders
        .iter()
        .filter_map(|(&id, o)| {
            let actor = view.unit(id)?;
            let reserved = match actor.kind {
                Kind::Air => return reserved_bay(o, view.frame),
                Kind::Vehicle | Kind::Naval => o.kind == ENTER,
                _ => false,
            };
            (reserved && view.frame.saturating_sub(o.frame) < SERVICE_TIMEOUT).then_some(o.target)
        })
        .collect();
    strike.retain(|&jet| {
        let Some(ty) = sim.interner().object_type(jet.type_id, rules) else {
            return true;
        };
        let last = state
            .orders
            .get(&jet.id)
            .copied()
            .filter(|o| matches!(o.kind, APPROACH | SERVICE | ENTER));
        let returning = jet.airborne && jet.mission == Some(MissionType::Enter);
        if last.is_none() && (jet.hp >= ty.strength || !landed(jet, true)) {
            return true;
        }
        let facility = |b: &Own| sim.interner().object_type(b.type_id, rules);
        let contact = |id| {
            sim.entities()
                .get(jet.id)
                .is_some_and(|e| e.seldom.radio_contacts.contains(id))
        };
        let near = |b: &&Own| (distance_sq(jet.cell, b.cell), b.id);
        let available = |b: &Own| {
            sim.entities().get(b.id).is_some_and(|e| {
                e.seldom.radio_contacts.has_free_or(jet.id)
                    && e.building_online()
                    && !e.in_construction_bstate()
            })
        };
        let pad = view
            .own
            .iter()
            .filter(|b| {
                b.kind.building()
                    && facility(b).is_some_and(|t| {
                        t.helipad && ty.dock.iter().any(|id| id.eq_ignore_ascii_case(&t.id))
                    })
                    && available(b)
            })
            .min_by_key(|b| (!contact(b.id), near(b)));
        let Some(pad) = pad else {
            // A lost or fully occupied airfield must not suspend recovery forever.
            if let Some(order) = last {
                if view.frame.saturating_sub(order.frame) < deadline(order.kind)
                    && view.unit(order.target).is_some_and(available)
                {
                    return false;
                }
                state.orders.remove(&jet.id);
            }
            return true;
        };
        if last.is_none() && !contact(pad.id) {
            return true;
        }
        // Leave room for takeoff and the transition to auto-return. Never divert
        // a sortie that is still coming home from its target.
        let staging = if last.is_none() {
            let Some(point) = [
                (-7, 8),
                (7, 8),
                (-7, -8),
                (7, -8),
                (0, 10),
                (0, -10),
                (10, 0),
                (-10, 0),
            ]
            .into_iter()
            .filter_map(|(dx, dy)| {
                Some((
                    pad.cell.0.checked_add_signed(dx)?,
                    pad.cell.1.checked_add_signed(dy)?,
                ))
            })
            .find(|&c| {
                reach_at(sim, MovementZone::Normal, c).is_some()
                    && !orders.blocks_ground_cell(c, false)
                    && !view.own.iter().any(|u| distance_sq(u.cell, c) <= 4)
                    && !view.contacts().any(|e| distance_sq(e.cell, c) <= 100)
            }) else {
                return true;
            };
            point
        } else {
            pad.cell
        };
        let mut send = |bay: &Own, kind, point: (u16, u16)| {
            if orders.held(jet.id) {
                return;
            }
            let command = if kind == APPROACH {
                Command::Move {
                    entity_id: jet.id,
                    target_rx: point.0,
                    target_ry: point.1,
                }
            } else {
                Command::MoveToObject {
                    entity_id: jet.id,
                    target_id: bay.id,
                }
            };
            orders.push([command]);
            state.orders.insert(
                jet.id,
                LastOrder {
                    kind,
                    target: bay.id,
                    frame: view.frame,
                },
            );
            orders.hold(jet.id);
        };
        if let Some(order) = last {
            let age = view.frame.saturating_sub(order.frame);
            if order.kind == ENTER {
                if order.target == pad.id && landed(jet, contact(order.target)) {
                    if jet.ammo_full {
                        state.orders.remove(&jet.id);
                        return true;
                    }
                    return false;
                }
                if age < APPROACH_TIMEOUT && order.target == pad.id {
                    return false;
                }
            } else if let Some(bay) = view.unit(order.target)
                && jet.hp < ty.strength
                && available(bay)
                && facility(bay).is_some_and(|t| t.unit_repair && !t.helipad)
            {
                if order.kind == SERVICE && age < SERVICE_TIMEOUT {
                    return false;
                }
                if order.kind == APPROACH && age < APPROACH_TIMEOUT {
                    if returning {
                        send(bay, SERVICE, bay.cell);
                    }
                    return false;
                }
            }
            // A lost bay or an interrupted service also goes through the pad.
            if !orders.held(jet.id) {
                state.orders.remove(&jet.id);
                orders.enter(state, &[jet], pad.id);
                orders.hold(jet.id);
            }
            return false;
        }
        let Some(bay) = view
            .own
            .iter()
            .filter(|b| {
                b.kind.building()
                    && facility(b).is_some_and(|t| t.unit_repair && !t.helipad)
                    && !claimed.contains(&b.id)
                    && available(b)
                    && distance_sq(pad.cell, b.cell) <= 32 * 32
            })
            .min_by_key(near)
        else {
            return true;
        };
        claimed.insert(bay.id);
        send(bay, APPROACH, staging);
        false
    });
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::tests::{engineer_at, huts_view};
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    #[test]
    fn service_only_on_return_then_back_to_pad_even_when_loaded() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[BuildingTypes]\n0=PAD\n1=BAY\n[AircraftTypes]\n0=JET\n\
             [PAD]\nStrength=1000\nHelipad=yes\nNumberOfDocks=4\nUnitReload=yes\n\
             [BAY]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n\
             [JET]\nAirportBound=yes\nStrength=150\nDock=PAD\n",
        ))
        .unwrap();
        let mut sim = rival_arena_with_size(&rules, 17, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let pad = sim
            .spawn_object("PAD", "Russians", 20, 20, 0, &rules)
            .unwrap();
        let bay = sim
            .spawn_object("BAY", "Russians", 24, 24, 0, &rules)
            .unwrap();
        let unit = |id, name, kind, cell| Own {
            kind,
            type_id: sim.interner().get(name).unwrap(),
            ..engineer_at(id, cell)
        };
        let mut view = huts_view(
            30,
            vec![
                unit(pad, "PAD", Kind::Building, (20, 20)),
                unit(bay, "BAY", Kind::Building, (24, 24)),
                unit(90, "JET", Kind::Air, (30, 30)),
            ],
            vec![],
        );
        let mut state = ArmyState::default();
        let mut think = |state: &mut ArmyState, mission, hp| {
            view.frame += 30;
            view.own[2].airborne = true;
            view.own[2].mission = Some(mission);
            view.own[2].hp = hp;
            let mut group = vec![&view.own[2]];
            let mut orders = Orders::new(view.owner, 1, view.frame);
            route(&sim, &rules, &view, state, &mut orders, &mut group);
            (
                group.len(),
                orders
                    .into_groups()
                    .into_iter()
                    .flatten()
                    .map(|e| e.payload)
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(think(&mut state, MissionType::Attack, 50).0, 1);
        assert_eq!(think(&mut state, MissionType::Enter, 50), (1, vec![]));
        state.orders.insert(
            90,
            LastOrder {
                kind: APPROACH,
                target: bay,
                frame: 90,
            },
        );
        assert_eq!(
            think(&mut state, MissionType::Enter, 50).1,
            vec![Command::MoveToObject {
                entity_id: 90,
                target_id: bay
            }]
        );
        assert_eq!(think(&mut state, MissionType::Guard, 125), (0, vec![]));
        assert_eq!(
            think(&mut state, MissionType::Guard, 150).1,
            vec![Command::clicked_mission(
                90,
                MissionType::Enter,
                TargetKind::Entity(pad)
            )]
        );
        assert_eq!(think(&mut state, MissionType::Enter, 150), (0, vec![]));
        assert!(!landed(&view.own[2], true));
        view.own[2].mission = Some(MissionType::Sleep);
        view.own[2].airborne = false;
        assert!(landed(&view.own[2], true));
        assert!(!landed(&view.own[2], false));

        // If the old target no longer offers a pad, switch immediately.
        state.orders.insert(90, LastOrder { kind: ENTER, target: bay, frame: view.frame });
        let mut group = vec![&view.own[2]];
        let mut orders = Orders::new(view.owner, 1, view.frame);
        route(&sim, &rules, &view, &mut state, &mut orders, &mut group);
        assert_eq!(state.orders[&90].target, pad);

        // With no pad, an active trip may finish but cannot hold a jet past
        // either timeout. An already lost pad releases its return order too.
        view.own.remove(0);
        view.own[1].hp = 50;
        for (kind, target, age, held) in [
            (APPROACH, bay, 449, true),
            (APPROACH, bay, 450, false),
            (SERVICE, bay, 899, true),
            (SERVICE, bay, 900, false),
            (ENTER, pad, 1, false),
        ] {
            view.frame = 1000 + age;
            state.orders.insert(90, LastOrder { kind, target, frame: 1000 });
            let mut group = vec![&view.own[1]];
            let mut orders = Orders::new(view.owner, 1, view.frame);
            route(&sim, &rules, &view, &mut state, &mut orders, &mut group);
            assert_eq!(state.orders.contains_key(&90), held);
            assert_eq!(group.is_empty(), held);
            assert!(orders.into_groups().is_empty());
        }
    }
}
