//! Shared field and production priorities. Only the owner's ledger, live
//! local threats and its own sightings can change the plan.

use super::*;
use crate::rules::object_type::FactoryType;
use crate::sim::commander_state::Strategy;

const REASSESS: u32 = 600;
const CONFIRM_LOSS: u32 = 180;

/// A bounded score. Another 1000 credits matters far more to the last
/// squad than to a commander with two armies and an intact base.
fn share(value: i64, opposition: i64) -> i64 {
    let v = value.clamp(0, 1_000_000_000);
    100 * v / (v + opposition.clamp(1, 1_000_000_000))
}

#[derive(Default)]
struct Recovery {
    losses: u32,
    recent_loss: bool,
    money: i64,
    yards: i64,
    factories: i64,
    income: bool,
    replacement: bool,
    producers: i64,
}

impl Recovery {
    fn exhausted(&self, force: i64, danger: i64, enemy: i64) -> bool {
        if self.losses == 0 || self.replacement {
            return false;
        }
        let can_build = self.yards > 0 || self.factories > 0;
        let funded = self.income || self.money >= 1500;
        // Count only the reinforcements likely to get out under fire.
        // Extra queues have diminishing returns, particularly without cash.
        let capacity = share(self.producers, 2) * 40;
        let ready = capacity.min(self.money + i64::from(self.income) * 1200);
        let resistance = force + ready + 900 * i64::from(can_build && funded);
        let pressure = share(danger, resistance + 900);
        // Even a well funded base can be overrun, but losing a single
        // outpost or spotting an army far away cannot end a viable game.
        if self.recent_loss && self.losses >= 3 && danger >= 5000 && pressure >= 78 {
            return true;
        }
        let viable =
            (can_build && funded) || (self.producers > 0 && (self.money >= 500 || self.income));
        !viable
            && ((danger >= 2000 && pressure >= 67)
                || (!can_build && self.producers == 0 && force < 3500 && enemy > force)
                || (!self.income && self.money < 100 && force < 1500 && enemy >= 3500))
    }
}

#[derive(Default)]
struct Outlook {
    force: i64,
    defenders: i64,
    danger: i64,
    enemy: i64,
    fortifications: i64,
    recovery: Recovery,
    exposed: bool,
    repulsed: bool,
    intact_front: bool,
}

impl Outlook {
    fn update(&self, plan: &mut Strategy, frame: u32) {
        use Approach::*;
        if plan.approach == LastStand {
            return;
        }
        let strength = self.force + self.defenders;
        let collapse = frame >= 1800 && self.recovery.exhausted(strength, self.danger, self.enemy);
        if !collapse {
            plan.collapse_since = None;
        } else if frame.saturating_sub(*plan.collapse_since.get_or_insert(frame)) >= CONFIRM_LOSS {
            plan.approach = LastStand;
            plan.since = frame;
            return;
        }
        let urgent = self.danger >= 1500 && self.danger * 3 >= strength;
        if !urgent && frame.saturating_sub(plan.since) < REASSESS {
            return;
        }
        // Competing opportunities. Keep a small advantage for the current
        // plan so a single sighting cannot flip two evenly matched choices.
        let opening = self.intact_front && (plan.approach == Defend || self.exposed);
        let scores = [
            (Develop, 50),
            (Raid, share(self.enemy, self.force.max(2500)) * 4 / 5),
            (
                Siege,
                share(self.fortifications, if self.repulsed { 1000 } else { 2700 }),
            ),
            (
                Counter,
                i64::from(opening) * share(self.force, 2300) * 5 / 4,
            ),
            (
                Defend,
                i64::from(urgent) * (100 + share(self.danger, strength)),
            ),
        ];
        let (next, _) = scores
            .into_iter()
            .max_by_key(|&(mode, score)| score + 3 * i64::from(mode == plan.approach))
            .unwrap_or_default();
        if next != plan.approach {
            plan.approach = next;
            plan.since = frame;
        }
    }
}

