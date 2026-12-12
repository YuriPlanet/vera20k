//! One irreversible sortie. Re-read the roster every think so crews
//! from completed sales and passengers join the same attack.

use super::*;
use crate::sim::commander_state::Plan;

const ASSEMBLE: u32 = 120;

fn fighters<'a>(
    sim: &Simulation,
    view: &'a View,
    profiles: &Profiles,
    mining: bool,
) -> Vec<&'a Own> {
    view.own
        .iter()
        .filter(|unit| {
            !unit.in_team
                // A worker attached to its miner cannot receive player orders.
                // Check the link each think so a freed worker can still join.
                && !sim.entities().get(unit.id).is_some_and(|e| e.seldom.slave.owner().is_some())
                && (unit.kind.fights()
                    || (!mining
                        && unit.kind == Kind::Harvester
                        && profiles
                            .get(unit.type_id)
                            .is_some_and(|p| p.hits_ground() || p.hits_air())))
        })
        .collect()
}

/// Use only remembered buildings and visible or recently seen units.
/// A lost sighting can guide movement, never an attack by object id.
fn objective(
    view: &View,
    memory: &Memory,
    state: &ArmyState,
    from: (u16, u16),
) -> Option<(u64, (u16, u16))> {
    if let Some(id) = state.target
        && let Some(site) = memory.objects.get(&id)
        && !site.lost
        && (site.building || view.frame.saturating_sub(site.seen) < 600)
        && view.frame.saturating_sub(state.progress_frame) < STALL_FRAMES
    {
        return Some((id, site.cell));
    }
    memory
        .objects
        .iter()
        .filter(|(_, c)| !c.lost && (c.building || view.frame.saturating_sub(c.seen) < 600))
        .min_by_key(|&(id, c)| {
            (
                Some(*id) == state.target,
                !c.building,
                distance_sq(c.cell, from),
                *id,
            )
        })
        .map(|(&id, c)| (id, c.cell))
}

