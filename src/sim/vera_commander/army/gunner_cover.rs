//! Restore the carrier's anti-air weapon during a local raid.
use super::*;

pub(super) fn respond(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    resting: &mut BTreeSet<u64>,
) {
    let Some(cells) = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated)
    else {
        return;
    };
    let threats: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            if !p.flies || !p.hits_ground() || e.invulnerable {
                return None;
            }
            let (obj, status) = sim.entities().get_with_status(e.id)?;
            crate::sim::movement::air_movement::is_high_flying_in_query(obj, status, &cells, None)
                .then_some((e, p))
        })
        .collect();
    cover(view, profiles, state, orders, resting, &threats);
}

fn cover(
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    resting: &mut BTreeSet<u64>,
    threats: &[(&Seen, &Profile)],
) {
    if threats.is_empty() || state.mode == Mode::Retreat {
        return;
    }
    for u in view.army() {
        let Some(hull) = profiles.get(u.type_id) else {
            continue;
        };
        if !hull.gunner
            || !hull.hits_air()
            || hull.no_manual_enter
            || hull.open_topped
            || u.kind != Kind::Vehicle
            || u.docked
            || u.in_team
            || u.on_bridge
            || u.passengers > 1
            || orders.held(u.id)
            || resting.contains(&u.id)
            || state.repair_queue.contains_key(&u.id)
            || insertion::reserved(state, u.id)
            || tech_rides::committed_to_trip(view, state, u)
            || state.tech_ride.is_some_and(|ride| ride.carrier == u.id)
            || state.boarding.values().any(|&(to, _)| to == u.id)
        {
            continue;
        }
        let reach = (hull.air_range + hull.high_air_bonus).clamp(0, 128);
        let Some((target, d)) = threats
            .iter()
            .filter(|(_, p)| hull.rate_vs(p) > 0)
            .map(|(e, _)| (e.id, distance_sq(u.cell, e.cell)))
            .filter(|&(_, d)| d <= (reach + 2).pow(2))
            .min_by_key(|&(id, d)| (d, id))
        else {
            continue;
        };
        if u.passengers == 1 {
            let Some(&gunner) = u.cargo.first() else {
                continue;
            };
            let Some(loaded) = profiles.part(Part::Gunner(u.type_id, gunner)) else {
                continue;
            };
            if loaded.hits_air()
                || loaded.repairs()
                || !loaded.hits_ground()
                || !profiles
                    .get(gunner)
                    .is_some_and(|r| r.kind == Kind::Infantry && !r.spy)
            {
                continue;
            }
            if u.mission != Some(MissionType::Unload) {
                let before = orders.groups().len();
                orders.unload(u.id);
                if orders.groups().len() == before {
                    continue;
                }
                state.orders.remove(&u.id);
            }
        } else if d <= reach.pow(2) {
            // A car waiting for a future passenger is free to intercept.
            // A crew already on the way is excluded above.
            let duty = if orders.duty_of(state, u.id) == Some(Duty::Crew) {
                Duty::AirIntercept
            } else {
                Duty::Defend
            };
            if !orders.reserve(u.id, duty) {
                continue;
            }
            orders.during(duty, |o| o.issue_attack(state, &[u], target));
        }
        // Leave the gun empty until the raid clears. Normal crew selection
        // can then pick up the former rider if still nearby and suitable.
        state.crew_wait.remove(&u.id);
        orders.hold(u.id);
        resting.insert(u.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_air_raid_frees_missiles_then_releases_the_car() {
    use super::tests::{engineer_at, huts_view};
    use crate::rules::ini_parser::IniFile;
    use crate::sim::intern::StringInterner;
    use crate::sim::vera_commander::crew_plan::tests::crew_rules;
    let text = crew_rules()
        .replace("=FV\n", "=WAGON\n")
        .replace("[FV]", "[WAGON]\nAirRangeBonus=4")
        .replace("SNIPE", "MARKSMAN")
        + "[AircraftTypes]\n0=JET\n[JET]\nStrength=200\nArmor=light\nPrimary=HoverMissile\n";
    let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
    let mut ids = StringInterner::new();
    let [car, rifle, missile, engineer, jet] =
        ["WAGON", "MARKSMAN", "GGI", "ENGINEER", "JET"].map(|id| ids.intern(id));
    let profiles = Profiles::new(&ids, &rules);
    let enemy = Seen {
        id: 90,
        type_id: jet,
        owner: InternedId::default(),
        hp: 100,
        kind: Kind::Air,
        cell: (19, 10),
        cargo: vec![],
        on_bridge: false,
        invulnerable: false,
    };
    let mut state = ArmyState::default();
    for (gunner, near, protected, unload, hold) in [
        (Some(missile), true, false, false, false),
        (Some(engineer), true, false, false, false),
        (Some(rifle), false, false, false, false),
        (Some(rifle), true, true, false, false),
        (Some(rifle), true, false, true, true),
        (None, true, false, false, true),
        (None, false, false, false, false),
    ] {
        let u = Own {
            type_id: car,
            kind: Kind::Vehicle,
            passengers: u32::from(gunner.is_some()),
            cargo: gunner.into_iter().collect(),
            ..engineer_at(50, (10, 10))
        };
        let view = huts_view(60, vec![u], vec![]);
        let mut orders = Orders::new(view.owner, 60, 60);
        let mut resting = BTreeSet::new();
        if protected {
            state.repair_queue.insert(50, (80, 0, (15, 20)));
        } else {
            state.repair_queue.remove(&50);
        }
        if near && gunner.is_none() {
            state.crew_wait.insert(50, 30);
            state.tasks.insert(
                50,
                crate::sim::commander_state::UnitTask {
                    duty: Duty::Crew,
                    since: 30,
                    confirmed: 30,
                    resume_wave: None,
                },
            );
        }
        orders.start_tasks(&mut state, &view, false);
        let threats = [(&enemy, profiles.get(jet).unwrap())];
        cover(
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &mut resting,
            if near { &threats } else { &[] },
        );
        assert_eq!(orders.held(50), hold, "{gunner:?}");
        assert_eq!(
            orders
                .groups()
                .iter()
                .flatten()
                .any(|e| matches!(e.payload, Command::UnloadPassengers { transport_id: 50 })),
            unload
        );
        if near && gunner.is_none() {
            assert_eq!(state.orders[&50].target, 90);
        }
    }
}
