//! Idle infantry into its own Bio Reactors for power (`FillBioReactors=`,
//! docs/en/vera-ai.md, "VERA AI keeps spare power").
//!
//! A Bio Reactor (`InfantryAbsorb=`, `ExtraPower=`) gives `ExtraPower=` more
//! for each infantryman inside, scaled by its health as the rest of its
//! output is. When the commander wants a power plant for its spare power
//! ([`super::super::power_margin`]), idle infantry at home goes into the
//! free seats of its reactors first, the cheapest first, and the plant is
//! wanted only while they do not cover the need. Affordable recruits may cover
//! the remaining seats. Only infantry costing no more than the power it adds would cost as
//! a new reactor goes in: 100 power of a $600 reactor giving 150 is worth
//! $400, so an Initiate or a GI does, a Brute or a Yuri does not.
//!
//! One on its way counts toward the power and stays out of the army until
//! it is inside, or for `FILL_FRAMES`; then the army takes it back, and it
//! goes in again only after another order. Read from its last order and the
//! world each think: no save fields.

use super::{
    ATTACK_MOVE, ArmyState, ENTER, GUARD_AREA, MOVE, Orders, Own, decode_cell_key, reach_of,
    reaches,
};
use crate::rules::mission_data::MissionType;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::vera_commander::model::{Kind, Profile, Profiles, distance_sq, isqrt};
use crate::sim::vera_commander::power_margin::Need;
use crate::sim::vera_commander::view::View;
use crate::sim::world::Simulation;

/// Frames infantry sent into a reactor has to get in.
pub(crate) const FILL_FRAMES: u32 = 900;
/// Infantry with an enemy that fights this close, in cells, is not idle.
const BUSY_CELLS: i32 = 10;

/// One of its Bio Reactors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reactor {
    pub id: u64,
    type_id: InternedId,
    pub cell: (u16, u16),
    /// Its seats nobody sits in.
    pub free: i32,
    /// The power one more infantryman inside adds, at its health.
    pub per_seat: i32,
    /// The most an infantryman that goes in may cost: what the power it
    /// adds would cost as a new reactor of this type.
    pub worth: i32,
}

impl Reactor {
    /// Check the receiver's passenger rules before counting the seat as power.
    fn accepts(&self, interner: &StringInterner, rules: &RuleSet, unit: &ObjectType) -> bool {
        let Some(building) = interner.object_type(self.type_id, rules) else {
            return false;
        };
        !unit.balloon_hover
            && (unit.naval == building.naval
                || unit.movement_zone == crate::rules::locomotor_type::MovementZone::Amphibious)
            && crate::sim::passenger::PassengerCargo::size_within_limit(
                unit.size,
                building.size_limit,
            )
            && (!rules.ares_form()
                || building
                    .techno_combat()
                    .movement()
                    .passenger_allowed(unit.category, &unit.id))
    }
}

/// Its reactors that take infantry now: its own buildings that absorb
/// infantry for `ExtraPower=`, built, online and not being sold.
pub(crate) fn reactors(sim: &Simulation, rules: &RuleSet, view: &View) -> Vec<Reactor> {
    view.own
        .iter()
        .filter(|object| object.kind.building())
        .filter(|object| {
            !matches!(
                object.mission,
                Some(MissionType::Construction | MissionType::Selling)
            )
        })
        .filter_map(|object| {
            let building = sim.entities().get(object.id)?;
            let kind = sim.interner().object_type(building.type_ref(), rules)?;
            let extra = kind.extra_power.output();
            if !kind.infantry_absorb
                || kind.grinding
                || (rules.ares() && kind.techno_combat().movement().no_manual_enter())
                || extra <= 0
                || kind.strength <= 0
                || building.in_construction_bstate()
                || !building.building_online()
            {
                return None;
            }
            let inside = building
                .passenger_role()
                .cargo()
                .map_or(0, |cargo| cargo.count());
            let free = kind.passengers.saturating_sub(inside as i32).max(0);
            let per_seat = i32::try_from(
                i64::from(extra) * i64::from(object.hp.max(0)) / i64::from(kind.strength),
            )
            .unwrap_or(extra);
            if per_seat <= 0 {
                return None;
            }
            let price = sim.cost_of(view.owner, kind, rules);
            let worth = if kind.power > 0 {
                i32::try_from(i64::from(price) * i64::from(per_seat) / i64::from(kind.power))
                    .unwrap_or(i32::MAX)
            } else {
                price
            };
            Some(Reactor {
                id: object.id,
                type_id: object.type_id,
                cell: object.cell,
                free,
                per_seat,
                worth,
            })
        })
        .collect()
}

