//! An optional opening. Ordinary tech progression can still buy either
//! launcher once the economy is established.
use super::*;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::commander_state::Plan;

// Use one stable preference per sender. Its partners must reach the same
// decision, including when their construction yards deploy on different ticks.
// This does not consume simulation RNG or depend on the order of rules IDs.
fn prefers_race(seed: u64, seat: usize, paired: bool, spare: i64, price: i64) -> bool {
    let minimum = price * MIN_GUNS as i64;
    if spare < minimum {
        return false;
    }
    let full = spare >= price * 9;
    let weight = match (paired, full) {
        (true, true) => 3,
        (true, false) | (false, true) => 2,
        (false, false) => 1,
    };
    let draw = seed
        .wrapping_add(seat as u64)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    draw >> 62 < weight
}

pub(super) fn race(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    owner: InternedId,
    roster: &PlayerBuildRoster<'_>,
    weapon: &ObjectType,
    paired: bool,
    own: bool,
) -> Option<i32> {
    let house = sim.houses().get(&owner)?;
    let masks =
        CountryBuildMasks::for_country(rules, sim.interner().resolve(house.house_type_id()));
    let allowed = |ty: &ObjectType| candidate_allowed(ty, masks, house.side_index(), true, rules);
    if !roster.permitted_in_match(sim, rules, weapon) {
        return None;
    }
    let cost = |ty: &ObjectType| sim.cost_of(owner, ty, rules).max(0);
    let price = profiles
        .production_candidates(UnitChoiceKind::Unit)
        .iter()
        .filter_map(|&(index, _, slot)| {
            let p = profiles.profile_at(slot);
            if !p.chrono_striker {
                return None;
            }
            let ty = rules.type_array_at(ObjectCategory::Vehicle, index as i32)?;
            // The ally may still be finishing its first factory. The
            // actual sender must have a compatible producer.
            (allowed(ty)
                && !crate::sim::vera_commander::national::skip(rules, ty, p)
                && if own {
                    roster.prerequisites_can_unlock(sim, rules, ty)
                } else {
                    roster.permitted_in_match(sim, rules, ty)
                })
            .then(|| cost(ty).max(1))
        })
        .min()?;
    let item = |list: &[String]| {
        list.iter()
            .filter_map(|id| rules.object(id))
            .find(|ty| allowed(ty))
            .map_or(0, |ty| i64::from(cost(ty)))
    };
    let setup = item(&rules.build_power_types) * 3
        + item(&rules.build_barracks_types)
        + item(&rules.build_refinery_types)
        + item(&rules.build_weapons_types)
        + item(&rules.build_radar_types)
        + item(&rules.build_tech_types)
        + i64::from(cost(weapon));
    let seat = sim.houses().order().iter().position(|&id| id == owner)?;
    let spare = i64::from(sim.session().game_options().starting_credits) - setup - 5000;
    prefers_race(sim.session().seed(), seat, paired, spare, i64::from(price)).then_some(price)
}

// An independent factory may use the surplus. Do not cancel existing
// orders or suppress priority requests such as an urgent air defense.
pub(in crate::sim::vera_commander) fn optional_orders(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    plan: &mut Plan,
    money: i32,
    reserve: i32,
) {
    if reserve <= plan.reserve {
        return;
    }
    let mut surplus = money.saturating_sub(reserve);
    for (slot, list, category) in [
        (0, &mut plan.unit, ObjectCategory::Vehicle),
        (2, &mut plan.infantry, ObjectCategory::Infantry),
        (3, &mut plan.aircraft, ObjectCategory::Aircraft),
        (1, &mut plan.naval, ObjectCategory::Vehicle),
    ] {
        if list.is_empty() || plan.lead[slot] != 0 {
            continue;
        }
        let cost = |index: i32| {
            rules
                .type_array_at(category, index)
                .map_or(i32::MAX, |ty| sim.cost_of(owner, ty, rules).max(0))
        };
        let near = usize::from(plan.near[slot]);
        let mut kept = 0;
        let mut seen = 0;
        list.retain(|&idx| {
            let accept = cost(idx) <= surplus;
            kept += usize::from(accept && seen < near);
            seen += 1;
            accept
        });
        plan.near[slot] = kept as u8;
        let most = list
            .iter()
            .take(kept.max(1))
            .map(|&idx| cost(idx))
            .max()
            .unwrap_or(0);
        surplus = surplus.saturating_sub(most);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn race_is_optional_stable_and_priced_from_the_roster() {
    let picks = |paired, spare, price| {
        (0..64)
            .filter(|&seed| prefers_race(seed, 0, paired, spare, price))
            .count()
    };
    assert_eq!(picks(true, 4799, 1200), 0);
    assert_eq!(picks(true, 4800, 1500), 0);
    let tight = picks(true, 4800, 1200);
    let rich = picks(true, 10800, 1200);
    assert!(0 < tight && tight < rich && rich < 64);
    assert!(picks(false, 10800, 1200) < rich);
}
