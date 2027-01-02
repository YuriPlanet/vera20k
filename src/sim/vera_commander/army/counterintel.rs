//! A sensor reports a destination and can expose a disguise. Neither
//! report authorizes the commander to focus ordinary guns on a spy.
use super::*;

pub(crate) fn reports(
    sim: &Simulation,
    view: &mut View,
    p: &Profiles,
    state: &ArmyState,
) -> Vec<Seen> {
    let mut alarms = Vec::new();
    view.seen.retain(|e| {
        if !p.get(e.type_id).is_some_and(|g| g.spy)
            || state.observed_drops.contains_key(&e.id)
            || !sim
                .fog()
                .detects_disguise_for_house(view.owner, e.cell.0, e.cell.1)
            || !sim
                .entities()
                .get(e.id)
                .and_then(|u| u.active_disguise())
                .is_some_and(|d| d.disguised())
        {
            return true;
        }
        alarms.push(e.clone());
        false
    });
    alarms
}

// A stolen agent can come back even if its new owner cannot train one.
// Remember the risk without revealing the agent's current location.
pub(crate) fn stolen(sim: &Simulation, view: &View, p: &Profiles) -> bool {
    view.contacts().any(|e| {
        sim.entities().capture_manager(e.id).is_some_and(|m| {
            m.victims().any(|id| {
                m.original_owner(id) == Some(view.owner)
                    && sim.entities().get(id).is_some_and(|u| {
                        u.owner() == e.owner && p.get(u.type_ref()).is_some_and(|body| body.spy)
                    })
            })
        })
    })
}

fn controller(g: &Profile) -> bool {
    g.detect_disguise
        && g.kind == Kind::Infantry
        && !g.flies
        && !g.naval
        && g.vs_ground
            .iter()
            .zip(&g.vs_plain)
            .any(|(all, plain)| all > plain)
}

fn ready(sim: &Simulation, rules: &RuleSet, u: &Own) -> bool {
    !u.docked
        && !u.in_team
        && !u.deployed
        && !sim.entities().capture_manager(u.id).is_some_and(|m| {
            m.is_full(
                sim.capture_effective_count(u.id, rules)
                    .unwrap_or_else(|| m.count()),
            )
        })
}

pub(crate) fn recruit(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    p: &Profiles,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
    money: i32,
) -> Option<InternedId> {
    if money < 3500
        || !view
            .own
            .iter()
            .any(|u| p.get(u.type_id).is_some_and(|g| g.spyable))
        || view.own.iter().any(|u| {
            p.get(u.type_id).is_some_and(controller)
                && super::super::supply::for_demand(sim, view, p, u)
        })
        || super::super::supply::orders(sim, view.owner)
            .any(|(id, _)| p.get(id).is_some_and(controller))
    {
        return None;
    }
    p.detector_types()
        .iter()
        .filter_map(|&(_, _, id)| {
            let g = p.get(id)?;
            let ty = sim.interner().object_type(id, rules)?;
            if !controller(g) || !roster.can_build(sim, rules, ty) {
                return None;
            }
            let cost = sim.cost_of(view.owner, ty, rules);
            (money.saturating_sub(cost) >= 2500).then_some((cost, id))
        })
        .min()
        .map(|(_, id)| id)
}

