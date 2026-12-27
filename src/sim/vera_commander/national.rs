use super::*;
use crate::sim::commander_bridge::PlayerBuildRoster;
pub(super) fn country(sim: &Simulation, owner: InternedId) -> &str {
    sim.houses().get(&owner).map_or("", |h| {
        sim.interner()
            .resolve(h.country().unwrap_or_else(|| h.house_type_id()))
    })
}
pub(super) fn skip(country: &str, id: &str) -> bool {
    (country.eq_ignore_ascii_case("Germans") && id.eq_ignore_ascii_case("TNKD"))
        || (country.eq_ignore_ascii_case("Confederation") && id.eq_ignore_ascii_case("TERROR"))
}

fn full_airfields(airfields: i32, docks: i32, eagles: usize) -> bool {
    (1..3).contains(&airfields) && docks > 0 && eagles >= docks as usize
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
    let side = country(sim, owner);
    let french = side.eq_ignore_ascii_case("French");
    let building = if french {
        let gun = rules.object("GTGCAN")?;
        let mut caps = crate::sim::ai_tower_caps::Towers::with_commander(
            sim.entities(),
            sim.interner(),
            sim.houses(),
            rules,
            owner,
            sim.session().binary_frame(),
            Some(state),
        );
        // Evaluate room and range separately from the actual grid below.
        caps.spare_power = i64::from(i32::MAX);
        if !caps.allows(rules, gun) {
            return None;
        }
        gun
    } else if side.eq_ignore_ascii_case("Alliance") && !losses {
        let count = view
            .own
            .iter()
            .filter(|u| profiles.get(u.type_id).is_some_and(|p| p.airport_bound))
            .count();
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
    assert!(skip("Germans", "TNKD") && skip("Confederation", "TERROR"));
    assert!(!skip("Germans", "MTNK") && !skip("Russians", "TERROR"));
    assert!(!full_airfields(1, 4, 3));
    assert!(full_airfields(1, 4, 4));
    assert!(full_airfields(2, 8, 8));
    assert!(!full_airfields(3, 12, 12));
}