/// Its units on their way into one of `reactors`: last ordered into it less
/// than [`FILL_FRAMES`] ago. Each with the reactor's index.
fn coming(
    sim: &Simulation,
    view: &View,
    state: &ArmyState,
    reactors: &[Reactor],
) -> Vec<(u64, usize)> {
    let mut free = reactors.iter().map(|r| r.free).collect::<Vec<_>>();
    view.own
        .iter()
        .filter_map(|unit| {
            let order = state.orders.get(&unit.id)?;
            if order.kind != ENTER || view.frame.saturating_sub(order.frame) >= FILL_FRAMES {
                return None;
            }
            let index = reactors
                .iter()
                .position(|reactor| reactor.id == order.target)?;
            if free[index] <= 0 {
                return None;
            }
            // Allow dispatch to take effect before requiring a live entry.
            if view.frame.saturating_sub(order.frame) > 30 {
                let (actor, _, mission) = sim.entities().get_with_core_and_mission(unit.id)?;
                let entering_mission = matches!(
                    mission.current().known(),
                    Some(MissionType::Enter | MissionType::Eaten)
                ) || matches!(
                    mission.queued().known(),
                    Some(MissionType::Enter | MissionType::Eaten)
                );
                let entering = actor.pending_entry() == Some(order.target)
                    || (entering_mission
                        && (actor.seldom.radio_contacts.slot(0) == Some(order.target)
                            || actor.navigation.nav_com()
                                == Some(crate::sim::components::NavTargetRef::object(
                                    order.target,
                                ))));
                if !entering {
                    return None;
                }
            }
            free[index] -= 1;
            Some((unit.id, index))
        })
        .collect()
}

/// Keep a reactor trip out of guard, transport and conversion selection
/// from the start of a decision, including trips issued in the last pass.
fn reserve_crew(
    sim: &Simulation,
    view: &mut View,
    state: &ArmyState,
    orders: &mut Orders<'_>,
    seats: &[Reactor],
) {
    let riders = coming(sim, view, state, seats);
    if riders.is_empty() {
        return;
    }
    for u in &mut view.own {
        if riders.iter().any(|&(id, _)| id == u.id) {
            orders.dedicate(u, super::jobs::Job::Power);
        }
    }
}

fn advance_margin(output: i32, drain: i32, base: i32, extra: i32) -> Option<Need> {
    // Provide the usual two-plant late-game margin and one more cloned
    // batch. Only an actual shortage can request a new building.
    let reserve = base.saturating_add(extra).saturating_mul(2);
    (i64::from(output) - i64::from(drain) < i64::from(reserve)).then_some(Need {
        low: output < drain,
        output,
        drain,
        reserve,
    })
}