pub(crate) fn respond(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    p: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    alarms: &[Seen],
) {
    let eligible = |u: &Own, s: &ArmyState| {
        ready(sim, rules, u)
            && !out_with_attack(s, u.id)
            && !insertion::reserved(s, u.id)
            && !s.boarding.contains_key(&u.id)
            && matches!(
                u.mission,
                None | Some(
                    MissionType::Guard
                        | MissionType::AreaGuard
                        | MissionType::Sleep
                        | MissionType::Stop
                )
            )
    };
    for spy in alarms {
        let Some(body) = p.get(spy.type_id) else {
            continue;
        };
        if body.immune_psionics || spy.invulnerable {
            continue;
        }
        if let Some(u) = view
            .own
            .iter()
            .filter(|u| {
                eligible(u, state)
                    && !orders.held(u.id)
                    && p.get(u.type_id).is_some_and(|gun| {
                        controller(gun)
                            && gun.vs_ground[body.armor] > gun.vs_plain[body.armor]
                            && distance_sq(u.cell, spy.cell)
                                <= (gun.ground_range.clamp(0, 64) + 10).pow(2)
                            && unit_reaches(sim, p, u, spy.cell, gun.ground_range.clamp(0, 8))
                    })
                    && crate::sim::commander_bridge::can_link(sim, rules, u.id, spy.id)
            })
            .min_by_key(|u| (distance_sq(u.cell, spy.cell), u.id))
        {
            orders.attack(state, &[u], spy);
            orders.hold(u.id);
        }
    }

    // Use the same powered sensor and intent test as presentation.
    // Only shift a nearby idle reserve, never send it to a distant attacker.
    if !view.own.iter().any(|u| {
        u.kind.building()
            && sim
                .interner()
                .object_type(u.type_id, rules)
                .is_some_and(|g| g.psychic_detection_radius > 0)
    }) {
        return;
    }
    let sites: Vec<_> = sim.psychic_detection_sites(view.owner, rules).collect();
    if sites.is_empty() {
        return;
    }
    let cells = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    for e in view
        .contacts()
        .filter(|e| e.kind.fights() && !e.invulnerable)
    {
        let Some(body) = p.get(e.type_id) else {
            continue;
        };
        let Some(&(site, _)) = sites.iter().find(|s| {
            sim.techno_intent_psychically_detected(
                e.id,
                view.owner,
                std::slice::from_ref(s),
                cells.as_ref(),
            )
        }) else {
            continue;
        };
        let center = ((site.x / 256).max(0) as u16, (site.y / 256).max(0) as u16);
        if distance_sq(e.cell, center) < 12 * 12 {
            continue;
        }
        let post = toward(center, e.cell, 6);
        let answers = |u: &Own| {
            p.get(u.type_id).is_some_and(|g| {
                !g.flies
                    && !g.naval
                    && g.passengers == 0
                    && !g.spy
                    && g.speed > 0
                    && g.rate_vs(body) > 0
            })
        };
        if view.army().any(|u| {
            !u.docked
                && answers(u)
                && (distance_sq(u.cell, post) <= 4 * 4
                    || u.mission == Some(MissionType::Move)
                        && state.orders.get(&u.id).is_some_and(|o| {
                            o.kind == MOVE && distance_sq(decode_cell_key(o.target), post) <= 4 * 4
                        }))
        }) {
            continue;
        }
        if let Some(u) = view
            .army()
            .filter(|u| {
                !orders.held(u.id)
                    && distance_sq(u.cell, center) <= 14 * 14
                    && answers(u)
                    && eligible(u, state)
                    && unit_reaches(sim, p, u, post, 1)
                    && sim.entities().attack_target_of(u.id).is_none()
            })
            .min_by_key(|u| (distance_sq(u.cell, post), u.id))
        {
            orders.move_to(state, &[u], post);
            orders.hold(u.id);
            break;
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_sensor_contact_goes_to_a_controller_but_a_witnessed_drop_stays_exposed() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=GUARD\n1=AGENT\n2=LINK\n\
         [GUARD]\nStrength=125\nSpeed=5\nDetectDisguise=yes\nPrimary=Shot\n\
         [AGENT]\nStrength=100\nSpeed=5\nAgent=yes\nCanDisguise=yes\nInfiltrate=yes\n\
         [LINK]\nStrength=100\nSpeed=5\nDetectDisguise=yes\nPrimary=Pulse\n\
         [Warheads]\n0=Normal\n1=Take\n[Take]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Normal]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Shot]\nDamage=50\nRange=7\nROF=10\nWarhead=Normal\nProjectile=Ray\n\
         [Pulse]\nDamage=1\nRange=7\nROF=10\nWarhead=Take\nProjectile=Ray\n[Ray]\nAG=yes\n",
    )).unwrap();
    let mut sim = rival_arena(&rules, 123);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    let owner = sim.interner().get("Russians").unwrap();
    let model = sim.interner().get("GUARD").unwrap();
    let gun = sim
        .spawn_object("GUARD", "Russians", 8, 8, 0, &rules)
        .unwrap();
    let link = sim
        .spawn_object("LINK", "Russians", 7, 9, 0, &rules)
        .unwrap();
    let spy = sim
        .spawn_object("AGENT", "Americans", 10, 8, 0, &rules)
        .unwrap();
    sim.entity_mut_for_test(spy)
        .unwrap()
        .disguise_mut_for_test()
        .acquire(0, Some(model), Some(owner));
    sim.fog_mut_for_test()
        .disguise_detect_add_at(owner, (10, 8), 2);
    let p = Profiles::new(sim.interner(), &rules);
    let mut state = ArmyState::default();
    let mut v = View::read(&sim, &rules, &p, owner, true, false).unwrap();
    assert!(v.contact(spy).is_some());
    let alarms = reports(&sim, &mut v, &p, &state);
    assert_eq!(alarms.len(), 1);
    assert!(v.contact(spy).is_none());
    let mut o = Orders::new(owner, 1, v.frame);
    respond(&sim, &rules, &v, &p, &mut state, &mut o, &alarms);
    assert!(!o.held(gun));
    assert!(o.held(link));
    state.observed_drops.insert(spy, v.frame);
    let mut v = View::read(&sim, &rules, &p, owner, true, false).unwrap();
    assert!(reports(&sim, &mut v, &p, &state).is_empty());
    assert!(v.contact(spy).is_some());

    // A returning spy is a threat even when the new house has no agents
    // on its build list. An unrelated controller must not raise the alarm.
    let foreign = sim
        .spawn_object("LINK", "Americans", 11, 9, 0, &rules)
        .unwrap();
    let v = View::read(&sim, &rules, &p, owner, true, false).unwrap();
    assert!(!stolen(&sim, &v, &p));
    use crate::sim::capture_manager::CaptureManagerState;
    sim.entity_mut_for_test(foreign)
        .unwrap()
        .set_capture_manager_for_test(Box::new(CaptureManagerState::with_nodes_for_test(&[(
            spy, owner,
        )])));
    assert!(stolen(&sim, &v, &p));
}
