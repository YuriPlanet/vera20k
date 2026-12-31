use super::*;
use crate::sim::commander_bridge::PlayerBuildRoster;
use crate::rules::object_type::ObjectType;

pub(super) fn strike_jet(ty: &ObjectType, p: &model::Profile) -> bool {
    p.airport_bound
        && !ty.spawned
        && p.flies
        && p.rate_vs_buildings() > 0
}

/// Avoid a country-exclusive suicide infantryman or a short-range vehicle
/// whose anti-armor weapon does almost nothing against infantry and structures.
pub(super) fn skip(rules: &RuleSet, ty: &ObjectType, p: &model::Profile) -> bool {
    if ty.required_houses.is_empty() {
        return false;
    }
    match p.kind {
        model::Kind::Infantry => ty
            .weapon_at(0)
            .and_then(|name| rules.weapon(name))
            .is_some_and(|w| w.suicide),
        model::Kind::Vehicle if p.ground_range <= 6 && !p.hits_air() && p.passengers == 0 => {
            let armor = p.vs_ground[3..6].iter().copied().max().unwrap_or(0);
            let light = p.vs_ground[..3].iter().copied().max().unwrap_or(0);
            i64::from(armor) > 10 * i64::from(light).max(p.rate_vs_buildings())
        }
        _ => false,
    }
}

// Some long-range batteries do not advertise themselves as base defenses.
pub(super) fn blocks_column(
    view: &view::View, profiles: &model::Profiles, target: &view::Seen, gun: &model::Profile,
) -> bool {
    !target.invulnerable && !gun.flies && gun.ground_range > 0
        && view.own.iter().any(|u| {
            if u.docked || u.invulnerable || u.hp <= 0 { return false; }
            profiles.get(u.type_id).is_some_and(|p| {
                let range = gun.damaging_range[p.armor].clamp(0, 64);
                let gap = model::distance_sq(u.cell, target.cell);
                !p.flies && range > 0 && gun.rate_vs(p) > 0
                    && ((u.kind.building() && gap <= range.pow(2))
                        || (u.kind.fights() && p.hits_ground() && gap <= (range + 3).pow(2)
                            && range > p.damaging_range[gun.armor]))
            })
        })
}

// Count one complete reload per aircraft. Splash against other objects
// cannot finish a single gun.
pub(super) fn shortfall(
    sim: &Simulation, rules: &RuleSet, view: &view::View, profiles: &model::Profiles,
) -> Option<usize> {
    view.contacts().filter_map(|target| {
        let gun = profiles.get(target.type_id)?;
        if !blocks_column(view, profiles, target, gun) { return None }
        let mut first = 0;
        let damage = view.own.iter().filter_map(|u| {
            let p = profiles.get(u.type_id)?;
            let ty = sim.interner().object_type(u.type_id, rules)?;
            if !strike_jet(ty, p) || p.rate_vs(gun) <= 0 { return None; }
            first = first.max(i64::from(p.direct_hit[gun.armor]));
            Some(i64::from(p.direct_load[gun.armor]))
        }).sum::<i64>();
        let missing = strike_health(sim, rules, target, first) - damage;
        (missing > 0).then_some((missing, gun.armor))
    }).max().map(|(_, armor)| armor)
}

/// Plan for the time between the first and last hit of a staggered wave.
/// Only reserve repairs the defender can pay for. A single lethal hit
/// leaves no interval for a repair.
pub(super) fn strike_health(
    sim: &Simulation,
    rules: &RuleSet,
    target: &view::Seen,
    first: i64,
) -> i64 {
    let hp = i64::from(target.hp.max(1));
    if !target.kind.building()
        || first >= hp
        || !crate::sim::production::player_repair_type_admits(
            sim.entities(),
            sim.interner(),
            rules,
            target.id,
        )
    {
        return hp;
    }
    let Some(ty) = sim.interner().object_type(target.type_id, rules) else {
        return hp;
    };
    let interval =
        crate::sim::combat::veterancy::self_heal_interval_frames(rules.general.repair_rate_minutes);
    let budget = crate::sim::credit_income::available_money(sim.houses(), target.owner);
    let cost = crate::sim::production::repair_step_cost(rules, ty);
    hp + repair_allowance(rules.general.repair_step, interval, budget, cost)
}

fn repair_allowance(step: i32, interval: i32, budget: i32, cost: i32) -> i64 {
    // Allow two commander decisions for the tail of a wave to arrive.
    if step <= 0 || interval <= 0 {
        return 0;
    }
    let ticks = (60_i64 + i64::from(interval) - 1) / i64::from(interval);
    let paid = if cost > 0 {
        i64::from(budget.max(0) / cost)
    } else {
        ticks
    };
    i64::from(step) * ticks.min(paid)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn reserve_only_affordable_repairs_between_impacts() {
    assert_eq!(repair_allowance(8, 15, 1000, 10), 32);
    assert_eq!(repair_allowance(8, 15, 19, 10), 8);
    assert_eq!(repair_allowance(8, 15, 0, 10), 0);
    assert_eq!(repair_allowance(8, 0, 1000, 10), 0);
}

fn full_airfields(airfields: i32, docks: i32, aircraft: usize) -> bool {
    (1..3).contains(&airfields) && docks > 0 && aircraft >= docks as usize
}

/// Find the least expensive gun that can answer the current raid. Check the
/// actual grid after choosing between a gun and an extra airfield.
fn choose_cannon<'a>(
    rules: &'a RuleSet,
    buildable: impl Fn(&ObjectType) -> bool,
    survey: impl FnOnce() -> crate::sim::ai_tower_caps::Towers,
) -> Option<&'a ObjectType> {
    let mut guns = rules.all_objects().filter(|ty| {
        crate::sim::ai_tower_caps::siege_cannon(rules, ty) && buildable(ty)
    });
    let first = guns.next()?;
    let mut caps = survey();
    caps.spare_power = i64::from(i32::MAX);
    std::iter::once(first)
        .chain(guns)
        .filter(|ty| caps.allows(rules, ty))
        .min_by_key(|ty| (ty.cost, ty.base_plan_type_index))
}