/// Receipts are observable even when all income is spent between thinks.
/// A building sale during a last stand is not evidence of working miners.
pub(super) fn income_active(
    view: &View,
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    plan: &Strategy,
) -> bool {
    let miners = view.own.iter().any(|u| u.kind == Kind::Harvester);
    view.own.iter().any(|u| {
        if !u.kind.building() || u.mission == Some(MissionType::Selling) {
            return false;
        }
        let elapsed = view.frame.saturating_sub(plan.last_receipt);
        let passive = sim
            .interner()
            .object_type(u.type_id, rules)
            .is_some_and(|ty| {
                ty.produce_cash_amount > 0
                    && elapsed < (ty.produce_cash_delay.max(750) as u32).saturating_mul(2)
            });
        passive
            || (view.frame.saturating_sub(plan.last_receipt) < 1500
                && profiles
                    .get(u.type_id)
                    .is_some_and(|p| p.mobile_refinery || (miners && p.refinery)))
    })
}

pub(in super::super) fn assess(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    memory: &Memory,
    state: &mut ArmyState,
    log: &mut Vec<String>,
) {
    let Some(house) = sim.houses().get(&view.owner) else {
        return;
    };
    let plan = &mut state.strategy;
    let money = i64::from(house.economy().available_money().max(0));
    let receipts = money + i64::from(house.economy().spent_credits());
    let selling = view
        .own
        .iter()
        .any(|u| u.mission == Some(MissionType::Selling));
    if receipts > plan.receipts && !selling && !plan.expecting_refund {
        plan.last_receipt = view.frame;
    }
    plan.expecting_refund = selling;
    plan.receipts = receipts;
    if plan.losses != house.stats().buildings_lost() {
        plan.losses = house.stats().buildings_lost();
        plan.last_loss = view.frame;
    }
    if plan.approach == Approach::LastStand {
        return;
    }
    let strength = |ty, hp: i32| {
        profiles.get(ty).map_or(0, |p| {
            i64::from(p.cost.max(0)) * i64::from(hp.clamp(0, p.hp.max(1))) / i64::from(p.hp.max(1))
        })
    };
    let mut outlook = Outlook {
        repulsed: state.distrust >= 20 || !state.stalled.is_empty(),
        ..Default::default()
    };
    let recovery = &mut outlook.recovery;
    recovery.losses = plan.losses;
    recovery.recent_loss = view.frame.saturating_sub(plan.last_loss) < 1200;
    recovery.money = money;
    recovery.income = income_active(view, sim, rules, profiles, plan);
    for obj in &view.own {
        if obj.kind.fights() {
            outlook.force += strength(obj.type_id, obj.hp);
        } else if obj.kind == Kind::Defense && near_base(view, obj.cell) {
            outlook.defenders += strength(obj.type_id, obj.hp);
        }
        let Some(p) = profiles.get(obj.type_id) else {
            continue;
        };
        if obj.kind == Kind::Mcv
            || (obj.kind.building()
                && sim
                    .interner()
                    .object_type(obj.type_id, rules)
                    .is_some_and(|ty| ty.construction_yard))
        {
            recovery.yards += 1;
        } else if p.factory.is_some() && (!p.naval_factory || state.naval_reach != Some(false)) {
            recovery.producers += 1;
            if p.factory == Some(FactoryType::UnitType) && !p.naval_factory {
                recovery.factories += 1;
            }
        }
    }
    if recovery.losses > 0 {
        recovery.replacement = sim
            .production()
            .factories()
            .iter_insertion_ordered()
            .into_iter()
            .filter(|f| f.owner() == view.owner && i64::from(f.balance()) <= money)
            .filter_map(|f| f.object())
            .any(|pending| {
                profiles
                    .get(pending.type_id)
                    .is_some_and(|p| p.kind == Kind::Mcv || p.factory.is_some())
            });
    }
    for ally in &view.allies {
        if near_base(view, ally.cell)
            && view.sight.sees(ally.cell)
            && let Some(p) = profiles.get(ally.type_id)
            && p.kind.fights()
        {
            outlook.defenders += i64::from(p.cost) / 2;
        }
    }
    for enemy in &view.seen {
        if enemy.kind.fights() && near_base(view, enemy.cell) {
            outlook.danger += strength(enemy.type_id, enemy.hp);
        }
    }
    for contact in memory.objects.values() {
        let Some(p) = profiles.get(contact.type_id) else {
            continue;
        };
        let value = strength(contact.type_id, contact.hp);
        if p.kind.fights() {
            outlook.enemy += value;
        } else if p.kind == Kind::Defense {
            outlook.fortifications += value;
        } else if contact.building && (p.refinery || p.factory.is_some()) {
            outlook.intact_front = true;
            if view.frame.saturating_sub(contact.seen) < 300
                && !outlook.exposed
                && state.groups.iter().any(|g| {
                    g.value >= 2500
                        && view.frame.saturating_sub(g.seen) <= 150
                        && distance_sq(g.cell, contact.cell) > 40 * 40
                        && g.members.iter().any(|id| {
                            memory
                                .objects
                                .get(id)
                                .is_some_and(|c| c.owner == contact.owner)
                        })
                })
            {
                outlook.exposed = enemy_near(memory, profiles, contact.cell, 12, true).value < 1500;
            }
        }
    }
    let previous = plan.approach;
    outlook.update(plan, view.frame);
    if previous != plan.approach {
        log.push(format!(
            "strategy: {:?} to {:?}, army {}, local threat {}, known enemy {}, defenses {}, losses {}, credits {}, income {}",
            previous, plan.approach, outlook.force, outlook.danger,
            outlook.enemy, outlook.fortifications, outlook.recovery.losses, money, outlook.recovery.income
        ));
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;

    #[test]
    fn next_gen_reconsiders_after_the_threat_passes_and_after_a_repulse() {
        let mut plan = Strategy::default();
        let mut situation = Outlook {
            force: 5500,
            danger: 3500,
            intact_front: true,
            ..Default::default()
        };
        situation.update(&mut plan, 3500);
        assert_eq!(plan.approach, Approach::Defend);
        situation.danger = 0;
        situation.update(&mut plan, 3530);
        assert_eq!(plan.approach, Approach::Defend);
        situation.update(&mut plan, 4200);
        assert_eq!(plan.approach, Approach::Counter);
        situation.repulsed = true;
        situation.fortifications = 1800;
        situation.update(&mut plan, 5000);
        assert_eq!(plan.approach, Approach::Siege);
        situation.fortifications = 0;
        situation.enemy = 13000;
        situation.update(&mut plan, 5800);
        assert_eq!(plan.approach, Approach::Raid);
        situation.exposed = true;
        situation.update(&mut plan, 6700);
        assert_eq!(plan.approach, Approach::Counter);
    }

    #[test]
    fn next_gen_collapse_must_persist_and_a_recovery_clears_the_timer() {
        let mut plan = Strategy::default();
        let mut outlook = Outlook {
            danger: 9000,
            force: 1200,
            ..Default::default()
        };
        outlook.update(&mut plan, 3000);
        assert_eq!(plan.collapse_since, None);
        outlook.recovery.losses = 4;
        outlook.update(&mut plan, 3600);
        outlook.recovery.replacement = true;
        outlook.update(&mut plan, 3750);
        assert_eq!(plan.collapse_since, None);
        outlook.recovery.replacement = false;
        outlook.update(&mut plan, 3980);
        assert_ne!(plan.approach, Approach::LastStand);
        outlook.update(&mut plan, 4200);
        assert_eq!(plan.approach, Approach::LastStand);
        Outlook::default().update(&mut plan, 9000);
        assert_eq!(plan.approach, Approach::LastStand);
    }

    #[test]
    fn next_gen_counts_factories_allies_and_a_packed_yard_before_selling() {
        let mut economy = Recovery {
            losses: 3,
            money: 1700,
            yards: 1,
            ..Default::default()
        };
        assert!(!economy.exhausted(2000, 5000, 13000));
        economy.yards = 0;
        economy.factories = 1;
        economy.producers = 2;
        economy.income = true;
        assert!(!economy.exhausted(2000, 5000, 13000));
        assert!(!economy.exhausted(500, 22000, 22000));
        economy.recent_loss = true;
        assert!(economy.exhausted(500, 22000, 22000));
        assert!(!economy.exhausted(10000, 22000, 22000));
        economy.replacement = true;
        assert!(!economy.exhausted(500, 22000, 22000));
    }
}
