//! Shared field and production priorities. Only the owner's ledger, live
//! local threats and its own sightings can change the plan.

use super::*;
use crate::rules::object_type::FactoryType;
use crate::sim::commander_state::{Strategy, TeamPosture, TeamRole};
use crate::sim::vera_commander::team::TeamBrief;

const REASSESS: u32 = 600;
const CONFIRM_LOSS: u32 = 180;
const CLEAR_ALARM: u32 = 150;

/// A base losing several structures in quick succession has less time
/// to turn cash into reinforcements. Space the losses out and their
/// influence decays, independent of how often the commander thinks.
fn loss_pressure(plan: &mut Strategy, frame: u32, losses: u32) -> u32 {
    let elapsed = frame.saturating_sub(plan.last_loss);
    let remaining = plan.loss_pressure.min(1000) * 450u32.saturating_sub(elapsed) / 450;
    if plan.losses == losses {
        return remaining;
    }
    let lost = losses.saturating_sub(plan.losses).min(10);
    plan.loss_pressure = (remaining + lost * 100).min(1000);
    plan.losses = losses;
    plan.last_loss = frame;
    plan.loss_pressure
}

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
    pressure: u32,
    money: i64,
    yards: i64,
    factories: i64,
    income: bool,
    can_collect: bool,
    replacement: bool,
    producers: i64,
    /// Its player may come back to it, so the computer never gives it up.
    held: bool,
}