#[allow(
    clippy::too_many_arguments,
    reason = "use the current production survey and legal roster"
)]
pub(super) fn expansion(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    state: &CommanderState,
    profiles: &model::Profiles,
    factories: &production::Factories,
    roster: &PlayerBuildRoster<'_>,
    losses: bool,
    need_strike: bool,
    power: impl Fn() -> Option<i32>,
) -> Option<i32> {
    let owner = view.owner;
    let h = sim.houses().get(&owner)?;
    let cannon = choose_cannon(
        rules,
        |ty| roster.can_build(sim, rules, ty) && !site_failed(h, ty.base_plan_type_index),
        || crate::sim::ai_tower_caps::Towers::with_commander(
            sim.entities(),
            sim.interner(),
            sim.houses(),
            rules,
            owner,
            sim.session().binary_frame(),
            Some(state),
        ),
    );
    let airfield = || {
        if losses { return None; }
        let count = view.own.iter().filter(|u|
            profiles.get(u.type_id).is_some_and(|p| p.airport_bound)).count();
        if !full_airfields(factories.airfields, factories.docks, count) {
            return None;
        }
        profiles
            .airfield_plan_indices()
            .iter()
            .filter_map(|&idx| rules.building_type_at(idx))
            .find(|b| !b.naval && b.helipad && b.number_of_docks > 0 && !site_failed(h, b.base_plan_type_index) && roster.can_build(sim, rules, b))
    };
    let building = if need_strike {
        airfield().or(cannon)?
    } else {
        cannon.or_else(airfield)?
    };
    let idx = building.base_plan_type_index;
    if site_failed(h, idx) || !roster.can_build(sim, rules, building) {
        return None;
    }
    let grid = sim.power_states().get(&owner)?;
    if grid.has_drained_power_source() || grid.blackout_remaining(sim.session().binary_frame()) > 0
    {
        return None;
    }
    let (out, used) = grid.effective_totals();
    if i64::from(out) - i64::from(used) + i64::from(building.power) < 100 {
        return power();
    }
    Some(idx)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn national_rosters_and_full_airfields() {
    assert!(!full_airfields(1, 4, 3));
    assert!(full_airfields(1, 4, 4));
    assert!(full_airfields(2, 8, 8));
    assert!(!full_airfields(3, 12, 12));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn retail_specialists_follow_their_weapon_and_build_mask() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &data.rules;
    for id in ["TNKD", "TERROR", "BEAG", "MTNK", "GTGCAN"] {
        let mut ty = rules.object(id).unwrap().clone();
        ty.id = "REPLACEMENT".into();
        let p = model::Profile::of(&ty, rules);
        assert_eq!(
            skip(rules, &ty, &p),
            matches!(id, "TNKD" | "TERROR"),
            "{id}"
        );
        assert_eq!(strike_jet(&ty, &p), id == "BEAG", "{id}");
        assert_eq!(
            crate::sim::ai_tower_caps::siege_cannon(rules, &ty),
            id == "GTGCAN",
            "{id}"
        );
        ty.required_houses.clear();
        assert!(!skip(rules, &ty, &p));
        assert_eq!(strike_jet(&ty, &p), id == "BEAG");
        ty.spawned = true;
        assert!(!strike_jet(&ty, &p));
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_cheaper_short_gun_does_not_hide_the_one_that_can_reply() {
    use crate::sim::ai_tower_caps::{POWERED_MOST, Towers};
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=French\n[BuildingTypes]\n0=SHORT\n1=LONG\n\
         [SHORT]\nCost=1500\nPower=-100\nRequiredHouses=French\nIsBaseDefense=yes\nPrimary=NearGun\n\
         [LONG]\nCost=2000\nPower=-100\nRequiredHouses=French\nIsBaseDefense=yes\nPrimary=FarGun\n\
         [NearGun]\nDamage=100\nRange=10\nProjectile=Cannon\nWarhead=AP\n\
         [FarGun]\nDamage=100\nRange=15\nProjectile=Cannon\nWarhead=AP\n\
         [Cannon]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let pick = |range, count| {
        choose_cannon(&rules, |_| true, || Towers {
            siege_reserve: true,
            incoming_range: range,
            powered: count,
            ..Towers::default()
        }).map(|gun| gun.id.as_str())
    };
    assert_eq!(pick(0, 0), Some("SHORT"));
    assert_eq!(pick(12, 0), Some("LONG"));
    assert_eq!(pick(16, 0), None);
    assert_eq!(pick(12, POWERED_MOST), None);
}
