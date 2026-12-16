//! Finance a final attack one sale at a time. Use the same payable unit
//! choices and refunds as the game, and re-evaluate after each sale.

use super::super::production;
use super::*;
use crate::rules::object_type::{FactoryType, ObjectCategory};
use crate::rules::prerequisite::Prerequisite;
use crate::sim::commander_bridge::sustains_base;
use crate::sim::commander_state::{Plan, Strategy};
use crate::sim::production::{PRODUCTION_STEPS, can_sell_building, techno_refund};
use crate::sim::world::cost_of;

#[derive(Default, Debug)]
struct Asset {
    id: u64,
    refund: i64,
    hp: i64,
    counts: bool,
    sellable: bool,
    yard: bool,
    factory: bool,
    busy: bool,
    income: bool,
    essential: bool,
    covering: bool,
    defense: bool,
}

#[derive(Default)]
struct Budget {
    money: i64,
    owed: i64,
    cheapest: Option<i64>,
    queues: usize,
    producing: bool,
    income: bool,
    short_game: bool,
    fighting: bool,
    stalled: bool,
}

impl Budget {
    /// Count work completed as well as units delivered. A slow queue still
    /// makes progress, but a finished unit can wait forever for a clear exit.
    fn observe_production(
        &mut self,
        strategy: &mut Strategy,
        frame: u32,
        built: u32,
        progress: u32,
        selling: bool,
    ) -> u32 {
        let output = built
            .wrapping_mul(u32::from(PRODUCTION_STEPS) + 1)
            .wrapping_add(progress);
        if strategy.output != output || selling {
            strategy.output = output;
            strategy.idle_since = None;
        }
        let idle = frame.saturating_sub(*strategy.idle_since.get_or_insert(frame));
        self.stalled = idle > 1800;
        idle
    }

    fn choose<'a>(&self, sites: &'a [Asset]) -> Option<&'a Asset> {
        let cash = self.money - self.owed;
        // A replacement in production counts even when the factory is
        // temporarily unavailable to the build menu.
        let working = !self.stalled && (self.cheapest.is_some() || self.producing);
        let next = self.cheapest.unwrap_or(0);
        let short = cash < next;
        let runway = cash - next.saturating_mul(self.queues.max(1) as i64);
        let last = sites.iter().filter(|s| s.counts).count() <= 1;
        let can_finish = working && (!short || self.income || (self.producing && cash >= 0));
        let protect_last = self.short_game && last && (self.fighting || can_finish);
        let candidates = sites
            .iter()
            .filter(|s| s.sellable && !(s.counts && protect_last));
        if let Some(yard) = candidates.clone().find(|s| s.yard) {
            return Some(yard);
        }
        let support = candidates.clone().filter(|s| !s.factory);
        // Keep useful income, necessary tech, and the power to sustain
        // production. Uncovered defenses can be converted immediately.
        let sale = support
            .filter(|s| {
                !working
                    || (!s.income
                        && ((!s.essential && !s.covering && s.defense)
                            || (runway < 0 && !s.essential && !s.covering)
                            || (short && !self.income)))
            })
            .max_by_key(|s| {
                // Compare immediate proceeds with what remains of the site's
                // useful life. A damaged or unprotected site is easier to give up.
                let keep = s.hp * (1 + 4 * i64::from(s.covering) + 10 * i64::from(s.essential));
                let need = (next - cash).max(0);
                let fills_gap = s.refund.min(need);
                (
                    (s.refund + 2 * fills_gap) * 100 / (100 + keep),
                    std::cmp::Reverse(s.id),
                )
            });
        if sale.is_some() {
            return sale;
        }
        if can_finish {
            return None;
        }
        // Never sell the last productive queue while it can finish a unit.
        // Another factory can be traded for the remaining balance.
        candidates
            .filter(|s| s.factory)
            .min_by_key(|s| (s.busy, s.essential, s.hp, s.id))
    }
}

fn requires(rules: &RuleSet, entry: Prerequisite, building: i32) -> bool {
    let own = Prerequisite::Building(building);
    if rules.ares_form()
        && let Some(group) = rules.ares_prerequisite_group(entry)
    {
        return group.members().contains(&own);
    }
    entry == own
        || matches!(entry, Prerequisite::Group(g) if rules.prerequisite_list(g).contains(&own))
}

/// The same unit evaluator as in open play, without construction reserves,
/// scouting, transport, replacement MCV or infantry quotas.
pub(super) fn final_plan(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
) -> Plan {
    let planned = production::planning_enemy(view, memory, profiles, tuning, sim);
    let situation = production::Situation {
        approach: Approach::LastStand,
        enemy: planned.whole,
        enemy_units: planned.units,
        enemy_air: planned.air,
        enemy_static: planned.statics,
        enemy_vehicles: planned.vehicles,
        land_reach: state.land_reach.unwrap_or(true),
        naval_reach: state.naval_reach.unwrap_or(false),
        balance: tuning.balance_fronts,
        ..Default::default()
    };
    let factories = production::Factories::of(view, profiles, rules, sim);
    let (mut plan, _) =
        production::plan(sim, rules, view, profiles, &factories, &situation, tuning);
    plan.near = [0; 4];
    plan
}

