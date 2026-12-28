//! Local response to slow, short-range bombers. Count ground cover at the
//! threatened base separately from aircraft that can leave it on a raid.
use super::*;

pub(crate) struct Alarm<'a> {
    target: &'a Seen,
    bomber: &'a Profile,
    post: (u16, u16),
    pub(crate) short: bool,
}

impl Alarm<'_> {
    pub(crate) fn mobile_cover(&self, p: &Profile) -> bool {
        p.kind == Kind::Vehicle
            && !p.flies
            && p.speed > 0
            && p.air_range > 0
            && p.hits_air()
            && p.rate_vs(self.bomber) > 0
    }
}

pub(crate) fn incoming<'a>(view: &'a View, profiles: &'a Profiles) -> Option<Alarm<'a>> {
    use crate::sim::ai_tower_caps::{AIR_COVER, AIR_MOST, AIR_REACH};
    let threats: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            if e.kind != Kind::Air
                || !p.flies
                || p.airport_bound
                || p.passengers != 0
                || p.speed > 6
                || p.ground_range > 3
                || p.rate_vs_buildings() == 0
                || e.hp <= 0
                || e.invulnerable
            {
                return None;
            }
            let warning = AIR_REACH + p.speed.clamp(1, 6) * 5;
            view.own
                .iter()
                .filter(|u| {
                    u.kind.building()
                        && !u.invulnerable
                        && distance_sq(e.cell, u.cell) <= warning * warning
                        && profiles
                            .get(u.type_id)
                            .is_some_and(|asset| p.rate_vs(asset) > 0)
                })
                .map(|u| (distance_sq(e.cell, u.cell), u.cell))
                .min()
                .map(|(d, post)| (d, e, p, post))
        })
        .collect();
    let (_, target, bomber, post) = threats
        .iter()
        .copied()
        .min_by_key(|&(d, e, _, _)| (d, e.id))?;
    let needed = (AIR_COVER
        + threats
            .iter()
            .filter(|x| distance_sq(x.3, post) <= 20 * 20)
            .count()
            .saturating_sub(1))
    .min(AIR_MOST);
    let mut raid = Alarm {
        target,
        bomber,
        post,
        short: false,
    };
    raid.short = view
        .army()
        .filter(|u| {
            !u.docked
                && distance_sq(u.cell, post) <= 22 * 22
                && fighting_profile(profiles, u).is_some_and(|p| raid.mobile_cover(p))
        })
        .take(needed)
        .count()
        < needed;
    Some(raid)
}

pub(super) fn intercept(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    assigned: &mut BTreeSet<u64>,
) {
    let Some(raid) = incoming(view, profiles) else {
        return;
    };
    for u in view.army() {
        if assigned.contains(&u.id)
            || orders.held(u.id)
            || u.docked
            || u.deploy_transitioning
            || !matches!(u.kind, Kind::Air | Kind::Vehicle)
            || distance_sq(u.cell, raid.post) > 32 * 32
        {
            continue;
        }
        let Some(p) = fighting_profile(profiles, u) else {
            continue;
        };
        if p.airport_bound
            || !p.hits_air()
            || p.air_range < 1
            || p.rate_vs(raid.bomber) <= 0
            || p.repairs()
            || p.passengers > 0 && !p.gunner
        {
            continue;
        }
        let range = p.air_range.min(64);
        if distance_sq(u.cell, raid.target.cell) <= range * range
            || (p.flies && distance_sq(raid.post, raid.target.cell) <= 26 * 26)
        {
            orders.attack(state, &[u], raid.target);
        } else if raid.mobile_cover(p)
            && let Some(post) = reachable_near(
                sim,
                p.zone,
                u.cell,
                toward(raid.post, raid.target.cell, 3),
                4,
            )
        {
            // A shore gun cannot follow a bomber out to sea.
            if distance_sq(u.cell, raid.post) > 4 * 4 {
                orders.move_to_exact(state, u, post);
            }
        } else {
            continue;
        }
        assigned.insert(u.id);
        orders.hold(u.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn aircraft_do_not_fill_mobile_ground_cover_and_intercept_together() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |name: &str| sim.interner().get(name).unwrap();
    let own = |id, name, kind, x| Own {
        kind,
        type_id: key(name),
        ..engineer_at(id, (x, 30))
    };
    let mut view = huts_view(
        1000,
        vec![
            own(1, "YACNST", Kind::Building, 30),
            own(2, "DISK", Kind::Air, 38),
            own(3, "DISK", Kind::Air, 29),
            own(4, "DISK", Kind::Air, 70),
            own(5, "LTNK", Kind::Vehicle, 30),
        ],
        vec![],
    );
    view.seen = vec![Seen {
        id: 50,
        type_id: key("ZEP"),
        kind: Kind::Air,
        owner: key("Russians"),
        hp: 1500,
        cell: (49, 30),
        cargo: vec![],
        invulnerable: false,
        on_bridge: false,
    }];
    let raid = incoming(&view, &profiles).unwrap();
    assert!(raid.short);
    for (name, eligible) in [
        ("YTNK", true),
        ("HTK", true),
        ("LTNK", false),
        ("DISK", false),
    ] {
        assert_eq!(
            raid.mobile_cover(profiles.get(key(name)).unwrap()),
            eligible,
            "{name}"
        );
    }
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 0, view.frame);
    let mut defenders = BTreeSet::new();
    intercept(
        &sim,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &mut defenders,
    );
    assert_eq!(defenders, BTreeSet::from([2, 3]));
    assert!(defenders.iter().all(|id| state.orders[id].target == 50));
    view.own.extend([
        own(6, "YTNK", Kind::Vehicle, 31),
        own(7, "YTNK", Kind::Vehicle, 29),
    ]);
    assert!(!incoming(&view, &profiles).unwrap().short);
    view.seen[0].type_id = key("ORCA");
    assert!(incoming(&view, &profiles).is_none());
}
