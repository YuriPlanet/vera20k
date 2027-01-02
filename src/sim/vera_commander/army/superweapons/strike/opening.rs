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

// The first order can itself exhaust the build limit. The partner
// should keep preparing as soon as that order is in either queue.
pub(super) fn committed(sim: &Simulation, owner: InternedId, weapon: &ObjectType) -> bool {
    sim.houses().get(&owner).is_some_and(|house| {
        sim.interner().get(&weapon.id).is_some_and(|id| {
            crate::sim::commander_bridge::owns_or_ordered(house, sim.production(), weapon, id)
        })
    })
}

// A paid building waiting for placement still owns the next slot. Once
// placed, the same slot is accounted for by the active count instead.
fn remainder(required: i32, online: i32, balance: Option<i32>, price: i32) -> i32 {
    let missing = required.saturating_sub(online);
    if missing <= 0 {
        return 0;
    }
    balance
        .unwrap_or(price)
        .max(0)
        .saturating_add(price.saturating_mul(missing - 1))
}

const OPENING_PLANTS: i32 = 3;

// Estimate the same unpaid bill for the sender and for its partner.
// Recheck the remaining balance, even while the building is in production.
pub(super) fn reserve(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    launcher: &ObjectType,
    payload: i32,
) -> i32 {
    let Some(house) = sim.houses().get(&owner) else {
        return i32::MAX;
    };
    let masks =
        CountryBuildMasks::for_country(rules, sim.interner().resolve(house.house_type_id()));
    let owing = |list: &[String], required| {
        let has = |id| list.iter().any(|name| sim.interner().get(name) == Some(id));
        let online = list
            .iter()
            .filter_map(|name| sim.interner().get(name))
            .map(|id| house.tracking().active_count(EntityCategory::Structure, id))
            .fold(0i32, i32::saturating_add);
        let balance = sim
            .production()
            .factories()
            .holders_insertion_ordered()
            .filter(|(_, f)| f.owner() == owner && f.object().is_some_and(|o| has(o.type_id)))
            .map(|(_, f)| f.balance())
            .min();
        let price = list
            .iter()
            .filter_map(|name| rules.object(name))
            .find(|ty| candidate_allowed(ty, masks, house.side_index(), true, rules))
            .map_or(0, |ty| sim.cost_of(owner, ty, rules).max(0));
        (remainder(required, online, balance, price), price)
    };
    // The opening already budgets for power. Only the part of the
    // allowance beyond those extra plants is a standing cash cushion.
    let launcher = sim.cost_of(owner, launcher, rules).max(1);
    let (power, plant) = owing(&rules.build_power_types, OPENING_PLANTS);
    let cushion = launcher
        .saturating_sub(plant.saturating_mul(OPENING_PLANTS - 1))
        .max(0);
    launcher
        .saturating_add(cushion)
        .saturating_add(power)
        .saturating_add(owing(&rules.build_radar_types, 1).0)
        .saturating_add(owing(&rules.build_tech_types, 1).0)
        .saturating_add(payload)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn building_installments_do_not_raise_the_cash_threshold() {
    let price = 2000;
    for paid in [0, 500, 1750, 2000] {
        assert_eq!(price, paid + remainder(1, 0, Some(price - paid), price));
    }
    assert_eq!(remainder(1, 1, None, price), 0);
    assert_eq!(remainder(1, 0, None, price), price);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn extra_power_payments_reduce_the_unpaid_opening_cost() {
    let cost = 800;
    for (placed, paid) in [
        (1, 0),
        (1, 320),
        (1, 800),
        (2, 0),
        (2, 700),
        (2, 800),
        (3, 0),
    ] {
        let left = remainder(OPENING_PLANTS, placed, Some(cost - paid), cost);
        assert_eq!(left + paid + placed * cost, OPENING_PLANTS * cost);
    }
    assert_eq!(remainder(OPENING_PLANTS, 2, None, cost), cost);
    assert_eq!(remainder(OPENING_PLANTS, 4, None, cost), 0);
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
    let setup = item(&rules.build_power_types) * i64::from(OPENING_PLANTS)
        + item(&rules.build_barracks_types)
        + item(&rules.build_refinery_types)
        + item(&rules.build_weapons_types)
        + item(&rules.build_radar_types)
        + item(&rules.build_tech_types)
        + i64::from(cost(weapon));
    let seat = sim.houses().order().iter().position(|&id| id == owner)?;
    let spare = i64::from(sim.session().game_options().starting_credits) - setup - 5000;
    if !prefers_race(sim.session().seed(), seat, paired, spare, i64::from(price)) {
        return None;
    }
    let bill = reserve(
        sim,
        rules,
        owner,
        weapon,
        price.saturating_mul(MIN_GUNS as i32),
    );
    (crate::sim::credit_income::available_money(sim.houses(), owner) >= bill).then_some(bill)
}

// After the launcher starts, its purchase no longer appears in the
// opening choice. Protect the outstanding installments and the minimum
// viable payload, leaving positions five to nine discretionary.
pub(in crate::sim::vera_commander) fn payload_cost(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    gun: InternedId,
) -> i32 {
    let Some(ty) = sim.interner().object_type(gun, rules) else {
        return 0;
    };
    let home = |u: &Own| {
        !u.docked
            && !u.deployed
            && distance_sq(u.cell, view.base_center) <= 32 * 32
            && profiles.get(u.type_id).is_some_and(|p| p.chrono_striker)
    };
    let count = view.army().filter(|u| home(u)).take(MIN_GUNS).count();
    if count == MIN_GUNS {
        return 0;
    }
    let price = sim.cost_of(view.owner, ty, rules).max(1);
    let paid = paid_toward_guns(sim, view.owner, gun, price, MIN_GUNS - count, |id| {
        view.unit(id).is_some_and(home)
    });
    let due = price
        .saturating_mul((MIN_GUNS - count) as i32)
        .saturating_sub(paid);
    sim.production()
        .factories()
        .holders_insertion_ordered()
        .filter(|(_, f)| f.owner() == view.owner && f.object().is_some_and(|o| o.type_id != gun))
        .fold(due, |bill, (_, f)| bill.saturating_add(f.balance().max(0)))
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
    gun: Option<InternedId>,
) {
    // Already budgeted vehicles and essential requests keep their places.
    // Account for each priority line before allocating cash to optional ones.
    let mut surplus = money.saturating_sub(reserve.max(plan.reserve));
    let covered = |slot: usize, index: i32| {
        slot == 0
            && gun.is_some()
            && rules
                .type_array_at(ObjectCategory::Vehicle, index)
                .and_then(|ty| sim.interner().get(&ty.id))
                == gun
    };
    for (slot, category) in [
        ObjectCategory::Vehicle,
        ObjectCategory::Vehicle,
        ObjectCategory::Infantry,
        ObjectCategory::Aircraft,
    ]
    .into_iter()
    .enumerate()
    {
        if plan.lead[slot] > 0
            && let Some(&index) = plan.choices_for_slot(slot).first()
            && !covered(slot, index)
            && let Some(ty) = rules.type_array_at(category, index)
        {
            surplus = surplus.saturating_sub(sim.cost_of(owner, ty, rules).max(0));
        }
    }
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
            let accept = covered(slot, idx) || cost(idx) <= surplus;
            kept += usize::from(accept && seen < near);
            seen += 1;
            accept
        });
        plan.near[slot] = kept as u8;
        let most = list
            .iter()
            .take(kept.max(1))
            .map(|&idx| if covered(slot, idx) { 0 } else { cost(idx) })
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

#[cfg(all(test, tests_sim_commander))]
#[test]
fn surplus_can_fund_independent_lines_without_blocking_priority_orders() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=Armor\n1=Ship\n\
         [Armor]\nStrength=400\nCost=800\nSpeed=6\n\
         [Ship]\nStrength=500\nNaval=yes\nCost=1000\nSpeed=4\n\
         [InfantryTypes]\n0=Scout\n[Scout]\nStrength=100\nCost=200\nSpeed=4\n\
         [AircraftTypes]\n0=Jet\n[Jet]\nStrength=150\nCost=1200\nSpeed=8\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 6, 96);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    let base = Plan {
        unit: vec![0],
        infantry: vec![0],
        naval: vec![1],
        aircraft: vec![0],
        near: [1; 4],
        ..Plan::default()
    };
    let mut rich = base.clone();
    optional_orders(&sim, &rules, owner, &mut rich, 20000, 10000, None);
    assert_eq!(rich, base);
    let mut tight = base.clone();
    optional_orders(&sim, &rules, owner, &mut tight, 11000, 10000, None);
    assert_eq!(tight.infantry, base.infantry);
    assert_eq!(tight.unit, base.unit);
    assert_eq!(tight.near, [1, 0, 1, 0]);
    assert!(tight.naval.is_empty() && tight.aircraft.is_empty());
    let mut protected = base.clone();
    let gun = sim.interner().get("Armor").unwrap();
    optional_orders(&sim, &rules, owner, &mut protected, 5500, 10000, Some(gun));
    assert_eq!(protected.unit, base.unit);
    assert!(protected.infantry.is_empty());
    let mut priority = base.clone();
    priority.lead[1] = 1;
    optional_orders(&sim, &rules, owner, &mut priority, 11000, 10000, None);
    assert!(priority.unit.is_empty() && priority.infantry.is_empty());
    assert_eq!(priority.naval, base.naval);
    let mut recovery = base.clone();
    recovery.reserve = 11500;
    optional_orders(&sim, &rules, owner, &mut recovery, 12000, 10000, None);
    assert_eq!(recovery.infantry, base.infantry);
    assert!(recovery.unit.is_empty() && recovery.aircraft.is_empty() && recovery.naval.is_empty());
    let mut emergency = base;
    emergency.lead[1] = 1;
    optional_orders(&sim, &rules, owner, &mut emergency, 5500, 10000, None);
    assert_eq!(emergency.naval, vec![1]);
    assert!(emergency.infantry.is_empty() && emergency.unit.is_empty());
}
