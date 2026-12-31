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
    let building = if let Some(gun) = cannon {
        gun
    } else if !losses {
        let count=view.own.iter().filter(|u| profiles.get(u.type_id)
            .zip(sim.interner().object_type(u.type_id,rules))
            .is_some_and(|(p,ty)|strike_jet(ty,p))).count();
        if !full_airfields(factories.airfields, factories.docks, count) {
            return None;
        }
        profiles
            .airfield_plan_indices()
            .iter()
            .filter_map(|&idx| rules.building_type_at(idx))
            .find(|b| !b.naval && roster.can_build(sim, rules, b))?
    } else {
        return None;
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