/// A working cloning source can produce two eligible crew for a single
/// purchase. Seat idle infantry before a new guard or conversion assignment.
/// Keep existing assignments and let normal emergency production come first.
#[allow(clippy::too_many_arguments, reason = "the commander's decision inputs")]
pub(crate) fn prepare_power(
    sim: &Simulation,
    rules: &RuleSet,
    view: &mut View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
    log: &mut Vec<String>,
) -> Option<Need> {
    let seats = reactors(sim, rules, view);
    if seats.is_empty() {
        return None;
    }
    reserve_crew(sim, view, state, orders, &seats);
    if matches!(
        state.strategy.approach,
        super::Approach::Defend | super::Approach::LastStand
    ) {
        return None;
    }
    let grid = sim.power_states().get(&view.owner)?;
    if grid.blackout_remaining(sim.session().binary_frame()) > 0 || grid.has_drained_power_source()
    {
        return None;
    }
    let (output, drain) = grid.effective_totals();
    let base = seats
        .iter()
        .filter_map(|s| sim.interner().object_type(s.type_id, rules))
        .map(|t| t.power.max(0))
        .max()?;
    let per = seats
        .iter()
        .filter(|s| s.free > 0)
        .map(|s| s.per_seat)
        .max()?;
    let demand = advance_margin(output, drain, base, per)?;
    let recruits = profiles
        .production_candidates(crate::sim::ai_unit_choice::UnitChoiceKind::Infantry)
        .iter()
        .filter_map(|&(index, id, idx)| {
            if !reactor_crew(profiles.profile_at(idx)) {
                return None;
            }
            let ty = sim.interner().object_type(id, rules)?;
            roster.can_build(sim, rules, ty).then_some((index, ty))
        });
    train_for_power(sim, rules, view, state, demand, recruits, true)?;
    let need = fill_bio_reactors(
        sim,
        rules,
        view,
        profiles,
        tuning,
        state,
        orders,
        Some(demand),
        log,
    );
    reserve_crew(sim, view, state, orders, &seats);
    need
}

/// Its infantry on its way into its reactors (`FillBioReactors=`), which
/// the army leaves alone.
pub(crate) fn on_the_way(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &ArmyState,
) -> Vec<u64> {
    if !state.orders.values().any(|order| order.kind == ENTER) {
        return Vec::new();
    }
    let reactors = reactors(sim, rules, view);
    coming(sim, view, state, &reactors)
        .into_iter()
        .map(|(unit, _)| unit)
        .collect()
}

/// Whether `unit` stands idle at home: standing (not on its way, not
/// fighting), its last order none or one that keeps it within `home_radius`
/// of the base center, and no enemy that fights near it.
pub(super) fn idle_at_home(view: &View, state: &ArmyState, unit: &Own, home_radius: i32) -> bool {
    let home = |cell: (u16, u16)| distance_sq(cell, view.base_center) <= home_radius * home_radius;
    home(unit.cell)
        && !unit.deployed
        && !unit.docked
        && matches!(
            unit.mission,
            None | Some(
                MissionType::Guard
                    | MissionType::AreaGuard
                    | MissionType::Sleep
                    | MissionType::Stop
                    | MissionType::None
            )
        )
        && state.orders.get(&unit.id).is_none_or(|order| {
            matches!(order.kind, MOVE | ATTACK_MOVE | GUARD_AREA)
                && home(decode_cell_key(order.target))
        })
        && unassigned(state, unit)
        && !view.contacts().any(|enemy| {
            enemy.kind.fights() && distance_sq(enemy.cell, unit.cell) <= BUSY_CELLS * BUSY_CELLS
        })
}

pub(super) fn unassigned(state: &ArmyState, unit: &Own) -> bool {
    Some(unit.id) != state.scout
        && !state.guard.contains(&unit.id)
        && !state.boarding.contains_key(&unit.id)
        && !state.raiders.contains_key(&unit.id)
        && !state.pickets.iter().any(|&(picket, _)| picket == unit.id)
        && !state
            .drops
            .iter()
            .any(|drop| drop.passengers.contains(&unit.id))
        && !state
            .trips
            .iter()
            .any(|trip| trip.passengers.contains(&unit.id))
}

