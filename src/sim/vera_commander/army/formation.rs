//! Rally the army and decide when and where to commit a wave.

use super::*;
use crate::sim::commander_state::{TeamPosture, TeamRole};
use crate::sim::vera_commander::team::{TeamBrief, team_scaled_odds};

pub(super) fn has_siege_pair(group: &[&Own], profiles: &Profiles, tuning: &BrainTuning) -> bool {
    group
        .iter()
        .filter(|unit| profiles.get(unit.type_id).is_some_and(|p| p.siege_breaker(tuning)))
        .nth(1)
        .is_some()
}

/// Coarse front proposal computed from one commander's own sightings alone,
/// published into [`crate::sim::commander_state::TeamReport`] without leaking
/// any enemy entity IDs or fog data.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FrontProposal {
    pub primary: Option<(u16, u16)>,
    pub alt: Option<(u16, u16)>,
    pub defense: i64,
    pub raw_odds: i64,
    pub score: i64,
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn propose_front(
    sim: &Simulation,
    rules: &RuleSet,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
    buildings: &[(u64, (u16, u16), InternedId)],
    bands: &[Band<'_>],
    fliers: &[&Own],
    commit_force: &Force,
    enemy_units: &Force,
    hidden: &Force,
    view: &View,
) -> FrontProposal {
    let frame = view.frame;
    let pick = |sites: &[(u64, (u16, u16), InternedId)]| {
        choose_target(
            sim,
            rules,
            memory,
            profiles,
            tuning,
            state.strategy.approach,
            sites,
            bands,
            fliers,
            commit_force.value.max(1),
            &state.avoid,
            &state.unreachable,
            &state.repulses,
            frame,
            state.lean,
        )
    };
    let Some(primary) = pick(buildings) else {
        return FrontProposal::default();
    };
    let mut def = defenses_on_way(memory, profiles, state.rally, primary.cell, tuning.guard_radius);
    // Match `gather_with_team`'s `StrikeAway=` accounting so distant enemy
    // houses on other fronts in 2v2/3v3 don't crush `front_raw_odds` or
    // inflate `front_defense` compared to what the army actually faces.
    if tuning.strike_away {
        let (there, away) =
            groups::split_army(memory, profiles, &state.groups, frame, primary.cell, state.rally);
        def.merge(&view.formation.force);
        def.merge(&there);
        def.merge(&away.scaled(groups::AWAY_PERCENT));
    } else {
        def.merge(enemy_units);
    }
    def.merge(&hidden.scaled(50));
    let raw_odds = ratio(commit_force, &def, profiles);
    let distant: Vec<_> = buildings
        .iter()
        .copied()
        .filter(|&(_, site, _)| distance_sq(site, primary.cell) >= 28 * 28)
        .collect();
    let alt = pick(&distant).map(|t| t.cell);
    FrontProposal {
        primary: Some(primary.cell),
        alt,
        defense: def.value,
        raw_odds,
        score: primary.score,
    }
}

#[cfg(all(test, tests_sim_commander))]
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn gather(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    land_open: bool,
    main: &[&Own],
    bands: &[Band<'_>],
    fliers: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    enemy_units: &Force,
    enemy_defenses: &Force,
    hidden: &Force,
    raided: bool,
    dangers: Option<&Dangers>,
    log: &mut Vec<String>,
) {
    gather_with_team(
        sim,
        rules,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        land_open,
        main,
        bands,
        fliers,
        buildings,
        enemy_units,
        enemy_defenses,
        hidden,
        raided,
        dangers,
        None,
        log,
    );
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn gather_with_team(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    land_open: bool,
    main: &[&Own],
    bands: &[Band<'_>],
    fliers: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    enemy_units: &Force,
    enemy_defenses: &Force,
    hidden: &Force,
    raided: bool,
    dangers: Option<&Dangers>,
    team_brief: Option<TeamBrief>,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    let (home, elsewhere) = split_by_rally(sim, profiles, state, main);
    // Cut off from the enemy at a broken bridge an engineer cannot get to
    // alive, the army gathers at the bridge to clear it, if it outweighs
    // what it knows there by `AttackPercent=`.
    let post = state
        .escort
        .filter(|_| state.land_reach == Some(false))
        .filter(|&cell| {
            let there = enemy_near(memory, profiles, cell, tuning.guard_radius, true);
            ratio(&force_of(&home, profiles), &there, profiles) >= i64::from(tuning.attack_percent)
        })
        .unwrap_or(state.rally);
    let away: Vec<&Own> = home
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, post) > tuning.rally_radius * tuning.rally_radius)
        .filter(|unit| !tuning.next_gen || !keep_heading(state, unit, post, frame))
        .collect();
    // Choose the target and weigh the attack.
    let main_force = force_of(main, profiles);
    let choose = |sites: &[(u64, (u16, u16), InternedId)]| {
        choose_target(
            sim,
            rules,
            memory,
            profiles,
            tuning,
            state.strategy.approach,
            sites,
            bands,
            fliers,
            main_force.value,
            &state.avoid,
            &state.unreachable,
            &state.repulses,
            frame,
            state.lean,
        )
    };
    let independent = choose(buildings);
    let mut target = independent;
    let mut partner = None;
    let team_assault = team_brief.filter(|b| {
        b.posture == TeamPosture::Assault
            && matches!(b.role, TeamRole::Spearhead | TeamRole::Flank)
    });
    // Island allies (`!land_open`) or split-land allies that cannot reach the
    // shared sector (and have no personally land-reachable building there) are
    // never held back by land team coordination.
    let sector_reachable = |sector: Option<(u16, u16)>| {
        land_open
            && sector.is_none_or(|c| {
                ground_connected(sim, state.rally, c)
                    || buildings.iter().any(|&(id, site, _)| {
                        distance_sq(site, c) <= 28 * 28
                            && !state.unreachable.contains(&id)
                            && bands
                                .iter()
                                .any(|b| b.value > 0 && reaches(sim, b.reach, site, 5))
                    })
            })
    };
    let team_hold = team_brief.is_some_and(|b| {
        if !land_open {
            return false;
        }
        match (b.posture, b.role) {
            (TeamPosture::Buildup, _) => {
                sector_reachable(b.sector) && (b.sector.is_some() || frame < 5400)
            }
            (TeamPosture::Stage, _) => sector_reachable(b.sector),
            (TeamPosture::Defend, TeamRole::Anchor | TeamRole::Responder) => true,
            (TeamPosture::Defend, _) => false,
            (TeamPosture::Assault, TeamRole::Spearhead | TeamRole::Flank) => {
                frame.saturating_sub(b.since) < b.launch_delay
            }
            (TeamPosture::Assault, _) => sector_reachable(b.sector),
        }
    });
    // Under TeamCommand Assault, prioritize a personally known building near
    // the alliance's shared focus/flank sector (within 28 cells).
    let mut team_sector_matched = false;
    if let Some(brief) = team_assault
        && let Some(sector) = brief.sector
    {
        let nearby: Vec<_> = buildings
            .iter()
            .copied()
            .filter(|&(_, site, _)| distance_sq(site, sector) <= 28 * 28)
            .collect();
        if let Some(joint) = choose(&nearby) {
            target = Some(joint);
            team_sector_matched = true;
        }
    }
    let coop_front = (tuning.next_gen && !raided)
        .then(|| cooperation::offensive(sim, view))
        .flatten();
    let front = coop_front.filter(|_| team_brief.is_none());
    if let Some((ally, cell)) = front
        && let Some(own) = target
    {
        let nearby: Vec<_> = buildings
            .iter()
            .copied()
            .filter(|&(_, site, _)| distance_sq(site, cell) <= 16 * 16)
            .collect();
        if distance_sq(own.cell, cell) <= 16 * 16 {
            partner = Some(ally);
        } else if let Some(joint) = choose(&nearby)
            && joint.score * 2 >= own.score
        {
            partner = Some(ally);
            target = Some(joint);
        }
    }
    let rested =
        state.retreat_frame == 0 || frame.saturating_sub(state.retreat_frame) >= RETREAT_COOLDOWN;
    // Fair-play coordinated sweep: during a team Assault, if this member has
    // not personally scouted any enemy building near the shared sector yet, it
    // advances toward the sector ping with a real wave once a partner commits
    // (or after a short beat) and engages whatever its own units sight.
    let team_sector_sweep = team_assault
        .filter(|brief| {
            !team_hold
                && !team_sector_matched
                && !tuning.turtle
                && rested
                && !raided
                && (brief.partner_advancing || frame.saturating_sub(brief.since) >= 90)
        })
        .and_then(|brief| Some((brief, brief.sector?)));
    let log_on = super::super::logging_enabled();
    if let Some((brief, sector)) = team_sector_sweep {
        let mut group = assault(sim, bands, fliers, sector);
        let guard = keep_guard(view, profiles, tuning, state, &group);
        group.retain(|unit| !guard.contains(&unit.id));
        let force = force_of(&group, profiles);
        let mobile = group.iter().filter(|u| u.kind != Kind::Infantry).count();
        let center = centroid(&group).unwrap_or(state.rally);
        let start = way_start(sim, &group, center);
        let minimum = i64::from(tuning.min_attack_value);
        let screening = state.strategy.approach == Approach::Defend
            && force.value < i64::from(tuning.full_attack_value);
        let support_wing = brief.attackers >= 2 && brief.combined_value >= minimum * 2;
        let sweep_floor = if brief.role == TeamRole::Flank || support_wing {
            minimum / 2
        } else {
            minimum * 4 / 5
        };
        let sweep_mobile = if brief.role == TeamRole::Flank || support_wing {
            2
        } else {
            3
        };
        if !screening
            && force.value >= sweep_floor
            && mobile >= sweep_mobile
            && !local_fight(view, profiles, tuning, &group, &force, center, sector, true).withdraw
        {
            let way = dangers.and_then(|dangers| {
                let fire = dangers.defense_fire_at(profiles, &force);
                let reach = group_reach(sim, profiles, &group);
                let direct =
                    army_way_with_fire(sim, dangers, &fire, force.hp, reach, start, sector)?;
                Some(tactics::maybe_flank_way_with_fire(
                    sim,
                    memory,
                    profiles,
                    tuning,
                    dangers,
                    &fire,
                    force.hp,
                    reach,
                    state.lean,
                    &group,
                    start,
                    sector,
                    direct,
                ))
            });
            let (via, turns) = match &way {
                Some(way) => {
                    let turns = turns_before_end(way);
                    (turns.first().copied(), turns)
                }
                None => (None, Vec::new()),
            };
            if log_on {
                log.push(format!(
                    "team assault ({:?}): {} units worth {} sweep toward shared front {:?} (combined {}, delay {}f)",
                    brief.role,
                    group.len(),
                    force.value,
                    sector,
                    brief.combined_value,
                    brief.launch_delay
                ));
            }
            state.attack = Some(AttackRecord {
                frame,
                units: group.iter().map(|unit| unit.id).collect(),
                value: force.value,
                odds: 100,
                destroyed: memory.destroyed,
                defense: 0,
            });
            state.target = None;
            state.target_cell = sector;
            launch(state, memory, &group, frame);
            state.guard = guard;
            state.via = via;
            state.route = turns;
            state.step = toward(start, via.unwrap_or(sector), tuning.step_cells);
            state.step_frame = frame;
            let launched = |unit: &&Own| state.wave.contains(&unit.id);
            let marching: Vec<_> = main.iter().copied().filter(launched).collect();
            let reserve: Vec<_> = away.into_iter().filter(|u| !launched(u)).collect();
            let cut_off: Vec<_> = elsewhere.into_iter().filter(|u| !launched(u)).collect();
            orders.attack_move(state, &reserve, post);
            hold_elsewhere(sim, profiles, state, orders, &cut_off, tuning);
            let step = state.step;
            orders.attack_move(state, &marching, step);
            return;
        }
    }
    // If we are assigned to a team Assault sector where we have not personally
    // scouted a building yet, either sweep to that sector above or wait briefly
    // for our partner—never fall through and launch onto an unrelated front.
    let team_hold = team_hold
        || team_assault.is_some_and(|b| b.sector.is_some() && !team_sector_matched);
    if let Some(target) = target {
        // The guard stays home; the rest goes.
        let group = assault(sim, bands, fliers, target.cell);
        let guard = keep_guard(view, profiles, tuning, state, &group);
        let group: Vec<&Own> = group
            .into_iter()
            .filter(|unit| !guard.contains(&unit.id))
            .collect();
        let force = force_of(&group, profiles);
        let center = centroid(&group).unwrap_or(state.rally);
        let start = way_start(sim, &group, center);
        let gathered = frame.saturating_sub(state.mode_frame);
        // The odds each rule asks for, raised by the doubt that attacks
        // which went badly left, and moved a little by the leaning.
        let shift = timing_shift(state.lean);
        let need = |percent: i64| percent * (100 + state.doubt + shift) / 100;
        let gather_frames = (i64::from(tuning.gather_frames)
            + lean_pick(state.lean, 2, (2 * GATHER_SPREAD + 1) as u64) as i64
            - GATHER_SPREAD)
            .max(0) as u32;
        let mobile = group.iter().filter(|u| u.kind != Kind::Infantry).count();
        let minimum = i64::from(tuning.min_attack_value);
        let full = i64::from(tuning.full_attack_value);
        let screening = state.strategy.approach == Approach::Defend && force.value < full;
        let could_ready = force.value >= minimum
            || force.value >= full
            || (tuning.group_forces && force.value >= full * 2 / 3)
            || (tuning.group_forces && gathered >= gather_frames / 2 && force.value >= full * 3 / 4)
            || (gathered >= gather_frames && force.value >= minimum / 2);
        let prepared_cell = std::cell::OnceCell::new();
        let prepared = || {
            *prepared_cell.get_or_init(|| {
                // The nominal gathering time alone says little about the
                // reinforcements a wave can expect. Check that the home front
                // still has a land route, recent receipts and a vehicle factory.
                let supplied = land_open
                    && frame.saturating_sub(state.strategy.last_receipt) < 1500
                    && view.own.iter().any(|u| {
                        u.kind.building()
                            && u.mission != Some(MissionType::Selling)
                            && profiles.get(u.type_id).is_some_and(|p| {
                                p.factory == Some(crate::rules::object_type::FactoryType::UnitType)
                                    && !p.naval_factory
                            })
                    });
                (frame >= 3600 || force.value >= 2 * minimum)
                    && strategy::formation_ready(
                        force.value,
                        mobile,
                        minimum,
                        gathered,
                        gather_frames,
                        state.distrust,
                        supplied,
                    )
            })
        };
        let counter = state.strategy.approach == Approach::Counter
            && memory.objects.get(&target.id).is_some_and(|site| {
                frame.saturating_sub(site.seen) < 600
                    && profiles
                        .get(site.type_id)
                        .is_some_and(|p| p.refinery || p.factory.is_some())
            });
        let could_opening = (counter
            || tuning.strike_away
            || (state.raid >= 2000 && frame.saturating_sub(state.raid_frame) < 1200))
            && force.value >= minimum * 3 / 4
            && mobile >= 3;
        let siege_units = tuning.next_gen
            && gathered >= gather_frames
            && force.value >= 2 * minimum
            && has_siege_pair(&group, profiles, tuning);
        let cleanup = tuning.next_gen && view.contact(target.id).is_some_and(|site| {
            !site.invulnerable && profiles.get(site.type_id).is_some_and(|p| {
                group.iter().any(|u| profiles.get(u.type_id).is_some_and(|g| g.rate_vs(p) > 0))
            })
        }) && exposed_remnant(sim, memory, profiles, target.id, frame);
        let could_solo = if tuning.next_gen {
            cleanup || could_opening || siege_units || (could_ready && prepared())
        } else {
            could_ready
        };
        let could_reinforce =
            partner.is_some() && force.value >= minimum * 3 / 4 && mobile >= 3;
        let could_team_go = !team_hold
            && team_assault.is_some_and(|brief| {
                let support_wing = brief.attackers >= 2 && brief.combined_value >= minimum * 2;
                if brief.role == TeamRole::Flank || support_wing {
                    force.value >= minimum / 2 && mobile >= 2
                } else {
                    (force.value >= minimum * 4 / 5 && mobile >= 3)
                        || (force.value >= minimum && mobile >= 2)
                }
            });
        let could_buildup_escape = team_brief.is_some_and(|brief| {
            brief.posture == TeamPosture::Buildup
                && could_solo
                && (force.value >= full / 2
                    || (frame.saturating_sub(brief.since) >= 1200 && force.value >= minimum)
                    || (frame.saturating_sub(brief.since) >= 1800
                        && force.value >= minimum * 3 / 2))
        });
        let can_go = !tuning.turtle
            && (!team_hold || could_buildup_escape)
            && rested
            && !raided
            && !screening
            && (could_solo || could_reinforce || could_team_go);
        let want_hold_log =
            log_on && frame.saturating_sub(state.mode_frame) % 900 < 30 && !main.is_empty();
        if can_go || want_hold_log {
            // The way around the defenses it knows (`Routes=`) and those it
            // meets on it, else those along the straight way.
            let way = dangers.and_then(|dangers| {
                let fire = dangers.defense_fire_at(profiles, &force);
                let reach = group_reach(sim, profiles, &group);
                let direct =
                    army_way_with_fire(sim, dangers, &fire, force.hp, reach, start, target.cell)?;
                Some(tactics::maybe_flank_way_with_fire(
                    sim,
                    memory,
                    profiles,
                    tuning,
                    dangers,
                    &fire,
                    force.hp,
                    reach,
                    state.lean,
                    &group,
                    start,
                    target.cell,
                    direct,
                ))
            });
            let mut defense = match (dangers, &way) {
                (Some(dangers), Some(way)) => defenses_met(
                    memory,
                    profiles,
                    dangers,
                    way,
                    target.cell,
                    tuning.guard_radius,
                ),
                _ => defenses_on_way(
                    memory,
                    profiles,
                    state.rally,
                    target.cell,
                    tuning.guard_radius,
                ),
            };
            // The enemy army it sees far from the target gets back too late to
            // defend it in full (`StrikeAway=`).
            let away = if tuning.strike_away {
                let (there, away) =
                    groups::split_army(memory, profiles, &state.groups, frame, target.cell, center);
                // Only tracked contacts can be confirmed away. Count the
                // remaining troops at full strength on both fronts.
                defense.merge(&view.formation.force);
                defense.merge(&there);
                defense.merge(&away.scaled(groups::AWAY_PERCENT));
                away.value
            } else {
                defense.merge(enemy_units);
                0
            };
            defense.merge(hidden);
            let raw_odds = ratio(&force, &defense, profiles);
            // The odds as far as its attacks so far bear them out
            // (`TrustOdds=`).
            let odds = if tuning.trust_odds {
                raw_odds * (100 - state.distrust) / 100
            } else {
                raw_odds
            };
            let ready = (force.value >= minimum && odds >= need(i64::from(tuning.attack_percent)))
                || (force.value >= full && odds >= need(i64::from(tuning.full_attack_percent)))
                || (tuning.group_forces
                    && force.value >= full * 2 / 3
                    && force.value >= defense.value * 2
                    && raw_odds >= 120)
                || (tuning.group_forces
                    && gathered >= gather_frames / 2
                    && force.value >= full * 3 / 4
                    && raw_odds >= 100)
                || (tuning.group_forces
                    && gathered >= gather_frames / 2
                    && force.value >= full
                    && raw_odds >= i64::from(tuning.full_attack_percent))
                || (tuning.group_forces
                    && gathered >= gather_frames
                    && force.value >= full * 2 / 3
                    && force.value >= enemy_units.value * 2
                    && raw_odds >= 75)
                || (tuning.group_forces
                    && gathered >= gather_frames
                    && force.value >= full
                    && raw_odds >= 45)
                || (gathered >= gather_frames && odds >= need(100) && force.value >= minimum / 2);
            // A scouted gap or a counterattack can be worth moving before
            // the normal formation is ready. Don't wait forever on an island.
            let opening = (counter
                || away > defense.value
                || (state.raid >= 2000 && frame.saturating_sub(state.raid_frame) < 1200))
                && raw_odds >= 170
                && force.value >= minimum * 3 / 4
                && mobile >= 3;
            let siege = siege_units && raw_odds >= 45;
            // A concentrated amphibious or flying wave may outfight the
            // defenses on its route even when the whole enemy army would win.
            let crossing = tuning.next_gen && tuning.group_forces && gathered >= gather_frames
                && force.value >= minimum && raw_odds >= 45 && mobile >= 10
                && crossing_wave(&group, profiles, center)
                && force.value >= defense.value
                && prepared();
            let solo = if tuning.next_gen {
                (cleanup && defense.value == 0) || opening || siege || crossing || (ready && prepared())
            } else {
                ready
            };
            let reinforce = partner.is_some()
                && raw_odds >= 85
                && force.value >= minimum * 3 / 4
                && mobile >= 3;
            // Coordinated Assault launch: evaluate combined Lanchester odds using
            // the exact same square-law scaling as the alliance coordinator so
            // synchronized allies launch together without suiciding into hard counters.
            let team_go = team_assault.is_some_and(|brief| {
                let support_wing = brief.attackers >= 2 && brief.combined_value >= minimum * 2;
                let size_ok = if brief.role == TeamRole::Flank || support_wing {
                    force.value >= minimum / 2 && mobile >= 2
                } else {
                    (force.value >= minimum * 4 / 5 && mobile >= 3)
                        || (force.value >= minimum && mobile >= 2)
                };
                let scaled = team_scaled_odds(raw_odds, force.value, brief.combined_value);
                let need_scaled = if brief.relaxed && brief.combined_value >= full {
                    60
                } else if brief.relaxed {
                    90
                } else if brief.partner_advancing {
                    105
                } else {
                    120
                };
                !team_hold && size_ok && (scaled >= need_scaled || raw_odds >= 85)
            });
            // Escape valve: never freeze a booming solo-ready army indefinitely in
            // Buildup if a teammate is cut off or behind on another front.
            let buildup_escape = team_brief.is_some_and(|brief| {
                brief.posture == TeamPosture::Buildup
                    && solo
                    && (force.value >= full / 2
                        || (frame.saturating_sub(brief.since) >= 1200
                            && force.value >= minimum
                            && raw_odds >= 150)
                        || (frame.saturating_sub(brief.since) >= 1800
                            && force.value >= minimum * 3 / 2))
            });
            let go = !tuning.turtle
                && (!team_hold || buildup_escape)
                && rested
                && !raided
                && !screening
                && (solo || reinforce || team_go)
                && (!tuning.next_gen
                    || !local_fight(
                        view,
                        profiles,
                        tuning,
                        &group,
                        &force,
                        center,
                        target.cell,
                        team_brief.is_some(),
                    )
                    .withdraw);
            if go {
                let (via, turns) = match &way {
                    Some(way) => {
                        let turns = turns_before_end(way);
                        (turns.first().copied(), turns)
                    }
                    None => (
                        flank(
                            sim,
                            memory,
                            profiles,
                            tuning,
                            state.lean,
                            &group,
                            center,
                            target.cell,
                        ),
                        Vec::new(),
                    ),
                };
                if log_on {
                    if let Some(brief) = team_assault {
                        log.push(format!(
                            "team assault ({:?}): {} units worth {} launch onto {:?} (combined {}, delay {}f, solo ready {}, matched sector {})",
                            brief.role,
                            group.len(),
                            force.value,
                            target.cell,
                            brief.combined_value,
                            brief.launch_delay,
                            solo,
                            team_sector_matched
                        ));
                    }
                    if tuning.next_gen
                        && let Some(site) = memory.objects.get(&target.id)
                        && let Some(profile) = profiles.get(site.type_id)
                    {
                        log.push(format!(
                            "objective {:?}: {} at {:?}, {} mobile units, {}",
                            objective::Objective::for_site(profile, target.unpowers),
                            sim.interner().resolve(site.type_id),
                            target.cell,
                            mobile,
                            if !solo {
                                "allied opening"
                            } else if opening {
                                "counterattack"
                            } else if siege {
                                "siege"
                            } else {
                                "field army"
                            }
                        ));
                    }
                    if let Some(ally) = partner {
                        log.push(format!(
                            "team attack: joins {} near {:?} with {} units (solo ready {}, changed target {})",
                            sim.interner().resolve(ally),
                            target.cell,
                            group.len(),
                            solo,
                            independent.is_some_and(|site| site.id != target.id)
                        ));
                    }
                    let away_note = if away > 0 {
                        format!(", {} of it seen away", away)
                    } else {
                        String::new()
                    };
                    let trust_note = if tuning.trust_odds && state.distrust > 0 {
                        format!(", {}% of {}% trusted", 100 - state.distrust, raw_odds)
                    } else {
                        String::new()
                    };
                    let flying = group.iter().filter(|unit| unit.kind == Kind::Air).count();
                    let by_way = match &way {
                        Some(way) if !turns.is_empty() => format!(
                            ", by a way of {} turns from {:?} that loses {} per mille to defenses",
                            turns.len(),
                            turns[0],
                            way.lost
                        ),
                        _ => via
                            .map_or_else(String::new, |cell| format!(", by way of {:?}", cell)),
                    };
                    log.push(format!(
                        "attack: {} units ({} fliers) worth {} vs defense {} at {:?} (odds {}%{}, need {}%, enemy army {}{}, unseen {}, defenses {}){}",
                        group.len(),
                        flying,
                        force.value,
                        defense.value,
                        target.cell,
                        odds,
                        trust_note,
                        need(i64::from(tuning.attack_percent)),
                        enemy_units.value,
                        away_note,
                        hidden.value,
                        enemy_defenses.value,
                        by_way + &unpowering(target.unpowers)
                    ));
                }
                state.attack = Some(AttackRecord {
                    frame,
                    units: group.iter().map(|unit| unit.id).collect(),
                    value: force.value,
                    odds: raw_odds,
                    destroyed: memory.destroyed,
                    defense: defense.value,
                });
                state.target = Some(target.id);
                state.target_cell = target.cell;
                launch(state, memory, &group, frame);
                if log_on && !guard.is_empty() {
                    log.push(format!(
                        "{} units worth {} stay home as its guard (a raid worth {} came {} frames ago)",
                        guard.len(),
                        main.iter()
                            .filter(|unit| guard.contains(&unit.id))
                            .map(|unit| {
                                crate::sim::vera_commander::model::unit_value(
                                    profiles,
                                    unit.type_id,
                                    unit.hp,
                                    &unit.cargo,
                                )
                            })
                            .sum::<i64>(),
                        state.raid,
                        frame.saturating_sub(state.raid_frame)
                    ));
                }
                state.guard = guard;
                state.via = via;
                state.route = turns;
                state.step = toward(start, via.unwrap_or(target.cell), tuning.step_cells);
                state.step_frame = frame;
            } else if want_hold_log {
                let trust_note = if tuning.trust_odds && state.distrust > 0 {
                    format!(", {}% of {}% trusted", 100 - state.distrust, raw_odds)
                } else {
                    String::new()
                };
                log.push(format!(
                    "holding: {} of {} units reach {:?}, worth {} vs defense {} (odds {}%{}, need {}%){}",
                    group.len(),
                    main.len(),
                    target.cell,
                    force.value,
                    defense.value,
                    odds,
                    trust_note,
                    need(i64::from(tuning.attack_percent)),
                    if raided { ", the base is raided" } else { "" }
                ));
            }
        }
    } else if !tuning.turtle
        && !team_hold
        && buildings.is_empty()
        && main_force.value >= i64::from(tuning.min_attack_value)
        && land_open
        && (!tuning.next_gen
            || (rested
                && !raided
                && frame.saturating_sub(state.mode_frame) >= tuning.gather_frames.max(0) as u32
                && frame >= 4500
                && main_force.value >= enemy_units.value))
    {
        let center = centroid(main).unwrap_or(state.rally);
        let search = search_cell(sim, memory, profiles, main, center);
        match search {
            Some(cell)
                if tuning.next_gen
                    && local_fight(
                        view,
                        profiles,
                        tuning,
                        main,
                        &main_force,
                        center,
                        cell,
                        team_brief.is_some(),
                    )
                    .withdraw => {}
            Some(cell) => {
                if log_on {
                    log.push(format!(
                        "army {} advances towards {:?}",
                        main_force.value, cell
                    ));
                }
                state.target = None;
                state.target_cell = cell;
                state.route = dangers
                    .filter(|_| tuning.next_gen)
                    .and_then(|dangers| army_way(sim, profiles, dangers, main, center, cell))
                    .map_or_else(Vec::new, |way| turns_before_end(&way));
                state.via = state.route.first().copied();
                state.step = toward(
                    way_start(sim, main, center),
                    state.via.unwrap_or(cell),
                    tuning.step_cells,
                );
                state.step_frame = frame;
                launch(state, memory, main, frame);
            }
            None => {}
        }
    } else if log_on
        && !buildings.is_empty()
        && frame.saturating_sub(state.mode_frame) % 1800 < 30
        && !main.is_empty()
    {
        log.push(format!(
            "holding: none of {} units reach the {} enemy buildings known",
            main.len(),
            buildings.len()
        ));
    }
    // Decide first, then give exactly one destination. Sending the rally
    // order before launch turns the entire wave home for one think.
    if tuning.next_gen && state.mode == Mode::Advance {
        let launched = |unit: &&Own| state.wave.contains(&unit.id);
        let marching: Vec<_> = main.iter().copied().filter(launched).collect();
        let reserve: Vec<_> = away.into_iter().filter(|u| !launched(u)).collect();
        let cut_off: Vec<_> = elsewhere.into_iter().filter(|u| !launched(u)).collect();
        orders.attack_move(state, &reserve, post);
        hold_elsewhere(sim, profiles, state, orders, &cut_off, tuning);
        let step = state.step;
        orders.attack_move(state, &marching, step);
    } else {
        orders.attack_move(state, &away, post);
        hold_elsewhere(sim, profiles, state, orders, &elsewhere, tuning);
    }
}

/// Estimate each enemy's power using only buildings the commander knows.
/// The candidate list may cover only one flank of a much larger base.
#[derive(Default)]
struct KnownPower {
    made: i64,
    drawn: i64,
    defenses: i64,
}

impl KnownPower {
    fn observe(&mut self, profile: &Profile, worth: impl FnOnce() -> i64) {
        let power = i64::from(profile.power);
        self.made += power.max(0);
        self.drawn += (-power).max(0);
        if profile.powered && profile.kind == Kind::Defense {
            self.defenses += worth();
        }
    }

    fn disabled_value(&self, lost: i64) -> i64 {
        if lost > 0 && self.made >= self.drawn && self.made - lost < self.drawn {
            self.defenses / 2
        } else {
            0
        }
    }
}

/// Compare structural damage with what a successful strike would switch off.
/// Count each owner's grid separately, including generators outside range.
#[derive(Default)]
pub(super) struct Bombardment {
    grids: BTreeMap<InternedId, KnownPower>,
    screens: Vec<((u16,u16), i32)>,
}
impl Bombardment {
    pub(super) fn read(view: &View, profiles: &Profiles) -> Self {
        let mut result = Self::default();
        for e in view.seen.iter().filter(|e| e.kind.building() && e.hp > 0) {
            if let Some(p) = profiles.get(e.type_id) {
                result.grids.entry(e.owner).or_default().observe(p, || p.building_worth);
            }
        }
        for e in view.contacts().filter(|e| e.hp > 0) {
            if let Some(p) = profiles.get(e.type_id).filter(|p| p.hits_air() && p.air_range > 0) {
                result.screens.push((e.cell, p.air_range.min(64)));
            }
        }
        result
    }

    /// Estimate how much of a flight passes under AA. Crossing the
    /// center of a screen costs more than clipping its edge. Overlaps add.
    pub(super) fn exposure(&self, from: (u16,u16), to: (u16,u16)) -> i64 {
        self.screens.iter().map(|&(cell, radius)| {
            let r2 = radius * radius;
            let d = distance_to_way_sq(cell, from, to);
            if d > r2 { 0 } else { 1 + 5 * i64::from(r2 - d) / i64::from(r2) }
        }).sum()
    }

    /// One extra round of fixed cost keeps an easy, cheap kill from
    /// automatically beating a valuable building just over one salvo.
    pub(super) fn return_on_fire(value: i64, hp: i64, volley: i64, exposure: i64) -> i64 {
        let rounds = 1 + (hp.max(1) - 1) / volley.max(1);
        value.saturating_mul(1024) / (1 + rounds) / (8 + exposure)
    }

    pub(super) fn blackout(&self, owner: InternedId, site: &Profile) -> i64 {
        2 * self.grids.get(&owner).map_or(0, |grid| grid.disabled_value(i64::from(site.power)))
    }

    pub(super) fn worth(&self, owner: InternedId, site: &Profile, screened: bool) -> i64 {
        let loss = self.blackout(owner, site);
        let value = site.building_worth + if site.is_tech_building { i64::from(site.cost.max(0)) } else { 0 };
        // A launcher can clear the screen itself or knock out its grid.
        // Ordinary buildings behind it cost more sorties to destroy.
        if loss > 0 {
            value + loss
        } else if screened && site.hits_air() {
            value * 2
        } else if screened {
            value / 2
        } else {
            value
        }
    }
}

/// Give a single launcher time to try a fallback shot. Other launchers
/// share the retry delay even if the first one moves or changes targets.
pub(super) fn reserve_sortie(state: &mut ArmyState, target: u64, now: u32) {
    if !state.avoid.iter().any(|&(id, until)| id == target && now < until) {
        state.avoid.push((target, now.saturating_add(1200)));
    }
}

/// A missile aimed at a moving ground unit is likely to hit an empty
/// cell. Also reject a short stop between steps of a longer movement.
pub(super) fn mobile_sortie_ok(entities: &crate::sim::entity_store::EntityStore, state: &ArmyState, e: &Seen, now: u32) -> bool {
    !state.avoid.iter().any(|&(id, until)| id == e.id && now < until)
        && entities.get(e.id).is_some_and(|u| u.navigation.nav_com().is_none())
        && !matches!(
            entities.mission(e.id).and_then(|m| m.current().known()),
            Some(MissionType::Move | MissionType::AttackMove | MissionType::Enter | MissionType::Retreat)
        )
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn bombardment_values_only_the_defenses_a_power_cut_would_disable() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |name: &str| sim.interner().get(name).unwrap();
    let owner = key("Americans");
    let other = key("Russians");
    let mut sites = Bombardment::default();
    let score = Bombardment::return_on_fire;
    assert!(score(2500, 250, 300, 0) > score(3000, 950, 300, 0));
    assert!(score(6000, 400, 300, 0) > score(1000, 50, 300, 0));
    sites.screens.push(((10, 10), 4));
    let blocked = sites.exposure((1, 10), (20, 10));
    let clear = sites.exposure((20, 1), (20, 10));
    assert!(blocked > sites.exposure((1, 14), (20, 14)));
    assert_eq!(clear, 0);
    assert!(score(2500, 500, 300, clear) > score(3000, 500, 300, blocked));
    let mut generator = profiles.get(key("GAPOWR")).unwrap().clone();
    generator.power = 100;
    let mut screen = profiles.get(key("NASAM")).unwrap().clone();
    screen.power = -75;
    screen.powered = true;
    assert!(screen.hits_air());
    sites.grids.entry(owner).or_default().observe(&screen, || screen.building_worth);
    assert_eq!(sites.blackout(owner, &generator), 0);
    sites.grids.entry(owner).or_default().observe(&generator, || generator.building_worth);
    assert!(sites.blackout(owner, &generator) > 0);
    assert_eq!(sites.blackout(other, &generator), 0);
    let priority = sites.worth(owner, &generator, true);
    sites.grids.entry(owner).or_default().observe(&generator, || generator.building_worth);
    assert!(sites.worth(owner, &generator, true) < priority);
    assert_eq!(sites.blackout(owner, &generator), 0);
    let active = sites.worth(owner, &screen, true);
    screen.hits_air = false;
    assert!(sites.worth(owner, &screen, true) < active);
    generator.power = 0;
    assert_eq!(sites.blackout(owner, &generator), 0);
}

/// The best enemy building to attack: its worth over its defense and its
/// distance from the units that reach it, by the share of the army that
/// does. Among those about as good as the best, the one `lean` leans to.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn choose_target(
    sim: &Simulation,
    _rules: &RuleSet,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    approach: Approach,
    buildings: &[(u64, (u16, u16), InternedId)],
    bands: &[Band<'_>],
    fliers: &[&Own],
    total: i64,
    avoid: &[(u64, u32)],
    unreachable: &[u64],
    repulses: &[Repulse],
    frame: u32,
    lean: u32,
) -> Option<Target> {
    if buildings.is_empty() || (fliers.is_empty() && bands.is_empty()) {
        return None;
    }
    let flier_value = force_of(fliers, profiles).value;
    let flier_center = centroid(fliers);
    let mut grids = BTreeMap::<InternedId, KnownPower>::new();
    let mut legacy_grid = KnownPower::default();
    if tuning.power_targets {
        if tuning.next_gen {
            for object in memory.objects.values().filter(|o| o.building && !o.lost) {
                if let Some(profile) = profiles.get(object.type_id) {
                    grids
                        .entry(object.owner)
                        .or_default()
                        .observe(profile, || profile.building_worth);
                }
            }
        } else {
            // Historical recordings estimated one network for the entire area.
            for &(_, _, ty) in buildings {
                if let Some(profile) = profiles.get(ty) {
                    legacy_grid.observe(profile, || profile.building_worth);
                }
            }
        }
    }
    let threats = RouteThreats::read(
        memory,
        profiles,
        tuning.shun_army.then_some(frame),
        repulses,
    );
    let economic_value = |ty| {
        let Some(profile) = profiles.get(ty) else {
            return 0;
        };
        if tuning.group_forces && profile.mobile_refinery {
            profile.building_worth / 8
        } else {
            profile.building_worth
        }
    };
    let radius = tuning.guard_radius;
    let scored: Vec<(i64, Target)> = buildings
        .iter()
        .filter(|(id, _, _)| !avoid.iter().any(|(avoided, _)| avoided == id))
        .filter_map(|&(id, cell, type_id)| {
            let mut reaching = flier_value;
            let mut from = flier_center;
            let mut best = 0;
            for band in bands {
                if band.value > 0 && !unreachable.contains(&id) && reaches(sim, band.reach, cell, 5)
                {
                    reaching += band.value;
                    if band.value > best {
                        best = band.value;
                        from = Some(band.center);
                    }
                }
            }
            let from = from?;
            if reaching <= 0 {
                return None;
            }
            let defense_value = threats.along(from, cell, radius);
            let around = || {
                buildings
                    .iter()
                    .filter(move |(_, other, _)| distance_sq(*other, cell) <= 64)
            };
            let (worth, unpowers) = if tuning.next_gen {
                let site = memory.objects.get(&id);
                // Only credit the plant that actually takes this owner below
                // demand. Nearby buildings and other players keep their power.
                let unpowers = site
                    .and_then(|object| grids.get(&object.owner))
                    .zip(profiles.get(type_id))
                    .map_or(0, |(power, p)| power.disabled_value(i64::from(p.power)));
                // A minor structure in the middle of a base should not be
                // worth the entire base. Count nearby follow-up opportunities
                // only up to the value of the building we can actually break.
                let direct = economic_value(type_id);
                let neighbors = around()
                    .filter(|(other, _, _)| *other != id)
                    .filter(|(other, _, _)| {
                        site.is_some_and(|site| {
                            memory
                                .objects
                                .get(other)
                                .is_some_and(|near| near.owner == site.owner)
                        })
                    })
                    .map(|&(_, _, ty)| economic_value(ty))
                    .sum::<i64>();
                (direct + (neighbors / 4).min(direct) + unpowers, unpowers)
            } else {
                let lost = around()
                    .filter_map(|&(_, _, ty)| profiles.get(ty))
                    .map(|p| i64::from(p.power.max(0)))
                    .sum();
                let unpowers = legacy_grid.disabled_value(lost);
                (
                    around().map(|&(_, _, ty)| economic_value(ty)).sum::<i64>() + unpowers,
                    unpowers,
                )
            };
            let distance = i64::from(isqrt(distance_sq(cell, from)));
            let score = worth * 1000 / (1000 + defense_value) * 100 / (40 + distance) * reaching
                / total.max(1);
            let score = if tuning.next_gen
                && let Some(profile) = profiles.get(type_id)
            {
                let intent = objective::Objective::for_site(profile, unpowers);
                score * intent.priority(lean, approach, defense_value) / 100
            } else {
                score
            };
            Some((
                reaching,
                Target {
                    id,
                    cell,
                    score,
                    unpowers,
                },
            ))
        })
        .collect();
    // When most of the army can reach at least one target, do not pick a
    // target only a tiny detachment (e.g. a lone flier) can reach and stall
    // the land army in Gather.
    let has_main_target = tuning.group_forces
        && total >= i64::from(tuning.min_attack_value)
        && scored.iter().any(|&(reaching, _)| reaching * 2 >= total);
    let scored: Vec<Target> = scored
        .into_iter()
        .filter(|&(reaching, _)| !has_main_target || reaching * 4 >= total)
        .map(|(_, target)| target)
        .collect();
    near_best(scored, lean)
}

// A surviving opponent may have just a shipyard or a few unguarded
// buildings. Never infer weakness from the opening scout's first sighting.
pub(super) fn exposed_remnant(sim: &Simulation, memory: &Memory, profiles: &Profiles, id: u64, frame: u32) -> bool {
    let Some(site) = memory.objects.get(&id) else { return false };
    if frame < 18_000 || site.lost || !site.building || frame.saturating_sub(site.seen) > 90 {
        return false;
    }
    // Each commander survey replaces the contacts and clears old exploration
    // timestamps. Only use a current survey and a house that has lost buildings.
    if memory.destroyed <= memory.destroyed_units
        || sim.houses().get(&site.owner).is_none_or(|house| house.stats().buildings_lost() == 0)
    {
        return false;
    }
    let mut remaining = 0;
    for b in memory.objects.values().filter(|b| b.owner == site.owner && b.building && !b.lost) {
        let Some(p) = profiles.get(b.type_id) else { return false };
        if p.is_insignificant || p.is_wall || p.capturable_tech {
            continue;
        }
        remaining += 1;
        if remaining > 3 { return false; }
    }
    remaining > 0
}