#[allow(clippy::too_many_arguments, reason = "one commander think")]
pub(super) fn fund(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    plan: &mut Plan,
    strategy: &mut Strategy,
    fighting: bool,
    orders: &mut Orders<'_>,
    log: &mut Vec<String>,
) {
    let Some(house) = sim.houses().get(&view.owner) else {
        return;
    };
    let mut budget = Budget {
        money: i64::from(house.economy().available_money()),
        income: strategy::income_active(view, sim, rules, profiles, strategy),
        short_game: sim.session().game_options().short_game,
        fighting,
        ..Default::default()
    };
    let mut busy = [false; 4];
    let mut progress = 0_u32;
    let mut cancel = Vec::new();
    for f in sim.production().factories().iter_insertion_ordered() {
        if f.owner() != view.owner {
            continue;
        }
        let Some(pending) = f.object() else { continue };
        let Some(p) = profiles.get(pending.type_id) else {
            continue;
        };
        if !p.kind.fights() || p.spy {
            cancel.push(Command::CancelProductionByType {
                type_id: pending.type_id,
                all: true,
            });
            continue;
        }
        budget.owed += i64::from(f.balance().max(0));
        budget.producing = true;
        progress = progress.saturating_add(u32::from(f.progress()));
        let category = sim
            .interner()
            .object_type(pending.type_id, rules)
            .map(|t| t.category);
        busy[match category {
            Some(ObjectCategory::Aircraft) => 3,
            Some(ObjectCategory::Infantry) => 2,
            _ => usize::from(p.naval),
        }] = true;
    }
    if !cancel.is_empty() {
        orders.push(cancel);
    }
    let mut requirements = Vec::new();
    let mut useful = busy;
    let mut uncommitted = budget.money - budget.owed;
    for (slot, category) in [
        ObjectCategory::Vehicle,
        ObjectCategory::Vehicle,
        ObjectCategory::Infantry,
        ObjectCategory::Aircraft,
    ]
    .into_iter()
    .enumerate()
    {
        let mut purchase = None;
        for &idx in plan.choices_for_slot(slot) {
            let Some(t) = rules.type_array_at(category, idx) else {
                continue;
            };
            let cost =
                i64::from(cost_of(sim.interner(), sim.houses(), view.owner, t, rules).max(0));
            budget.cheapest = Some(budget.cheapest.map_or(cost, |old| old.min(cost)));
            if purchase.is_none() && cost <= uncommitted {
                purchase = Some((idx, cost));
            }
            requirements.extend(t.prerequisite.iter().copied());
            useful[slot] = true;
        }
        // The normal chooser checks each category against the same wallet.
        // Without income two simultaneous starts could strand both orders.
        if !budget.income && !busy[slot] {
            let choices = match slot {
                0 => &mut plan.unit,
                1 => &mut plan.naval,
                2 => &mut plan.infantry,
                _ => &mut plan.aircraft,
            };
            choices.clear();
            if let Some((idx, cost)) = purchase {
                choices.push(idx);
                uncommitted -= cost;
            }
        }
    }
    budget.queues = useful.iter().filter(|&&v| v).count();
    let selling = view
        .own
        .iter()
        .any(|u| u.mission == Some(MissionType::Selling));
    let idle = budget.observe_production(
        strategy,
        view.frame,
        house.stats().built(),
        progress,
        selling,
    );
    if selling {
        return;
    }
    let power = view
        .own
        .iter()
        .filter_map(|u| profiles.get(u.type_id))
        .map(|p| i64::from(p.power))
        .sum::<i64>();
    let mut sites = Vec::new();
    for unit in &view.own {
        if unit.category != crate::map::entities::EntityCategory::Structure {
            continue;
        }
        let Some(p) = profiles.get(unit.type_id) else {
            continue;
        };
        let Some(ty) = sim.interner().object_type(unit.type_id, rules) else {
            continue;
        };
        let slot = match p.factory {
            Some(FactoryType::InfantryType) => Some(2),
            Some(FactoryType::UnitType) => Some(usize::from(p.naval_factory)),
            Some(FactoryType::AircraftType) => Some(3),
            _ => None,
        };
        let defense = unit.kind == Kind::Defense;
        let income = budget.income && (ty.produce_cash_amount > 0 || p.refinery || ty.ore_purifier);
        let covering = defense
            && view.seen.iter().any(|enemy| {
                enemy.kind.fights()
                    && distance_sq(unit.cell, enemy.cell) <= (p.range.clamp(1, 24) + 5).pow(2)
            });
        let essential = slot.is_some_and(|i| useful[i])
            || (p.power > 0 && power < i64::from(p.power))
            || requirements
                .iter()
                .any(|&r| requires(rules, r, ty.base_plan_type_index));
        sites.push(Asset {
            id: unit.id,
            hp: i64::from(unit.hp.max(0)) * 100 / i64::from(p.hp.max(1)),
            refund: i64::from(
                techno_refund(
                    sim.entities(),
                    sim.interner(),
                    sim.session(),
                    sim.houses(),
                    rules,
                    unit.id,
                )
                .unwrap_or(0)
                .max(0),
            ),
            sellable: can_sell_building(sim, rules, unit.id),
            counts: sustains_base(sim, rules, unit.id),
            yard: ty.construction_yard,
            factory: slot.is_some(),
            busy: slot.is_some_and(|i| busy[i]),
            income,
            essential,
            defense,
            covering,
        });
    }
    if let Some(sale) = budget.choose(&sites) {
        if orders.held(sale.id) && idle < 180 {
            return;
        }
        if sale.factory && idle < 180 && !budget.producing && budget.cheapest.is_none() {
            return;
        }
        log.push(format!(
            "last stand: selling {} ({}) for {}, credits {}, owed {}, queues {}, income {}",
            sale.id,
            view.own
                .iter()
                .find(|u| u.id == sale.id)
                .map_or("?", |u| sim.interner().resolve(u.type_id)),
            sale.refund,
            budget.money,
            budget.owed,
            budget.queues,
            budget.income
        ));
        strategy.expecting_refund = true;
        orders.push(vec![Command::SellBuilding { entity_id: sale.id }]);
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;

    fn site(id: u64) -> Asset {
        Asset {
            id,
            hp: 100,
            sellable: true,
            counts: true,
            refund: 500,
            ..Default::default()
        }
    }

    #[test]
    fn next_gen_pays_for_reinforcements_in_stages() {
        let sites = [
            Asset {
                yard: true,
                ..site(1)
            },
            Asset {
                defense: true,
                ..site(2)
            },
            Asset {
                essential: true,
                ..site(3)
            },
            Asset {
                income: true,
                ..site(4)
            },
            Asset {
                factory: true,
                essential: true,
                busy: true,
                ..site(5)
            },
        ];
        let mut b = Budget {
            money: 1500,
            cheapest: Some(200),
            income: true,
            producing: true,
            owed: 400,
            ..Default::default()
        };
        let pick = |b: &Budget, start| b.choose(&sites[start..]).map(|s| s.id);
        assert_eq!(pick(&b, 0), Some(1));
        assert_eq!(pick(&b, 1), Some(2));
        assert_eq!(pick(&b, 2), None);
        b.money = 50;
        assert_eq!(pick(&b, 2), None);
        b.income = false;
        assert_eq!(pick(&b, 2), Some(3));
        b.money = 550;
        assert_eq!(pick(&b, 4), None);
        b.producing = false;
        b.owed = 0;
        b.money = 150;
        assert_eq!(pick(&b, 4), Some(5));
        b.short_game = true;
        b.fighting = true;
        assert_eq!(pick(&b, 4), None);
        b.fighting = false;
        assert_eq!(pick(&b, 4), Some(5));
    }

    #[test]
    fn next_gen_waits_for_slow_production_but_releases_a_blocked_exit() {
        let mut budget = Budget {
            producing: true,
            fighting: true,
            ..Default::default()
        };
        let mut strategy = Strategy::default();
        let sites = [Asset {
            factory: true,
            busy: true,
            ..site(2)
        }];
        let complete = u32::from(PRODUCTION_STEPS);
        // Much longer than the stall window overall, with ongoing work.
        for (frame, progress) in [(0, 0), (1500, 1), (3000, 2), (4500, complete)] {
            budget.observe_production(&mut strategy, frame, 3, progress, false);
            assert!(budget.choose(&sites).is_none());
        }
        // A paid unit stuck in TryLater makes no further progress.
        budget.observe_production(&mut strategy, 6300, 3, complete, false);
        assert!(budget.choose(&sites).is_none());
        budget.observe_production(&mut strategy, 6330, 3, complete, false);
        assert_eq!(budget.choose(&sites).unwrap().id, 2);
        budget.short_game = true;
        assert!(budget.choose(&sites).is_none());
        budget.observe_production(&mut strategy, 6360, 4, 0, false);
        assert!(!budget.stalled);
    }

    #[test]
    fn next_gen_does_not_spend_its_last_factory_or_sell_an_illegal_site() {
        let sites = [
            Asset {
                factory: true,
                busy: true,
                ..site(2)
            },
            Asset {
                factory: true,
                essential: true,
                ..site(3)
            },
            Asset {
                yard: true,
                sellable: false,
                ..site(4)
            },
        ];
        let mut b = Budget {
            money: 100,
            owed: 200,
            producing: true,
            ..Default::default()
        };
        assert_eq!(b.choose(&sites).unwrap().id, 3);
        b.money = 200;
        assert!(b.choose(&sites).is_none());
        let anchor = [
            Asset {
                counts: false,
                sellable: false,
                ..site(4)
            },
            Asset {
                yard: true,
                ..site(5)
            },
        ];
        b.short_game = true;
        assert!(b.choose(&anchor).is_none());
    }
}