// Adding the reserve can exceed the stored power range before output is deducted.
fn shortfall(need: Need) -> i64 {
    i64::from(need.drain) + i64::from(need.reserve) - i64::from(need.output)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_large_drain_does_not_hide_the_reserve() {
    let need = Need {
        low: false,
        drain: i32::MAX - 50,
        output: i32::MAX,
        reserve: 200,
    };
    assert_eq!(shortfall(need), 150);
}

/// Idle infantry at home goes into its reactors' free seats, the cheapest
/// first, until the power they add covers `power`, the spare power it
/// wants (`PowerMargin=`; none, and nothing goes in, without it). Those on
/// their way count first. The need that is left: none once they cover it,
/// else `power` as it was, for a power plant.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(crate) fn fill_bio_reactors(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    power: Option<Need>,
    log: &mut Vec<String>,
) -> Option<Need> {
    let need = power?;
    let mut reactors = reactors(sim, rules, view);
    if reactors.is_empty() {
        return power;
    }
    let mut short = shortfall(need);
    for (_, index) in coming(sim, view, state, &reactors) {
        let reactor = &mut reactors[index];
        short -= i64::from(reactor.per_seat);
        reactor.free -= 1;
    }
    if short <= 0 {
        return None;
    }
    if reactors.iter().all(|reactor| reactor.free <= 0) {
        return power;
    }
    let home_radius = isqrt(distance_sq(state.rally, view.base_center)) + tuning.base_radius;
    let mut idle: Vec<_> = view
        .army()
        .filter(|unit| {
            unit.kind == Kind::Infantry
                && !sim
                    .entities()
                    .capture_manager(unit.id)
                    .is_some_and(|m| m.has_any())
        })
        .filter(|unit| {
            !orders.held(unit.id)
                && orders.jobs.owner(unit.id).is_none()
                && !super::out_with_attack(state, unit.id)
                && (idle_at_home(view, state, unit, home_radius)
                    || (unit.mission == Some(MissionType::Move)
                        && !state.orders.contains_key(&unit.id)
                        && !unit.deployed
                        && !unit.docked
                        && unassigned(state, unit)
                        && distance_sq(unit.cell, view.base_center) <= 16 * 16
                        && !view.contacts().any(|e| {
                            e.kind.fights()
                                && distance_sq(e.cell, unit.cell) <= BUSY_CELLS * BUSY_CELLS
                        })))
        })
        .filter_map(|unit| {
            let profile = profiles.get(unit.type_id)?;
            reactor_crew(profile).then_some(())?;
            let ty = sim.interner().object_type(unit.type_id, rules)?;
            Some((unit, ty, sim.cost_of(view.owner, ty, rules)))
        })
        .collect();
    idle.sort_by_key(|&(unit, _, cost)| (cost, unit.id));
    let mut sent = Vec::new();
    for (unit, ty, cost) in idle {
        if short <= 0 {
            break;
        }
        let reach = reach_of(sim, profiles, unit);
        let Some((index, action)) = reactors
            .iter()
            .enumerate()
            .filter(|(_, reactor)| reactor.free > 0 && cost <= reactor.worth)
            .filter(|(_, reactor)| reactor.accepts(sim.interner(), rules, ty))
            .filter(|(_, reactor)| reach.is_none_or(|reach| reaches(sim, reach, reactor.cell, 2)))
            .filter_map(|(index, reactor)| {
                let action = sim.module_seat_entry_action(
                    view.owner,
                    unit.id,
                    reactor.id,
                    crate::sim::world::EntryBaseAction::Select,
                    rules,
                )?;
                matches!(
                    action,
                    crate::sim::world::EntryClickAction::Enter
                        | crate::sim::world::EntryClickAction::Grind
                )
                .then_some((index, reactor, action))
            })
            .min_by_key(|(_, reactor, _)| (distance_sq(reactor.cell, unit.cell), reactor.id))
            .map(|(index, _, action)| (index, action))
        else {
            continue;
        };
        let reactor = &mut reactors[index];
        match action {
            crate::sim::world::EntryClickAction::Enter => orders.enter(state, &[unit], reactor.id),
            crate::sim::world::EntryClickAction::Grind => orders.recycle(state, unit, reactor.id),
            _ => unreachable!(),
        }
        // A competing duty can reject Enter. Never promise its output.
        if state
            .orders
            .get(&unit.id)
            .is_some_and(|o| o.kind == ENTER && o.target == reactor.id && o.frame == view.frame)
        {
            reactor.free -= 1;
            short -= i64::from(reactor.per_seat);
            sent.push((unit.id, reactor.cell));
        }
    }
    if !sent.is_empty() {
        log.push(format!(
            "power: output {} drain {} wants {} spare: {} infantry go into its Bio Reactors at {:?}",
            need.output,
            need.drain,
            need.reserve,
            sent.len(),
            sent.iter().map(|&(_, cell)| cell).collect::<Vec<_>>(),
        ));
    }
    if short <= 0 { None } else { power }
}