#[allow(clippy::too_many_arguments, reason = "one commander think")]
pub(in super::super) fn run(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    log: &mut Vec<String>,
) -> Plan {
    let frame = view.frame;
    let first = state.strategy.since == frame;
    if first {
        // Release pickets, raiders, scouts, the guard and prior routes.
        let front = objective(view, memory, &ArmyState::default(), view.base_center)
            .map_or(view.base_center, |(_, cell)| {
                toward(view.base_center, cell, 8)
            });
        *state = ArmyState {
            strategy: state.strategy,
            land_reach: state.land_reach,
            naval_reach: state.naval_reach,
            rally: orders.snap_rally_cell(front, None),
            mode_frame: frame,
            ..Default::default()
        };
    }
    let mut plan = liquidation::final_plan(sim, rules, view, memory, profiles, tuning, state);
    let mining = strategy::income_active(view, sim, rules, profiles, &state.strategy)
        && (0..4).any(|slot| !plan.choices_for_slot(slot).is_empty());
    let troops = fighters(sim, view, profiles, mining);
    let mustering = state.mode == Mode::Gather;
    let assembling = mustering && frame.saturating_sub(state.strategy.since) < ASSEMBLE;
    // A mobile MCV has no direct sell order. Deploy solely to sell it,
    // respecting placement, deployment and Short Game restrictions.
    for mcv in view
        .own
        .iter()
        .filter(|u| u.kind == Kind::Mcv && !u.in_team)
    {
        if let Some(ty) = expand::mcv_deploy_building(sim, rules, mcv.type_id)
            && !ty.unsellable
            && let Some(site) = expand::deployable_mcv_cell(
                sim,
                rules,
                reach_of(sim, profiles, mcv),
                Some(mcv.id),
                ty,
                mcv.cell,
                0,
                10,
            )
        {
            if site == mcv.cell {
                orders.deploy_mcv(state, mcv);
            } else {
                orders.move_to(state, &[mcv], site);
            }
        }
    }
    let mut unloading = false;
    for carrier in &view.own {
        if carrier.in_team || carrier.mission == Some(MissionType::Selling) {
            continue;
        }
        let bunker = carrier.kind.building()
            && sim
                .entities()
                .get(carrier.id)
                .is_some_and(|e| e.bunker.occupant().is_some());
        if !bunker && carrier.passengers == 0 && carrier.cargo.is_empty() {
            continue;
        }
        unloading = true;
        if first || frame.saturating_sub(state.strategy.since) % 90 < 30 {
            if bunker {
                orders.push(vec![Command::EjectBunker {
                    bunker_id: carrier.id,
                }]);
            } else {
                orders.unload(carrier.id);
            }
        }
        orders.hold(carrier.id);
    }
    liquidation::fund(
        sim,
        rules,
        view,
        profiles,
        &mut plan,
        &mut state.strategy,
        assembling || !troops.is_empty() || unloading,
        orders,
        log,
    );
    // The first crew can appear several thinks after a sale. Keep
    // financing the attack without sending an empty wave or counting
    // imaginary fighters for Short Game.
    if troops.is_empty() {
        state.wave.clear();
        return plan;
    }
    let breached = view
        .seen
        .iter()
        .filter(|e| e.kind.fights() && near_base(view, e.cell))
        .take(3)
        .count()
        == 3;
    if assembling && (troops.len() < 3 || !breached) {
        // Muster reinforcements without recalling anyone already fighting.
        let home: Vec<_> = troops
            .iter()
            .copied()
            .filter(|u| {
                near_base(view, u.cell)
                    && u.mission != Some(MissionType::Attack)
                    && !view
                        .seen
                        .iter()
                        .any(|e| e.kind.fights() && distance_sq(u.cell, e.cell) <= 64)
            })
            .collect();
        let rally = state.rally;
        orders.attack_move(state, &home, rally);
        return plan;
    }
    let center = centroid(&troops).unwrap_or(view.base_center);
    let target = objective(view, memory, state, center);
    let site = target
        .map(|(_, cell)| cell)
        .or_else(|| search_cell(sim, view, memory, profiles, &troops, center))
        .or_else(|| view.starts.get(1).copied())
        .unwrap_or(center);
    let distance = isqrt(distance_sq(center, site));
    if mustering || state.target_cell != site || distance < state.progress_distance {
        state.progress_frame = frame;
        state.progress_distance = distance;
    }
    if mustering {
        state.mode = Mode::Advance;
        state.mode_frame = frame;
        log.push(format!(
            "last stand: {} fighters commit at {:?}",
            troops.len(),
            site
        ));
    }
    state.target = target.map(|(id, _)| id);
    state.target_cell = site;
    if !mustering {
        let arrivals = troops
            .iter()
            .filter(|u| !state.wave.contains(&u.id))
            .count();
        if arrivals > 0 {
            log.push(format!(
                "last stand: {} new fighters join {} at {:?}",
                arrivals,
                troops.len() - arrivals,
                site
            ));
        }
    }
    state.wave = troops.iter().map(|unit| unit.id).collect();
    state
        .orders
        .retain(|id, _| view.own.iter().any(|unit| unit.id == *id));
    let mut moving = Vec::new();
    for &unit in &troops {
        if orders.held(unit.id) || unit.docked {
            continue;
        }
        let Some(p) = fighting_profile(profiles, unit) else {
            continue;
        };
        let visible = view
            .seen
            .iter()
            .filter(|v| {
                !v.invulnerable && profiles.get(v.type_id).is_some_and(|t| p.rate_vs(t) > 0)
            })
            .filter(|v| {
                p.airport_bound || distance_sq(unit.cell, v.cell) <= p.range.clamp(1, 24).pow(2)
            })
            .min_by_key(|v| {
                (
                    Some(v.id) != state.target,
                    distance_sq(unit.cell, v.cell),
                    v.id,
                )
            });
        if let Some(contact) = visible {
            orders.attack(state, &[unit], contact);
        } else if unit_reaches(sim, profiles, unit, site, 5) {
            moving.push(unit);
        } else if let Some(cell) = search_cell(sim, view, memory, profiles, &[unit], unit.cell) {
            orders.attack_move(state, &[unit], cell);
        }
    }
    orders.attack_move(state, &moving, site);
    plan
}