impl Recovery {
    fn exhausted(&self, force: i64, danger: i64, enemy: i64) -> bool {
        if self.losses == 0 || self.replacement || self.held {
            return false;
        }
        let can_build = self.yards > 0 || self.factories > 0;
        let funded = self.income || self.money >= 1500;
        // Count only the reinforcements likely to get out under fire.
        // Extra queues have diminishing returns, particularly without cash.
        let capacity = share(self.producers, 2) * 40;
        let ready = capacity.min(self.money + i64::from(self.income) * 1200);
        let potential = ready + 900 * i64::from(can_build && funded);
        let resistance = force + potential * 200 / (200 + i64::from(self.pressure));
        let pressure = share(danger, resistance + 900);
        // Even a well funded base can be overrun, but losing a single
        // outpost or spotting an army far away cannot end a viable game.
        if self.recent_loss
            && self.losses >= 3
            && ((danger >= 5000 && pressure >= 78)
                || (self.pressure >= 250 && danger >= 3000 && pressure >= 70))
        {
            return true;
        }
        // A missed deposit does not mean the last miner is gone. Keep
        // the base intact while it can collect and spend another load.
        // Confirmed rapid destruction above still takes precedence.
        let viable = (can_build && funded)
            || (self.producers > 0 && (self.money >= 500 || self.income))
            || ((can_build || self.producers > 0) && self.can_collect);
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
    /// The part of the local threat that can actually destroy buildings.
    siege: i64,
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
        let collapse = frame >= 1800 && self.recovery.exhausted(strength, self.siege, self.enemy);
        if !collapse {
            plan.collapse_since = None;
        } else if frame.saturating_sub(*plan.collapse_since.get_or_insert(frame)) >= CONFIRM_LOSS {
            plan.approach = LastStand;
            plan.since = frame;
            return;
        }
        let urgent = self.danger >= 1500 && self.danger * 3 >= strength;
        if urgent {
            plan.last_alarm = frame;
        } else if frame.saturating_sub(plan.since) < REASSESS
            || (plan.approach == Defend && frame.saturating_sub(plan.last_alarm) < CLEAR_ALARM)
        {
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

/// Waiting is costly, but it doesn't make a tiny squad stronger. While
/// replacements can reach the front, gradually trade formation size for
/// time. A commander surprised by recent losses gives up less margin.
pub(super) fn formation_ready(
    value: i64,
    mobile: usize,
    minimum: i64,
    waited: u32,
    gather: u32,
    distrust: i64,
    replenishing: bool,
) -> bool {
    if value >= minimum && mobile >= 4 {
        return true;
    }
    if waited < gather {
        return false;
    }
    if !replenishing {
        // Don't wait indefinitely for units that cannot join this army.
        return waited >= gather.saturating_mul(2);
    }
    let urgency = share(i64::from(waited - gather), i64::from(gather));
    let discount = urgency * (100 - distrust.clamp(0, 100)) / 400;
    let enough = value * 100 >= minimum * (100 - discount);
    enough && (mobile >= 3 || value >= minimum * 2 || urgency >= 75)
}

/// Receipts are observable even when all income is spent between thinks.
/// A building sale during a last stand is not evidence of working miners.
pub(crate) fn income_active(
    view: &View,
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    plan: &Strategy,
) -> bool {
    income_sources(view, sim, rules, profiles, plan).active
}

#[derive(Default)]
struct Income {
    active: bool,
    possible: bool,
}

fn income_sources(
    view: &View,
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    plan: &Strategy,
) -> Income {
    let miners = view.own.iter().any(|u| u.kind == Kind::Harvester);
    let elapsed = view.frame.saturating_sub(plan.last_receipt);
    let mut income = Income::default();
    for u in &view.own {
        if !u.kind.building() || u.mission == Some(MissionType::Selling) {
            continue;
        }
        if profiles
            .get(u.type_id)
            .is_some_and(|p| p.mobile_refinery || (miners && p.refinery))
        {
            income.possible = true;
            income.active |= elapsed < 1500;
        }
        if let Some(ty) = sim.interner().object_type(u.type_id, rules)
            && ty.produce_cash_amount > 0
        {
            income.possible = true;
            income.active |= elapsed < (ty.produce_cash_delay.max(750) as u32).saturating_mul(2);
        }
        if income.active {
            break;
        }
    }
    income
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(in super::super) fn assess(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    memory: &Memory,
    state: &mut ArmyState,
    team_brief: Option<TeamBrief>,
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
    let pressure = loss_pressure(plan, view.frame, house.stats().buildings_lost());
    if plan.approach == Approach::LastStand {
        return;
    }
    let strength = |ty, hp| profiles.get(ty).map_or(0, |p| p.value(hp));
    let mut outlook = Outlook {
        repulsed: state.distrust >= 20 || !state.stalled.is_empty(),
        ..Default::default()
    };
    let recovery = &mut outlook.recovery;
    recovery.losses = plan.losses;
    recovery.pressure = pressure;
    recovery.recent_loss = view.frame.saturating_sub(plan.last_loss) < 1200;
    recovery.money = money;
    recovery.held = house.player_may_return();
    let income = income_sources(view, sim, rules, profiles, plan);
    recovery.income = income.active;
    recovery.can_collect = income.possible;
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
            && let Some(p) = profiles.get(ally.type_id)
            && p.kind.fights()
        {
            outlook.defenders += i64::from(p.cost) / 2;
        }
    }
    for enemy in &view.seen {
        if enemy.kind.fights() && near_base(view, enemy.cell) {
            let value = strength(enemy.type_id, enemy.hp);
            outlook.danger += value;
            if profiles.get(enemy.type_id).is_some_and(|p| {
                (p.hits_land && p.rate_vs_buildings() > 0) || p.c4 || p.drains_buildings
            }) {
                outlook.siege += value;
            }
        }
    }
    // An army can include units from several houses. Resolve its owners
    // once instead of looking up every member for every enemy building.
    let mut deployments = BTreeMap::<_, Vec<_>>::new();
    for group in &state.groups {
        if group.value < 2500 || view.frame.saturating_sub(group.seen) > 150 {
            continue;
        }
        for id in &group.members {
            if let Some(unit) = memory.objects.get(id) {
                let places = deployments.entry(unit.owner).or_default();
                if places.last() != Some(&group.cell) {
                    places.push(group.cell);
                }
            }
        }
    }
    for contact in memory.objects.values() {
        let Some(p) = profiles.get(contact.type_id) else {
            continue;
        };
        let value = p.value(contact.hp);
        if p.kind.fights() {
            outlook.enemy += value;
        } else if p.kind == Kind::Defense {
            outlook.fortifications += value;
        } else if contact.building && (p.refinery || p.factory.is_some()) {
            outlook.intact_front = true;
            if view.frame.saturating_sub(contact.seen) < 300
                && !outlook.exposed
                && deployments.get(&contact.owner).is_some_and(|places| {
                    places
                        .iter()
                        .any(|&cell| distance_sq(cell, contact.cell) > 40 * 40)
                })
            {
                outlook.exposed = enemy_near(memory, profiles, contact.cell, 12, true).value < 1500;
            }
        }
    }
    let previous = plan.approach;
    outlook.update(plan, view.frame);
    if plan.approach != Approach::LastStand
        && let Some(brief) = team_brief
    {
        match (brief.posture, brief.role) {
            // Only the Anchor (whose own base is under fire) shifts into Defend;
            // Responders keep their macro, tech, and SaveForBest intact while
            // their existing field units march over to relieve the Anchor.
            (TeamPosture::Defend, TeamRole::Anchor) if outlook.force < 20000 => {
                if plan.approach != Approach::Defend {
                    plan.approach = Approach::Defend;
                    plan.since = view.frame;
                }
            }
            // During shared Buildup without local danger, favor Develop over
            // premature solo Raid/Counter flips so allies macro up together.
            (TeamPosture::Buildup, _)
                if outlook.danger < 1500
                    && matches!(plan.approach, Approach::Raid | Approach::Counter) =>
            {
                plan.approach = Approach::Develop;
                plan.since = view.frame;
            }
            // A 3+ ally Flank wing leans into fast pressure when not defending or sieging.
            (TeamPosture::Assault, TeamRole::Flank)
                if outlook.danger < 1500
                    && matches!(plan.approach, Approach::Develop) =>
            {
                plan.approach = Approach::Raid;
                plan.since = view.frame;
            }
            _ => {}
        }
    }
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
    fn next_gen_waiting_relaxes_formation_requirements_when_reinforcements_are_scarce() {
        let ready = |worth, mobile, waited, distrust, replenishing| {
            formation_ready(worth, mobile, 5400, waited, 2700, distrust, replenishing)
        };
        assert!(ready(5400, 4, 0, 0, true));
        assert!(!ready(2900, 3, 5400, 0, true));
        assert!(!ready(2900, 3, 27000, 0, true));
        assert!(!ready(4800, 3, 2800, 0, true));
        assert!(ready(4800, 3, 5400, 0, true));
        assert!(!ready(4800, 3, 5400, 50, true));
        assert!(!ready(4800, 2, 5400, 0, true));
        assert!(ready(4800, 2, 10800, 0, true));
        assert!(ready(2900, 3, 5400, 0, false));
    }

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
        situation.update(&mut plan, 4000);
        situation.danger = 0;
        situation.update(&mut plan, 4100);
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
            siege: 9000,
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
    fn next_gen_distinguishes_a_missing_deposit_from_a_missing_miner() {
        use super::super::tests::{engineer_at, huts_view};
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[BuildingTypes]\n0=REF\n[REF]\nRefinery=yes\nStrength=500\nCost=1000\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 37);
        sim.intern_rule_type_ids(&rules);
        let profiles = Profiles::new(sim.interner(), &rules);
        let refinery = Own {
            kind: Kind::Building,
            type_id: sim.interner().get("REF").unwrap(),
            ..engineer_at(10, (21, 21))
        };
        let miner = Own {
            kind: Kind::Harvester,
            ..engineer_at(11, (19, 20))
        };
        let mut view = huts_view(6034, vec![refinery, miner], vec![]);
        let mut plan = Strategy {
            last_receipt: 4350,
            ..Default::default()
        };
        let sources =
            |view: &View, plan: &Strategy| income_sources(view, &sim, &rules, &profiles, plan);
        let delayed = sources(&view, &plan);
        assert!(delayed.possible && !delayed.active);
        plan.last_receipt = 6000;
        assert!(sources(&view, &plan).active);
        view.own.pop();
        assert!(!sources(&view, &plan).possible);
    }

    #[test]
    fn next_gen_keeps_a_working_base_during_a_gap_in_deliveries() {
        let mut situation = Outlook {
            force: 100,
            enemy: 4047,
            recovery: Recovery {
                losses: 1,
                yards: 1,
                producers: 2,
                factories: 1,
                can_collect: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut plan = Strategy::default();
        for frame in [5854, 6034, 6904] {
            situation.update(&mut plan, frame);
            assert_eq!(plan.collapse_since, None);
            assert_ne!(plan.approach, Approach::LastStand);
        }
        // A distant enemy cannot cause liquidation while income can
        // resume, but a sustained local overrun still can.
        situation.recovery.losses = 4;
        situation.recovery.recent_loss = true;
        situation.siege = 9000;
        situation.danger = 9000;
        situation.update(&mut plan, 7000);
        situation.update(&mut plan, 7200);
        assert_eq!(plan.approach, Approach::LastStand);
    }

    #[test]
    fn next_gen_counts_recent_destruction_when_estimating_factory_output() {
        let mut plan = Strategy::default();
        for n in 1..=6 {
            loss_pressure(&mut plan, 3000 + n * 30, n);
        }
        let mut situation = Outlook {
            force: 250,
            danger: 7000,
            siege: 7000,
            recovery: Recovery {
                losses: 6,
                recent_loss: true,
                income: true,
                yards: 1,
                producers: 2,
                money: 800,
                ..Default::default()
            },
            ..Default::default()
        };
        // At the normal delivery rate a funded base can replace the force.
        assert!(!situation.recovery.exhausted(250, 7000, 7000));
        for frame in [3180, 3270, 3360] {
            situation.recovery.pressure = loss_pressure(&mut plan, frame, 6);
            situation.update(&mut plan, frame);
            if frame < 3360 {
                assert_ne!(plan.approach, Approach::LastStand);
            }
        }
        assert_eq!(plan.approach, Approach::LastStand);
        assert_eq!(loss_pressure(&mut plan, 4000, 6), 0);
        let mut recovered = Strategy::default();
        situation.siege = 0;
        for frame in [4200, 4500] {
            situation.update(&mut recovered, frame);
        }
        assert_eq!(recovered.approach, Approach::Defend);
        assert_eq!(recovered.collapse_since, None);
    }

    /// Overrun, a commander spends its own base on a last stand. It holds the
    /// one it plays for a player who may come back. One that was seated after
    /// the losses, and starts from their count, sees no collapse in them.
    #[test]
    fn next_gen_holds_a_base_its_player_may_come_back_to() {
        use super::super::tests::{engineer_at, huts_view};
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        use crate::sim::house_state::MatchStatistics;
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=400\nCost=2000\nSpeed=5\nPrimary=GUN\n\
             [GUN]\nDamage=100\nROF=60\nRange=6\nProjectile=SHOT\nWarhead=AP\n[SHOT]\nAG=yes\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [BuildingTypes]\n0=YARD\n[YARD]\nConstructionYard=yes\nStrength=1000\nCost=3000\n",
        ))
        .unwrap();
        for (held, lost_before) in [(false, 0), (true, 0), (false, 4)] {
            let mut sim = rival_arena(&rules, 37);
            sim.intern_rule_type_ids(&rules);
            let [owner, rival] =
                ["Russians", "Americans"].map(|name| sim.interner().get(name).unwrap());
            let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
            if held {
                house.seat_stand_in_for_test();
            }
            house.set_stats_for_test(MatchStatistics::from_totals_for_test(0, 0, 0, 4, 0));
            house.economy_mut().set_credits_for_test(2000);
            let profiles = Profiles::new(sim.interner(), &rules);
            let raiders = (0..5).map(|id| Seen {
                id,
                owner: rival,
                type_id: sim.interner().get("TANK").unwrap(),
                kind: Kind::Vehicle,
                cell: (12, 12),
                hp: 400,
                on_bridge: false,
                cargo: Vec::new(),
                invulnerable: false,
            });
            let yard = Own {
                kind: Kind::Building,
                type_id: sim.interner().get("YARD").unwrap(),
                ..engineer_at(10, (10, 10))
            };
            let mut view = huts_view(5000, vec![yard], Vec::new());
            view.owner = owner;
            view.seen = raiders.collect();
            let mut state = ArmyState::default();
            state.strategy.losses = lost_before;
            for frame in [5000, 5000 + CONFIRM_LOSS] {
                view.frame = frame;
                assess(
                    &sim,
                    &rules,
                    &view,
                    &profiles,
                    &Memory::default(),
                    &mut state,
                    None,
                    &mut Vec::new(),
                );
            }
            let fell = state.strategy.approach == Approach::LastStand;
            assert_eq!(fell, !held && lost_before == 0);
        }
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