/// One paid batch at a time. A working vat can fill a second free seat.
/// Defer a plant only when that batch covers the remaining margin.
pub(crate) fn train_for_power<'r>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &ArmyState,
    need: Need,
    candidates: impl Iterator<Item = (usize, &'r ObjectType)>,
    require_pair: bool,
) -> Option<(usize, &'r ObjectType, bool)> {
    let mut seats = reactors(sim, rules, view);
    let mut short = shortfall(need);
    for (_, i) in coming(sim, view, state, &seats) {
        short -= i64::from(seats[i].per_seat);
        seats[i].free -= 1;
    }
    seats.retain(|s| s.free > 0 && super::ground_connected(sim, view.base_center, s.cell));
    if seats.is_empty() || short <= 0 {
        return None;
    }
    let fits = |seat: &Reactor, ty: &ObjectType, cost: i32| {
        cost <= seat.worth && seat.accepts(sim.interner(), rules, ty)
    };
    // Sort before looking up producers. A cheap single must not qualify
    // for an advance purchase on the strength of a different cloneable type.
    let mut choices: Vec<_> = candidates
        .filter_map(|(index, ty)| {
            let cost = sim.cost_of(view.owner, ty, rules);
            seats
                .iter()
                .any(|s| fits(s, ty, cost))
                .then_some((cost, index, ty))
        })
        .collect();
    choices.sort_by_key(|&(cost, index, _)| (cost, index));
    choices.into_iter().find_map(|(cost, index, ty)| {
        let copy = crate::sim::production::expected_infantry_clone(sim, rules, view.owner, ty)
            .filter(|copy| copy.id == ty.id || reactor_crew(&Profile::of(copy, rules)))
            .map(|copy| (copy, sim.cost_of(view.owner, copy, rules)));
        let power = batch_output(
            &seats,
            |s| fits(s, ty, cost),
            |s| copy.is_some_and(|(unit, price)| fits(s, unit, price)),
            require_pair,
        );
        (power > 0).then_some((index, ty, power >= short))
    })
}

fn reactor_crew(profile: &Profile) -> bool {
    profile.kind == Kind::Infantry
        && !profile.spy
        && !profile.c4
        && !profile.can_c4
        && !profile.detect_disguise
        && !profile.flies
        && !profile.no_manual_enter
}

// A batch must seat the paid recruit. Pair it with the best available
// copy seat in either order, counting a shared reactor only if both fit.
fn batch_output(
    seats: &[Reactor],
    recruit_fits: impl Fn(&Reactor) -> bool,
    copy_fits: impl Fn(&Reactor) -> bool,
    require_pair: bool,
) -> i64 {
    let mut recruit = 0;
    let mut copy = 0;
    let mut both = 0;
    for seat in seats.iter().filter(|s| s.free > 0) {
        let power = i64::from(seat.per_seat);
        let original = recruit_fits(seat);
        let duplicate = copy_fits(seat);
        if original && duplicate && seat.free >= 2 {
            both = both.max(power * 2);
        }
        if original {
            if copy > 0 {
                both = both.max(power + copy);
            }
        }
        if duplicate && recruit > 0 {
            both = both.max(power + recruit);
        }
        if original {
            recruit = recruit.max(power);
        }
        if duplicate {
            copy = copy.max(power);
        }
    }
    if require_pair {
        both
    } else {
        both.max(recruit)
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_clone_counts_only_when_a_second_seat_is_available() {
    fn batch_power(
        seats: &[Reactor],
        a: impl Fn(&Reactor) -> bool,
        b: impl Fn(&Reactor) -> bool,
    ) -> i64 {
        batch_output(seats, a, b, false)
    }
    let mut seat = Reactor {
        id: 1,
        type_id: InternedId::from_index(0),
        cell: (5, 5),
        free: 2,
        per_seat: 100,
        worth: 400,
    };
    assert_eq!(batch_power(&[seat], |_| true, |_| false), 100);
    assert_eq!(batch_power(&[seat], |_| true, |_| true), 200);
    assert_eq!(batch_output(&[seat], |_| true, |_| true, true), 200);
    seat.free = 1;
    assert_eq!(batch_output(&[seat], |_| true, |_| true, true), 0);
    assert_eq!(batch_power(&[seat], |_| true, |_| true), 100);
    assert_eq!(batch_power(&[seat], |_| false, |_| true), 0);
    let other = Reactor {
        id: 2,
        per_seat: 50,
        ..seat
    };
    for pair in [[seat, other], [other, seat]] {
        assert_eq!(batch_power(&pair, |_| true, |s| s.id == 1), 150);
    }
    seat.free = 0;
    assert_eq!(batch_power(&[seat], |_| true, |_| true), 0);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_reactor_counts_only_a_clone_that_can_be_produced_and_seated() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=POWER\n1=VAT\n2=LAB\n3=BARRACKS\n4=HYBRID\n\
         [POWER]\nStrength=750\nCost=600\nPower=150\nInfantryAbsorb=yes\nPassengers=2\nSizeLimit=1\nExtraPower=100\n\
         [VAT]\nStrength=500\nCloning=yes\nOwner=Russians\n[LAB]\nStrength=500\n\
         [BARRACKS]\nStrength=500\nFactory=InfantryType\nOwner=Russians\n\
         [HYBRID]\nStrength=500\nFactory=InfantryType\nOwner=Russians\nCloning=yes\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=40\nROF=20\nRange=5\nWarhead=AP\nProjectile=Shell\n[Shell]\nAG=yes\n\
         [InfantryTypes]\n0=CREW\n1=SINGLE\n2=SPECIAL\n3=SMALL\n4=LARGE\n5=HEAVY\n\
         [CREW]\nCost=100\nStrength=125\nSpeed=4\nPrimary=Gun\nOwner=Russians\n\
         [SINGLE]\nCost=100\nStrength=125\nSpeed=4\nPrimary=Gun\nOwner=Russians\nCloneable=no\n\
         [SPECIAL]\nCost=100\nStrength=125\nSpeed=4\nPrimary=Gun\nOwner=Russians\nClonedAt=LAB\n\
         [SMALL]\nCost=100\nStrength=125\nSpeed=4\nPrimary=Gun\nOwner=Russians\nClonedAs=CREW\n\
         [LARGE]\nCost=100\nStrength=125\nSpeed=4\nPrimary=Gun\nOwner=Russians\nClonedAs=HEAVY\n\
         [HEAVY]\nCost=100\nStrength=125\nSpeed=4\nPrimary=Gun\nSize=2\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 13, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    sim.spawn_object("POWER", "Russians", 10, 10, 0, &rules)
        .unwrap();
    sim.spawn_object("VAT", "Russians", 15, 15, 0, &rules)
        .unwrap();
    sim.spawn_object("BARRACKS", "Russians", 20, 20, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let need = Need {
        low: true,
        output: 150,
        drain: 300,
        reserve: 0,
    };
    for (name, covered) in [
        ("CREW", true),
        ("SINGLE", false),
        ("SPECIAL", false),
        ("SMALL", true),
        ("LARGE", false),
    ] {
        let ty = rules.object(name).unwrap();
        let result = train_for_power(
            &sim,
            &rules,
            &view,
            &ArmyState::default(),
            need,
            std::iter::once((0, ty)),
            false,
        );
        assert_eq!(result.map(|(_, _, enough)| enough), Some(covered), "{name}");
    }

    let pair = train_for_power(
        &sim,
        &rules,
        &view,
        &ArmyState::default(),
        need,
        ["SINGLE", "LARGE", "CREW"]
            .iter()
            .enumerate()
            .map(|(i, n)| (i, rules.object(n).unwrap())),
        true,
    );
    assert_eq!(pair.map(|(i, _, _)| i), Some(2));

    let mut sim = rival_arena_with_size(&rules, 14, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let hybrid = sim
        .spawn_object("HYBRID", "Russians", 15, 15, 0, &rules)
        .unwrap();
    let crew = rules.object("CREW").unwrap();
    assert_eq!(
        sim.find_factory(&rules, owner, crew, false, true, false),
        Some(hybrid)
    );
    assert!(crate::sim::production::expected_infantry_clone(&sim, &rules, owner, crew).is_none());
}

#[cfg(all(test, tests_sim_commander))]
#[path = "bio_reactors_tests.rs"]
mod tests;
