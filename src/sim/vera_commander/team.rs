//! Alliance-level strategic coordinator above 2+ mutually allied VERA AI
//! commanders (`TeamCommand=`, docs/en/vera-ai.md).
//!
//! Coordinates shared posture and tempo using only each member's high-level
//! intent/status report (`TeamReport`)—never enemy entity IDs, unit types,
//! force compositions, or fog-of-war maps:
//! - [`TeamPosture::Buildup`]: macro and build armies together without solo
//!   main-army trickles.
//! - [`TeamPosture::Stage`]: brief hold so early-ready allies wait for
//!   teammates finishing their wave before pushing together.
//! - [`TeamPosture::Assault`]: synchronized push onto a shared focus front
//!   (with arrival-sync launch delays for unequal march distances, and dynamic
//!   [`TeamRole::Flank`] / split strike groups for 3+ allies).
//! - [`TeamPosture::Defend`]: coordinated mutual defense assigning an
//!   [`TeamRole::Anchor`] and nearest reachable [`TeamRole::Responder`]s, then
//!   swinging into a counter-push or buildup once cleared.
//!
//! Ownership: for each mutually allied clique of 2+ eligible VERA AI houses,
//! the canonical leader (first in `Simulation::houses().order()`) is the sole
//! owner of [`TeamPlan`] in `CommanderState::team.plan`. Houses outside a 2+
//! clique (1v1, FFA, solo VERA AI with human/Original teammates) keep an empty
//! `TeamCoordState` so 1v1 play and legacy hashes remain untouched.

use std::collections::BTreeMap;

use super::army::ground_connected;
use super::model::{distance_sq, isqrt};
use crate::rules::ruleset::RuleSet;
use crate::sim::commander_state::{
    Approach, Mode, TeamPlan, TeamPosture, TeamReport, TeamRole,
};
use crate::sim::ext_modules::module_claims;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

/// Reports older than this many frames are ignored as stale.
const REPORT_STALE_FRAMES: u32 = 180;
/// Hysteresis before exiting `Defend` once live base distress drops to zero.
const DEFEND_CLEAR_FRAMES: u32 = 180;
/// Minimum frames in `Stage` so staggered teammates all observe staging.
const STAGE_MIN_FRAMES: u32 = 90;
/// Maximum wait in `Stage` before launching with whoever is ready.
const STAGE_MAX_FRAMES: u32 = 450;
/// Grace window after `Assault` begins for staggered thinks and arrival-sync delays.
const ASSAULT_LAUNCH_GRACE: u32 = 540;
/// Hard ceiling on a single `Assault` phase without re-evaluating fronts.
const ASSAULT_MAX_FRAMES: u32 = 4500;
/// Mandatory passive buildup after a repelled assault.
const REGROUP_COOLDOWN_REPELLED: u32 = 450;
/// Short reset after cleanly clearing a front before staging the next push.
const REGROUP_COOLDOWN_CLEAN: u32 = 180;
/// Long wait in `Buildup` relaxes combined odds slightly so teams never stall forever.
const BUILDUP_TIMEOUT_FRAMES: u32 = 2400;
/// Retreat cooldown matching `army::RETREAT_COOLDOWN`.
const MEMBER_RETREAT_COOLDOWN: u32 = 450;
/// Pings within this radius belong to the same enemy front cluster.
const FRONT_CLUSTER_CELLS: i32 = 28;
/// Minimum separation between primary focus and a 3+ ally flank/secondary front.
const FLANK_MIN_CELLS: i32 = 24;
/// Maximum distance from a Responder's base to an Anchor's distress cell.
const MAX_DEFEND_DIST: i32 = 130;
/// Maximum arrival-sync hold for a closer Spearhead so allies hit together.
const MAX_LAUNCH_DELAY: u32 = 300;
/// Primary Spearhead cap per front before additional allies flank or split.
const SPEARHEAD_CAP: usize = 2;

/// Per-think read-only directive passed to one VERA AI commander.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TeamBrief {
    pub posture: TeamPosture,
    pub role: TeamRole,
    pub since: u32,
    /// Assigned focus/flank sector ping (or primary front ping for buildup scouting).
    pub sector: Option<(u16, u16)>,
    /// Ally currently under attack during `Defend`, and its relief cell.
    pub defend_ally: Option<InternedId>,
    pub defend_cell: (u16, u16),
    /// Relief deficit (in credits) to help size the Responder's force.
    pub defend_need: i64,
    /// Combined committed army credit value across assigned offensive allies.
    pub combined_value: i64,
    /// Count of allies assigned to offensive roles in this operation.
    pub attackers: usize,
    /// Arrival-sync delay from `since` before a closer Spearhead launches.
    pub launch_delay: u32,
    /// Whether another assigned attacker is already actively advancing.
    pub partner_advancing: bool,
}

#[derive(Clone, Copy, Debug)]
struct MemberSnapshot {
    id: InternedId,
    report: TeamReport,
    min_attack: i64,
    full_attack: i64,
}

#[derive(Clone, Copy, Debug)]
struct FrontCluster {
    cell: (u16, u16),
    proposers: i64,
    defense: i64,
    score: i64,
}

/// Evaluates all eligible mutually allied VERA AI cliques (2+ members),
/// updates each canonical leader's [`TeamPlan`], clears stale team state on
/// solo/ineligible houses, and returns each coordinated member's [`TeamBrief`].
pub(crate) fn coordinate(
    sim: &mut Simulation,
    rules: &RuleSet,
    frame: u32,
) -> BTreeMap<InternedId, TeamBrief> {
    let cliques = eligible_cliques(sim, rules);
    let mut coordinated = BTreeMap::<InternedId, TeamBrief>::new();
    let mut in_clique = Vec::<InternedId>::new();
    for clique in &cliques {
        in_clique.extend_from_slice(clique);
    }

    // Clear stale team state on any house not currently in a 2+ clique so 1v1
    // stays untouched and a sole surviving ally seamlessly returns to solo play.
    let all_houses: Vec<InternedId> = sim.houses().order().to_vec();
    for id in all_houses {
        if in_clique.contains(&id) {
            continue;
        }
        let needs_clear = sim
            .houses()
            .get(&id)
            .and_then(|h| h.vera_commander())
            .is_some_and(|c| c.team.report.is_some() || c.team.plan.is_some());
        if needs_clear && let Some(cmd) = sim.vera_commander_mut(id) {
            cmd.team.report = None;
            cmd.team.plan = None;
        }
    }

    for members in cliques {
        let leader = members[0];
        // Enforce single-owner invariant: only the canonical leader holds `plan`.
        for &other in &members[1..] {
            let has_plan = sim
                .houses()
                .get(&other)
                .and_then(|h| h.vera_commander())
                .is_some_and(|c| c.team.plan.is_some());
            if has_plan && let Some(cmd) = sim.vera_commander_mut(other) {
                cmd.team.plan = None;
            }
        }

        let snapshots: Vec<MemberSnapshot> = members
            .iter()
            .filter_map(|&id| {
                let house = sim.houses().get(&id)?;
                let tuning = house.ai_rules(rules).vera_brain_tuning()?;
                let report = house.vera_commander()?.team.report?;
                (report.frame > 0 && frame.saturating_sub(report.frame) <= REPORT_STALE_FRAMES)
                    .then_some(MemberSnapshot {
                        id,
                        report,
                        min_attack: i64::from(tuning.min_attack_value.max(1000)),
                        full_attack: i64::from(tuning.full_attack_value.max(6000)),
                    })
            })
            .collect();

        let previous = sim
            .houses()
            .get(&leader)
            .and_then(|h| h.vera_commander())
            .and_then(|c| c.team.plan.clone())
            .unwrap_or(TeamPlan {
                posture: TeamPosture::Buildup,
                since: frame,
                updated: frame,
                ..Default::default()
            });

        let mut plan = previous.clone();
        evaluate_plan(
            &mut plan,
            &members,
            &snapshots,
            frame,
            |from, to| ground_connected(sim, from, to),
        );

        if plan.posture != previous.posture
            || (plan.posture == TeamPosture::Defend && plan.defend_ally != previous.defend_ally)
        {
            let roles: Vec<String> = plan
                .assignments
                .iter()
                .map(|&(id, role, sector)| {
                    format!(
                        "{}={:?}{}",
                        sim.interner().resolve(id),
                        role,
                        sector.map_or_else(String::new, |c| format!("@{c:?}"))
                    )
                })
                .collect();
            log::info!(
                target: "vera_ai",
                "{} f={frame}: team coordinator: {:?} -> {:?} (focus {:?}, flank {:?}, defend {:?}@{:?}, combined {}, roles [{}])",
                sim.interner().resolve(leader),
                previous.posture,
                plan.posture,
                plan.focus_cell,
                plan.flank_cell,
                plan.defend_ally.map(|id| sim.interner().resolve(id)),
                plan.defend_cell,
                plan.committed_value,
                roles.join(", "),
            );
        }

        for &member in &members {
            coordinated.insert(member, build_brief(&plan, &snapshots, member));
        }

        if let Some(cmd) = sim.vera_commander_mut(leader) {
            cmd.team.plan = Some(plan);
        }
    }

    coordinated
}

/// Partitions eligible living VERA AI commanders into mutually allied cliques
/// of size `>= 2` in canonical house order.
fn eligible_cliques(sim: &Simulation, rules: &RuleSet) -> Vec<Vec<InternedId>> {
    let eligible: Vec<InternedId> = sim
        .houses()
        .order()
        .iter()
        .copied()
        .filter(|&id| {
            let Some(house) = sim.houses().get(&id) else {
                return false;
            };
            !house.is_defeated()
                && house.plays_commander()
                && house
                    .ai_rules(rules)
                    .vera_brain_tuning()
                    .is_some_and(|t| t.team_command && !t.turtle)
                && !module_claims(
                    sim.houses(),
                    sim.ext_modules(),
                    id,
                    vera20k_wasm_ext_abi::DOMAIN_FORCES,
                )
                && house
                    .vera_commander()
                    .is_some_and(|c| c.army.strategy.approach != Approach::LastStand)
        })
        .collect();
    if eligible.len() < 2 {
        return Vec::new();
    }
    let alliances = sim.house_alliances();
    let interner = sim.interner();
    let mut used = vec![false; eligible.len()];
    let mut cliques = Vec::new();
    for i in 0..eligible.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut clique = vec![eligible[i]];
        for j in (i + 1)..eligible.len() {
            if used[j] {
                continue;
            }
            let cand = eligible[j];
            if clique.iter().all(|&member| {
                alliances.is_allied(interner, member, cand)
                    && alliances.is_allied(interner, cand, member)
            }) {
                used[j] = true;
                clique.push(cand);
            }
        }
        if clique.len() >= 2 {
            cliques.push(clique);
        }
    }
    cliques
}

fn is_distressed(r: &TeamReport) -> bool {
    // Only trigger alliance-level defense for serious raids that actually
    // threaten an ally's home guard—small 1-2 tank pokes are handled locally.
    r.distress_value >= 2800
        && (r.distress_value * 100 >= r.home_defense_value.max(1) * 90
            || r.distress_value >= 6000)
}

fn member_rested(r: &TeamReport, frame: u32) -> bool {
    r.retreat_frame == 0 || frame.saturating_sub(r.retreat_frame) >= MEMBER_RETREAT_COOLDOWN
}

fn can_respond(
    other: &MemberSnapshot,
    anchor: &MemberSnapshot,
    connected: &impl Fn((u16, u16), (u16, u16)) -> bool,
) -> bool {
    if other.id == anchor.id {
        return false;
    }
    // A member already struggling under a serious raid at home cannot peel off.
    if other.report.distress_value >= 1500
        && other.report.distress_value * 2 >= other.report.home_defense_value.max(1)
    {
        return false;
    }
    if other.report.army_value < 1800 || other.report.mobile_count < 2 {
        return false;
    }
    let dist = isqrt(distance_sq(other.report.base, anchor.report.distress_cell));
    dist <= MAX_DEFEND_DIST && connected(other.report.rally, anchor.report.distress_cell)
}

fn choose_fronts(
    snapshots: &[MemberSnapshot],
    existing_focus: Option<(u16, u16)>,
) -> (Option<FrontCluster>, Option<(u16, u16)>) {
    let mut clusters: Vec<FrontCluster> = Vec::new();
    for s in snapshots {
        let Some(cell) = s.report.front_ping else {
            continue;
        };
        if let Some(existing) = clusters
            .iter_mut()
            .find(|c| distance_sq(c.cell, cell) <= FRONT_CLUSTER_CELLS * FRONT_CLUSTER_CELLS)
        {
            existing.proposers += 1;
            existing.defense = existing.defense.max(s.report.front_defense);
            if s.report.front_score > existing.score {
                existing.score = s.report.front_score;
                existing.cell = cell;
            }
        } else {
            clusters.push(FrontCluster {
                cell,
                proposers: 1,
                defense: s.report.front_defense,
                score: s.report.front_score,
            });
        }
    }
    if clusters.is_empty() {
        return (None, None);
    }

    let rank_cluster = |c: &FrontCluster| -> i64 {
        let mut dists: Vec<i64> = snapshots
            .iter()
            .filter(|s| s.report.land_open || s.report.army_value >= s.min_attack)
            .map(|s| i64::from(isqrt(distance_sq(s.report.base, c.cell))))
            .collect();
        if dists.is_empty() {
            dists = snapshots
                .iter()
                .map(|s| i64::from(isqrt(distance_sq(s.report.base, c.cell))))
                .collect();
        }
        dists.sort_unstable();
        let spear_count = dists.len().min(SPEARHEAD_CAP).max(1);
        let avg_dist = dists.iter().take(spear_count).sum::<i64>() / spear_count as i64;
        let max_dist = dists.iter().take(spear_count).copied().max().unwrap_or(0);
        let convergence = 100 + 35 * (c.proposers.min(3) - 1);
        let continuity = existing_focus.map_or(100, |prev| {
            if distance_sq(prev, c.cell) <= FRONT_CLUSTER_CELLS * FRONT_CLUSTER_CELLS {
                125
            } else {
                100
            }
        });
        c.score.max(100) * convergence / 100 * continuity / 100 * 100
            / (40 + avg_dist + max_dist / 3)
    };

    let Some(primary) = clusters
        .iter()
        .copied()
        .max_by_key(|c| (rank_cluster(c), c.proposers, std::cmp::Reverse(c.cell)))
    else {
        return (None, None);
    };

    // Secondary / flank front: another distinct front cluster or alt_front_ping
    // separated by at least FLANK_MIN_CELLS so 3+ allies spread pressure instead
    // of traffic-jamming one choke.
    let mut secondary_candidates: Vec<(i64, (u16, u16))> = clusters
        .iter()
        .filter(|c| distance_sq(c.cell, primary.cell) >= FLANK_MIN_CELLS * FLANK_MIN_CELLS)
        .map(|c| {
            let sep = i64::from(isqrt(distance_sq(c.cell, primary.cell)));
            let proximity = if sep <= 90 { 120 } else { 85 };
            (rank_cluster(c) * proximity / 100, c.cell)
        })
        .collect();
    for s in snapshots {
        if let Some(alt) = s.report.alt_front_ping
            && distance_sq(alt, primary.cell) >= FLANK_MIN_CELLS * FLANK_MIN_CELLS
            && !secondary_candidates
                .iter()
                .any(|&(_, c)| distance_sq(c, alt) <= 16 * 16)
        {
            let sep = i64::from(isqrt(distance_sq(alt, primary.cell)));
            let proximity = if sep <= 90 { 110 } else { 80 };
            secondary_candidates.push((s.report.front_score.max(100) * proximity / 100, alt));
        }
    }
    let flank = secondary_candidates
        .into_iter()
        .max_by_key(|&(score, cell)| (score, std::cmp::Reverse(cell)))
        .map(|(_, cell)| cell);

    (Some(primary), flank)
}

/// Estimate combined Lanchester combat odds when `combined_value` fights
/// alongside `own_value`. Discounts allied coordination to 80% linear synergy
/// (capped at 2.5x force) and preserves a floor of `raw_odds >= 25` so
/// hard-countered armies never suicide.
pub(crate) fn team_scaled_odds(raw_odds: i64, own_value: i64, combined_value: i64) -> i64 {
    if raw_odds < 25 || own_value <= 0 || combined_value <= own_value {
        return raw_odds;
    }
    let ally_share = (combined_value - own_value).min(own_value * 2);
    let linear_pct = (100 + 80 * ally_share / own_value).clamp(100, 250);
    (raw_odds * linear_pct / 100 * linear_pct / 100).min(10000)
}

fn assign_offensive_roles(
    members: &[InternedId],
    qualified: &[MemberSnapshot],
    primary: (u16, u16),
    flank: Option<(u16, u16)>,
) -> Vec<(InternedId, TeamRole, Option<(u16, u16)>)> {
    let mut ordered = qualified.to_vec();
    ordered.sort_by_key(|s| {
        (
            distance_sq(s.report.base, primary),
            std::cmp::Reverse(s.report.army_value),
            s.id,
        )
    });
    let mut role_map = BTreeMap::<InternedId, (TeamRole, Option<(u16, u16)>)>::new();
    for (idx, s) in ordered.iter().enumerate() {
        let assignment = if idx < SPEARHEAD_CAP {
            (TeamRole::Spearhead, Some(primary))
        } else if idx == SPEARHEAD_CAP {
            (TeamRole::Flank, Some(flank.unwrap_or(primary)))
        } else if let Some(sec) = flank {
            (TeamRole::Spearhead, Some(sec))
        } else {
            (TeamRole::Flank, Some(primary))
        };
        role_map.insert(s.id, assignment);
    }
    members
        .iter()
        .copied()
        .map(|id| {
            let (role, sector) = role_map.get(&id).copied().unwrap_or((TeamRole::Hold, Some(primary)));
            (id, role, sector)
        })
        .collect()
}

/// Pure state-machine evaluation of one alliance's [`TeamPlan`].
fn evaluate_plan(
    plan: &mut TeamPlan,
    members: &[InternedId],
    snapshots: &[MemberSnapshot],
    frame: u32,
    connected: impl Fn((u16, u16), (u16, u16)) -> bool,
) {
    plan.updated = frame;
    if snapshots.len() < 2 {
        plan.posture = TeamPosture::Buildup;
        plan.defend_ally = None;
        plan.defend_need = 0;
        plan.committed_value = 0;
        plan.assignments = members
            .iter()
            .copied()
            .map(|id| (id, TeamRole::Hold, plan.focus_cell))
            .collect();
        return;
    }

    // 1. Live distress check (mutual defense takes precedence over buildup/stage,
    //    and interrupts assault when an anchor is seriously threatened and help
    //    can actually reach them). Keep strong hysteresis on the active Anchor
    //    so responders don't oscillate between two raided bases.
    let current_anchor_still_distressed = plan.posture == TeamPosture::Defend
        && plan.defend_ally.and_then(|aid| {
            snapshots
                .iter()
                .find(|s| s.id == aid && is_distressed(&s.report))
                .copied()
        }).is_some();
    let anchor = if current_anchor_still_distressed
        && frame.saturating_sub(plan.since) < 240
    {
        plan.defend_ally
            .and_then(|aid| snapshots.iter().find(|s| s.id == aid).copied())
    } else {
        snapshots
            .iter()
            .filter(|s| is_distressed(&s.report))
            .max_by_key(|s| {
                let deficit = (s.report.distress_value - s.report.home_defense_value).max(0);
                let keep = i64::from(
                    plan.posture == TeamPosture::Defend && plan.defend_ally == Some(s.id),
                ) * 1500;
                (s.report.distress_value + deficit + keep, std::cmp::Reverse(s.id))
            })
            .copied()
    };

    if let Some(anchor) = anchor {
        let mut responders: Vec<MemberSnapshot> = snapshots
            .iter()
            .copied()
            .filter(|other| can_respond(other, &anchor, &connected))
            .collect();
        responders.sort_by_key(|other| {
            (
                distance_sq(other.report.base, anchor.report.distress_cell),
                std::cmp::Reverse(other.report.army_value),
                other.id,
            )
        });
        let severe = anchor.report.distress_value >= 3000
            && anchor.report.distress_value * 100 >= anchor.report.home_defense_value.max(1) * 90;
        let interrupt_assault = plan.posture != TeamPosture::Assault
            || severe
            || responders.iter().any(|r| {
                !r.report.advancing || frame.saturating_sub(plan.since) < 450
            });
        let should_defend = interrupt_assault
            && (!responders.is_empty() || plan.posture != TeamPosture::Assault);
        if should_defend {
            let responder_cap = if anchor.report.distress_value >= 4500 {
                2
            } else {
                1
            };
            let chosen_responders: Vec<InternedId> = responders
                .iter()
                .take(responder_cap)
                .map(|r| r.id)
                .collect();
            if plan.posture != TeamPosture::Defend {
                plan.posture = TeamPosture::Defend;
                plan.since = frame;
            }
            plan.last_distress = frame;
            plan.defend_ally = Some(anchor.id);
            plan.defend_cell = anchor.report.distress_cell;
            plan.defend_need = (anchor.report.distress_value
                - anchor.report.home_defense_value / 2)
                .max(2000);
            plan.counter_window = false;
            plan.committed_value = responders
                .iter()
                .take(responder_cap)
                .map(|r| r.report.army_value)
                .sum();
            plan.assignments = members
                .iter()
                .copied()
                .map(|id| {
                    if id == anchor.id {
                        (id, TeamRole::Anchor, Some(anchor.report.distress_cell))
                    } else if chosen_responders.contains(&id) {
                        (id, TeamRole::Responder, Some(anchor.report.distress_cell))
                    } else {
                        (id, TeamRole::Hold, plan.focus_cell)
                    }
                })
                .collect();
            return;
        }
    }

    // 2. Hysteresis on exiting `Defend`: hold relief briefly after the raid clears,
    //    then enable a counter-push window if healthy armies stand ready.
    if plan.posture == TeamPosture::Defend {
        if frame.saturating_sub(plan.last_distress) < DEFEND_CLEAR_FRAMES
            && plan
                .defend_ally
                .is_some_and(|id| members.contains(&id))
        {
            return;
        }
        plan.posture = TeamPosture::Buildup;
        plan.since = frame;
        plan.defend_ally = None;
        plan.defend_need = 0;
        plan.cooldown_until = 0;
        plan.counter_window = true;
    }

    let (primary_cluster, flank_cell) = choose_fronts(snapshots, plan.focus_cell);
    let min_atk = snapshots
        .iter()
        .map(|s| s.min_attack)
        .min()
        .unwrap_or(5400);
    let full_atk = snapshots
        .iter()
        .map(|s| s.full_attack)
        .min()
        .unwrap_or(24000);

    // Qualified attackers ready to commit a real wave to a synchronized push.
    let qualified: Vec<MemberSnapshot> = snapshots
        .iter()
        .copied()
        .filter(|s| {
            let r = &s.report;
            let real_wave = (r.army_value >= s.min_attack * 4 / 5 && r.mobile_count >= 4)
                || (r.army_value >= s.min_attack && r.mobile_count >= 3);
            !is_distressed(r)
                && r.mode != Mode::Retreat
                && member_rested(r, frame)
                && real_wave
                && (r.land_open || r.army_value >= s.min_attack)
                && primary_cluster.is_none_or(|c| {
                    !r.land_open || connected(r.rally, c.cell) || r.front_ping.is_some()
                })
        })
        .collect();
    // Members close to ready that justify a brief staging hold (and can join
    // as a 3rd+ Flank wing alongside 2 full Spearheads).
    let staging_candidates: Vec<MemberSnapshot> = snapshots
        .iter()
        .copied()
        .filter(|s| {
            let r = &s.report;
            !is_distressed(r)
                && r.mode != Mode::Retreat
                && member_rested(r, frame)
                && r.army_value >= s.min_attack / 2
                && r.mobile_count >= 3
                && r.land_open
        })
        .collect();
    // For 2+ ally teams:
    // - Once 2 full Spearheads are ready (3v3+), a 3rd ally with >= 2/3 min_attack
    //   and >= 3 mobile units can join immediately as a Flank wing.
    // - If one ally already amassed a big anchor army (>= 1.5 * min_attack), a
    //   teammate with >= 1/2 min_attack and >= 3 mobile units joins as support
    //   so both break deadlocks together instead of stalling apart.
    let mut assault_pool = qualified.clone();
    let has_big_anchor = qualified
        .iter()
        .any(|s| s.report.army_value >= s.min_attack * 3 / 2);
    if assault_pool.len() >= SPEARHEAD_CAP || has_big_anchor {
        for s in &staging_candidates {
            if assault_pool.iter().any(|q| q.id == s.id) {
                continue;
            }
            let support_ok = has_big_anchor && s.report.army_value >= s.min_attack / 2;
            let flank_ok = assault_pool.len() >= SPEARHEAD_CAP
                && s.report.army_value >= s.min_attack * 2 / 3;
            if support_ok || flank_ok {
                assault_pool.push(*s);
            }
        }
    }

    match plan.posture {
        TeamPosture::Buildup => {
            plan.focus_cell = primary_cluster.map(|c| c.cell);
            plan.flank_cell = flank_cell;
            let combined_ready: i64 = assault_pool.iter().map(|s| s.report.army_value).sum();
            let combined_staging: i64 =
                staging_candidates.iter().map(|s| s.report.army_value).sum();
            plan.committed_value = combined_ready;
            plan.assignments = members
                .iter()
                .copied()
                .map(|id| (id, TeamRole::Hold, plan.focus_cell))
                .collect();

            let Some(primary) = primary_cluster else {
                return;
            };
            if frame < plan.cooldown_until {
                return;
            }
            let waited = frame.saturating_sub(plan.since);
            // Match solo VERA AI's opening window so early economy/factories
            // finish before committing unless combined force is overwhelming.
            if frame < 3600 && combined_ready < min_atk * 3 {
                return;
            }
            let defense_est = primary.defense.max(min_atk);
            let team_floor = if plan.counter_window || waited >= BUILDUP_TIMEOUT_FRAMES {
                min_atk * 8 / 5
            } else {
                min_atk * 2
            };
            // Evaluate combined Lanchester combat odds using the exact same
            // square-law scaling that `formation::gather_with_team` checks on
            // launch so Stage -> Assault actually commits allies together.
            let scaled_odds: Vec<i64> = assault_pool
                .iter()
                .filter_map(|s| {
                    s.report.front_ping.is_some().then(|| {
                        team_scaled_odds(
                            s.report.front_raw_odds,
                            s.report.army_value,
                            combined_ready,
                        )
                    })
                })
                .collect();
            let best_scaled = scaled_odds.iter().copied().max().unwrap_or(0);
            let combat_ok = scaled_odds.is_empty()
                || best_scaled >= 120
                || combined_ready >= full_atk
                || (waited >= BUILDUP_TIMEOUT_FRAMES && best_scaled >= 85);
            let multi_ready = assault_pool.len() >= 2
                && combined_ready >= team_floor
                && combat_ok
                && (combined_ready * 100 >= defense_est * 105
                    || combined_ready >= full_atk
                    || (waited >= BUILDUP_TIMEOUT_FRAMES
                        && combined_ready * 100 >= defense_est * 75));
            let wait_for_partner = assault_pool.len() == 1
                && staging_candidates
                    .iter()
                    .filter(|s| s.report.army_value >= s.min_attack * 2 / 3)
                    .count()
                    >= 2
                && combined_staging >= min_atk * 2
                && (scaled_odds.is_empty()
                    || team_scaled_odds(
                        assault_pool[0].report.front_raw_odds,
                        assault_pool[0].report.army_value,
                        combined_staging,
                    ) >= 115)
                && assault_pool[0].report.army_value >= assault_pool[0].min_attack;
            // Never freeze a booming ally with real solo combat odds while its
            // teammate is behind or stuck on another front; still require real
            // combat odds so solo_overflow never loops into zero-launch assaults.
            let solo_combat_ok = assault_pool.len() == 1
                && (assault_pool[0].report.front_ping.is_none()
                    || assault_pool[0].report.front_raw_odds >= 85
                    || assault_pool[0].report.army_value >= full_atk);
            let solo_overflow = solo_combat_ok
                && (assault_pool[0].report.army_value >= full_atk / 2
                    || (waited >= 1200
                        && assault_pool[0].report.army_value >= assault_pool[0].min_attack
                        && assault_pool[0].report.front_raw_odds >= 150)
                    || (waited >= 1800
                        && assault_pool[0].report.ready_to_push
                        && assault_pool[0].report.army_value
                            >= assault_pool[0].min_attack * 3 / 2));

            if multi_ready || wait_for_partner || solo_overflow {
                plan.posture = TeamPosture::Stage;
                plan.since = frame;
                plan.focus_cell = Some(primary.cell);
                plan.flank_cell = flank_cell;
                plan.counter_window = false;
                let assigned_pool = if wait_for_partner {
                    &staging_candidates
                } else {
                    &assault_pool
                };
                plan.committed_value = assigned_pool.iter().map(|s| s.report.army_value).sum();
                plan.assignments =
                    assign_offensive_roles(members, assigned_pool, primary.cell, flank_cell);
            }
        }
        TeamPosture::Stage => {
            let Some(primary) = primary_cluster else {
                plan.posture = TeamPosture::Buildup;
                plan.since = frame;
                plan.focus_cell = None;
                plan.flank_cell = None;
                plan.assignments = members
                    .iter()
                    .copied()
                    .map(|id| (id, TeamRole::Hold, None))
                    .collect();
                return;
            };
            if assault_pool.is_empty() && staging_candidates.is_empty() {
                plan.posture = TeamPosture::Buildup;
                plan.since = frame;
                plan.focus_cell = Some(primary.cell);
                plan.flank_cell = flank_cell;
                plan.assignments = members
                    .iter()
                    .copied()
                    .map(|id| (id, TeamRole::Hold, Some(primary.cell)))
                    .collect();
                return;
            }
            plan.focus_cell = Some(primary.cell);
            plan.flank_cell = flank_cell;
            let staged = frame.saturating_sub(plan.since);
            let solo_ready = assault_pool.len() == 1
                && (assault_pool[0].report.front_ping.is_none()
                    || assault_pool[0].report.front_raw_odds >= 85
                    || assault_pool[0].report.army_value >= full_atk);
            // If a partner dropped below staging readiness during Stage and the
            // remaining ally cannot solo-break the front, cancel cleanly back
            // to Buildup rather than launching an under-strength solo wave.
            if assault_pool.len() < 2 && staging_candidates.len() < 2 && !solo_ready {
                plan.posture = TeamPosture::Buildup;
                plan.since = frame;
                plan.assignments = members
                    .iter()
                    .copied()
                    .map(|id| (id, TeamRole::Hold, Some(primary.cell)))
                    .collect();
                return;
            }
            let all_staging_ready =
                assault_pool.len() >= 2 && assault_pool.len() >= staging_candidates.len();
            let launch_now = (all_staging_ready && staged >= STAGE_MIN_FRAMES)
                || (assault_pool.len() >= 2 && staged >= STAGE_MAX_FRAMES / 2)
                || (staged >= STAGE_MAX_FRAMES && (assault_pool.len() >= 2 || solo_ready))
                || (solo_ready
                    && staging_candidates.len() <= 1
                    && staged >= STAGE_MIN_FRAMES);

            let pool = if launch_now || assault_pool.len() >= 2 {
                &assault_pool
            } else {
                &staging_candidates
            };
            plan.committed_value = pool.iter().map(|s| s.report.army_value).sum();
            plan.assignments = assign_offensive_roles(members, pool, primary.cell, flank_cell);

            if launch_now {
                plan.posture = TeamPosture::Assault;
                plan.since = frame;
            } else if staged >= STAGE_MAX_FRAMES {
                // Timed out in Stage with no viable launch group: return to Buildup.
                plan.posture = TeamPosture::Buildup;
                plan.since = frame;
                plan.assignments = members
                    .iter()
                    .copied()
                    .map(|id| (id, TeamRole::Hold, Some(primary.cell)))
                    .collect();
            }
        }
        TeamPosture::Assault => {
            let elapsed = frame.saturating_sub(plan.since);
            // Any attacker that already retreated during this Assault steps down
            // to Hold so it regroups instead of trickling back into the fight.
            let mut any_retreated = false;
            for (id, role, _) in &mut plan.assignments {
                if matches!(*role, TeamRole::Spearhead | TeamRole::Flank)
                    && let Some(s) = snapshots.iter().find(|s| s.id == *id)
                    && s.report.retreat_frame >= plan.since
                    && s.report.retreat_frame > 0
                {
                    any_retreated = true;
                    *role = TeamRole::Hold;
                }
            }
            let assigned_attackers: Vec<InternedId> = plan
                .assignments
                .iter()
                .filter(|&&(_, role, _)| matches!(role, TeamRole::Spearhead | TeamRole::Flank))
                .map(|&(id, _, _)| id)
                .collect();
            let active_snaps: Vec<&MemberSnapshot> = snapshots
                .iter()
                .filter(|s| assigned_attackers.contains(&s.id))
                .collect();
            let any_advancing = active_snaps
                .iter()
                .any(|s| s.report.mode == Mode::Advance || s.report.advancing);
            let all_dead_or_gone = active_snaps.is_empty();

            // Refresh focus only if the target area is gone and nobody is advancing on it.
            if !any_advancing
                && let Some(primary) = primary_cluster
                && plan.focus_cell.is_none_or(|old| {
                    distance_sq(old, primary.cell) > FRONT_CLUSTER_CELLS * FRONT_CLUSTER_CELLS
                })
            {
                plan.focus_cell = Some(primary.cell);
                plan.flank_cell = flank_cell;
            }

            let aborted_early = any_retreated && !any_advancing && elapsed >= 150;
            let wave_finished = elapsed >= ASSAULT_LAUNCH_GRACE && !any_advancing;
            let timed_out = elapsed >= ASSAULT_MAX_FRAMES;

            if all_dead_or_gone || aborted_early || wave_finished || timed_out {
                plan.posture = TeamPosture::Buildup;
                plan.since = frame;
                plan.cooldown_until = frame.saturating_add(if any_retreated {
                    REGROUP_COOLDOWN_REPELLED
                } else {
                    REGROUP_COOLDOWN_CLEAN
                });
                plan.focus_cell = primary_cluster.map(|c| c.cell);
                plan.flank_cell = flank_cell;
                plan.committed_value = 0;
                plan.assignments = members
                    .iter()
                    .copied()
                    .map(|id| (id, TeamRole::Hold, plan.focus_cell))
                    .collect();
            } else {
                // Keep live committed value current while the assault runs.
                plan.committed_value = active_snaps.iter().map(|s| s.report.army_value).sum();
            }
        }
        TeamPosture::Defend => unreachable!("handled above"),
    }
}

fn build_brief(plan: &TeamPlan, snapshots: &[MemberSnapshot], member: InternedId) -> TeamBrief {
    let (role, sector) = plan
        .assignments
        .iter()
        .find(|&&(id, _, _)| id == member)
        .map_or((TeamRole::Hold, plan.focus_cell), |&(_, r, s)| (r, s));
    let attackers = plan
        .assignments
        .iter()
        .filter(|&&(_, r, _)| matches!(r, TeamRole::Spearhead | TeamRole::Flank))
        .count();
    let partner_advancing = plan.assignments.iter().any(|&(id, r, _)| {
        id != member
            && matches!(r, TeamRole::Spearhead | TeamRole::Flank)
            && snapshots
                .iter()
                .find(|s| s.id == id)
                .is_some_and(|s| s.report.advancing || s.report.mode == Mode::Advance)
    });

    // Arrival synchronization: when multiple allies target the same sector from
    // noticeably unequal distances, the closer ally briefly delays launch so
    // both armies arrive at the enemy front together instead of one by one.
    let mut launch_delay = 0;
    if plan.posture == TeamPosture::Assault
        && matches!(role, TeamRole::Spearhead | TeamRole::Flank)
        && let Some(target) = sector
        && let Some(own) = snapshots.iter().find(|s| s.id == member)
    {
        let own_dist = isqrt(distance_sq(own.report.rally, target));
        let max_dist = plan
            .assignments
            .iter()
            .filter(|&&(id, r, s)| {
                id != member
                    && matches!(r, TeamRole::Spearhead | TeamRole::Flank)
                    && s.is_some_and(|c| distance_sq(c, target) <= 20 * 20)
            })
            .filter_map(|&(id, _, _)| snapshots.iter().find(|s| s.id == id))
            .map(|s| isqrt(distance_sq(s.report.rally, target)))
            .max()
            .unwrap_or(own_dist);
        let delta = (max_dist - own_dist).max(0);
        if delta >= 18 {
            launch_delay = ((delta - 10) * 7).clamp(0, MAX_LAUNCH_DELAY as i32) as u32;
        }
    }

    TeamBrief {
        posture: plan.posture,
        role,
        since: plan.since,
        sector,
        defend_ally: plan.defend_ally,
        defend_cell: plan.defend_cell,
        defend_need: plan.defend_need,
        combined_value: plan.committed_value,
        attackers,
        launch_delay,
        partner_advancing,
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;
    use crate::sim::intern::StringInterner;

    fn make_ids() -> (InternedId, InternedId, InternedId, InternedId) {
        let mut interner = StringInterner::new();
        (
            interner.intern("Ally1"),
            interner.intern("Ally2"),
            interner.intern("Ally3"),
            interner.intern("Ally4"),
        )
    }

    fn snap(
        house: InternedId,
        base: (u16, u16),
        army_value: i64,
        front_ping: Option<(u16, u16)>,
        frame: u32,
    ) -> MemberSnapshot {
        MemberSnapshot {
            id: house,
            report: TeamReport {
                frame,
                base,
                rally: base,
                army_value,
                mobile_count: (army_value / 800).clamp(0, 40) as u16,
                ready_to_push: army_value >= 5400,
                land_open: true,
                distress_value: 0,
                home_defense_value: army_value,
                distress_cell: base,
                front_ping,
                alt_front_ping: None,
                front_defense: 5000,
                front_raw_odds: 90,
                front_score: 1000,
                mode: Mode::Gather,
                retreat_frame: 0,
                advancing: false,
            },
            min_attack: 5400,
            full_attack: 24000,
        }
    }

    #[test]
    fn buildup_holds_until_combined_force_stages_and_launches_together() {
        let (a, b, _, _) = make_ids();
        let members = [a, b];
        let mut plan = TeamPlan {
            posture: TeamPosture::Buildup,
            since: 1000,
            ..Default::default()
        };

        // Too small combined force stays in Buildup.
        let small = [
            snap(a, (20, 20), 4000, Some((100, 100)), 3600),
            snap(b, (25, 40), 4000, Some((102, 98)), 3600),
        ];
        evaluate_plan(&mut plan, &members, &small, 3600, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Buildup);

        // Once both build up to a strong combined wave, enter Stage with two Spearheads.
        let ready = [
            snap(a, (20, 20), 6000, Some((100, 100)), 3900),
            snap(b, (25, 40), 5500, Some((102, 98)), 3900),
        ];
        evaluate_plan(&mut plan, &members, &ready, 3900, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Stage);
        assert_eq!(plan.assignments.len(), 2);
        assert!(plan
            .assignments
            .iter()
            .all(|&(_, role, sector)| role == TeamRole::Spearhead && sector.is_some()));

        // After STAGE_MIN_FRAMES, launches synchronized Assault.
        let ready_later = [
            snap(a, (20, 20), 6200, Some((100, 100)), 4000),
            snap(b, (25, 40), 5800, Some((102, 98)), 4000),
        ];
        evaluate_plan(&mut plan, &members, &ready_later, 4000, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Assault);
        assert_eq!(plan.since, 4000);
    }

    #[test]
    fn three_allies_assign_two_spearheads_and_one_flank_on_secondary_front() {
        let (a, b, c, _) = make_ids();
        let members = [a, b, c];
        let mut plan = TeamPlan {
            posture: TeamPosture::Buildup,
            since: 1000,
            ..Default::default()
        };
        let mut s1 = snap(a, (20, 20), 6000, Some((100, 30)), 4000);
        let s2 = snap(b, (25, 35), 6000, Some((102, 32)), 4000);
        let mut s3 = snap(c, (20, 80), 6000, Some((100, 30)), 4000);
        s1.report.alt_front_ping = Some((95, 95));
        s3.report.front_ping = Some((95, 95));
        let snaps = [s1, s2, s3];

        evaluate_plan(&mut plan, &members, &snaps, 4000, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Stage);
        let spearheads: Vec<_> = plan
            .assignments
            .iter()
            .filter(|&&(_, r, _)| r == TeamRole::Spearhead)
            .collect();
        let flanks: Vec<_> = plan
            .assignments
            .iter()
            .filter(|&&(_, r, _)| r == TeamRole::Flank)
            .collect();
        assert_eq!(spearheads.len(), 2);
        assert_eq!(flanks.len(), 1);
        // Primary and flank target distinct separated fronts.
        assert_ne!(spearheads[0].2, flanks[0].2);
    }

    #[test]
    fn mutual_defense_assigns_anchor_and_reachable_responder_then_counter_windows() {
        let (a, b, c, _) = make_ids();
        let members = [a, b, c];
        let mut plan = TeamPlan {
            posture: TeamPosture::Buildup,
            since: 1000,
            ..Default::default()
        };

        let mut sa = snap(a, (20, 20), 2500, Some((110, 110)), 4500);
        sa.report.distress_value = 3500;
        sa.report.home_defense_value = 2500;
        sa.report.distress_cell = (24, 24);
        let sb = snap(b, (50, 25), 5500, Some((110, 110)), 4500);
        // Ally c is isolated on an island (not ground-connected to anchor).
        let sc = snap(c, (60, 30), 6000, Some((110, 110)), 4500);

        let connected = |from: (u16, u16), _to: (u16, u16)| from != (60, 30);
        evaluate_plan(&mut plan, &members, &[sa, sb, sc], 4500, connected);
        assert_eq!(plan.posture, TeamPosture::Defend);
        assert_eq!(plan.defend_ally, Some(a));
        assert!(plan.assignments.contains(&(a, TeamRole::Anchor, Some((24, 24)))));
        assert!(plan
            .assignments
            .contains(&(b, TeamRole::Responder, Some((24, 24)))));
        assert!(plan.assignments.iter().any(|&(m, r, _)| m == c && r == TeamRole::Hold));

        // Distress clears: holds through hysteresis, then exits into Buildup/counter window.
        sa.report.distress_value = 0;
        sa.report.frame = 4600;
        let mut sb2 = sb;
        sb2.report.frame = 4600;
        let mut sc2 = sc;
        sc2.report.frame = 4600;
        evaluate_plan(&mut plan, &members, &[sa, sb2, sc2], 4600, connected);
        assert_eq!(plan.posture, TeamPosture::Defend);

        sa.report.frame = 4750;
        sb2.report.frame = 4750;
        sc2.report.frame = 4750;
        sa.report.army_value = 4500;
        evaluate_plan(&mut plan, &members, &[sa, sb2, sc2], 4750, connected);
        assert_eq!(plan.posture, TeamPosture::Stage);
    }

    #[test]
    fn closer_spearhead_gets_arrival_sync_delay_and_repelled_assault_regroups() {
        let (near, far, _, _) = make_ids();
        let members = [near, far];
        let mut plan = TeamPlan {
            posture: TeamPosture::Assault,
            since: 5000,
            focus_cell: Some((100, 20)),
            committed_value: 13000,
            assignments: vec![
                (near, TeamRole::Spearhead, Some((100, 20))),
                (far, TeamRole::Spearhead, Some((100, 20))),
            ],
            ..Default::default()
        };
        let s_near = snap(near, (70, 20), 6500, Some((100, 20)), 5030);
        let mut s_far = snap(far, (20, 20), 6500, Some((100, 20)), 5030);
        let snaps = [s_near, s_far];

        let brief_near = build_brief(&plan, &snaps, near);
        let brief_far = build_brief(&plan, &snaps, far);
        assert_eq!(brief_far.launch_delay, 0);
        assert!(brief_near.launch_delay > 0 && brief_near.launch_delay <= MAX_LAUNCH_DELAY);

        // If the far ally gets repelled early while nobody else advances, abort to Buildup.
        s_far.report.retreat_frame = 5160;
        s_far.report.frame = 5200;
        let mut s_near2 = s_near;
        s_near2.report.frame = 5200;
        evaluate_plan(&mut plan, &members, &[s_near2, s_far], 5200, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Buildup);
        assert!(plan.cooldown_until > 5200);
    }

    #[test]
    fn hard_countered_low_raw_odds_blocks_staging_and_retreated_member_steps_down() {
        let (a, b, _, _) = make_ids();
        let members = [a, b];
        let mut plan = TeamPlan {
            posture: TeamPosture::Buildup,
            since: 1000,
            ..Default::default()
        };
        let mut sa = snap(a, (20, 20), 6000, Some((100, 100)), 4000);
        let mut sb = snap(b, (25, 40), 6000, Some((102, 98)), 4000);
        sa.report.front_raw_odds = 22;
        sb.report.front_raw_odds = 20;
        evaluate_plan(&mut plan, &members, &[sa, sb], 4000, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Buildup);

        // During an active Assault where `a` is still advancing and `b` retreated,
        // `b` steps down to Hold instead of re-feeding another wave mid-assault.
        let mut assault = TeamPlan {
            posture: TeamPosture::Assault,
            since: 5000,
            focus_cell: Some((100, 100)),
            committed_value: 12000,
            assignments: vec![
                (a, TeamRole::Spearhead, Some((100, 100))),
                (b, TeamRole::Spearhead, Some((100, 100))),
            ],
            ..Default::default()
        };
        sa.report.frame = 5300;
        sa.report.mode = Mode::Advance;
        sa.report.advancing = true;
        sb.report.frame = 5300;
        sb.report.mode = Mode::Gather;
        sb.report.retreat_frame = 5240;
        evaluate_plan(&mut assault, &members, &[sa, sb], 5300, |_, _| true);
        assert_eq!(assault.posture, TeamPosture::Assault);
        assert!(assault.assignments.contains(&(a, TeamRole::Spearhead, Some((100, 100)))));
        assert!(assault.assignments.contains(&(b, TeamRole::Hold, Some((100, 100)))));
        // Verify Lanchester combined-odds scaling keeps hard-counter floor (< 25%)
        // while properly crediting 2v1 / 3v1 allied mass.
        assert_eq!(team_scaled_odds(20, 5000, 12000), 20);
        assert_eq!(team_scaled_odds(50, 5000, 5000), 50);
        assert!(team_scaled_odds(45, 5000, 10000) >= 140);
    }

    #[test]
    fn four_allies_split_into_two_fronts_when_secondary_front_exists() {
        let (a, b, c, d) = make_ids();
        let members = [a, b, c, d];
        let mut plan = TeamPlan {
            posture: TeamPosture::Buildup,
            since: 1000,
            ..Default::default()
        };
        let mut s1 = snap(a, (15, 20), 6500, Some((110, 25)), 4000);
        let s2 = snap(b, (20, 35), 6500, Some((112, 28)), 4000);
        let s3 = snap(c, (20, 80), 6500, Some((105, 95)), 4000);
        let s4 = snap(d, (15, 95), 6500, Some((108, 92)), 4000);
        s1.report.alt_front_ping = Some((105, 95));
        let snaps = [s1, s2, s3, s4];

        evaluate_plan(&mut plan, &members, &snaps, 4000, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Stage);
        assert!(plan.focus_cell.is_some());
        assert!(plan.flank_cell.is_some());
        let primary_count = plan
            .assignments
            .iter()
            .filter(|&&(_, _, s)| s == plan.focus_cell)
            .count();
        let secondary_count = plan
            .assignments
            .iter()
            .filter(|&&(_, _, s)| s == plan.flank_cell)
            .count();
        assert_eq!(primary_count, 2);
        assert_eq!(secondary_count, 2);
    }

    #[test]
    fn coordinate_only_activates_for_mutual_allied_vera_commanders_and_clears_solo() {
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        use crate::sim::commander_state::TeamCoordState;
        use crate::sim::house_state::HouseDifficulty;
        use std::hash::{Hash, Hasher};

        // Empty TeamCoordState must hash zero bytes so 1v1 and legacy hashes stay identical.
        let mut h1 = std::collections::hash_map::DefaultHasher::new();
        let mut h2 = std::collections::hash_map::DefaultHasher::new();
        42u64.hash(&mut h1);
        42u64.hash(&mut h2);
        TeamCoordState::default().hash(&mut h2);
        assert_eq!(h1.finish(), h2.finish());

        let rules = RuleSet::from_ini(&clear_ground_ini("[General]\nVeraAI=yes\n")).unwrap();
        let mut sim = rival_arena(&rules, 23);
        let a = sim.interner().get("Americans").unwrap();
        let b = sim.interner().get("Russians").unwrap();
        // Make Russians VERA AI while Americans stays human: even if mutually allied,
        // non-VERA (human) teammates must stay untouched and coordinator inactive.
        {
            let house = sim.houses_mut_for_test().get_mut(&b).unwrap();
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
        }
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
        sim.house_alliances_mut_for_test()
            .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
        assert!(coordinate(&mut sim, &rules, 90).is_empty());

        // Seat both as VERA AI commanders, reset alliances, verify unallied (1v1) stays empty.
        sim.house_alliances_mut_for_test().clear();
        {
            let house = sim.houses_mut_for_test().get_mut(&a).unwrap();
            house.set_is_human_for_test(false);
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.play_ai_profile(AiProfile::Adaptive, &rules, 1, 0);
        }
        let briefs = coordinate(&mut sim, &rules, 100);
        assert!(briefs.is_empty());
        assert_eq!(sim.houses()[&a].vera_commander().unwrap().team, TeamCoordState::default());
        assert_eq!(sim.houses()[&b].vera_commander().unwrap().team, TeamCoordState::default());

        // One-way alliance: still inactive.
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
        assert!(coordinate(&mut sim, &rules, 130).is_empty());

        // Mutual alliance: activates with exactly ONE canonical plan owner.
        sim.house_alliances_mut_for_test()
            .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
        let briefs = coordinate(&mut sim, &rules, 160);
        assert_eq!(briefs.len(), 2);
        let owners_with_plan = [a, b]
            .into_iter()
            .filter(|id| sim.houses()[id].vera_commander().unwrap().team.plan.is_some())
            .count();
        assert_eq!(owners_with_plan, 1);

        // If one ally switches to Original AI, coordinator deactivates cleanly.
        {
            let house = sim.houses_mut_for_test().get_mut(&b).unwrap();
            house.play_ai_profile(AiProfile::Original, &rules, 0, 0);
        }
        assert!(coordinate(&mut sim, &rules, 175).is_empty());
        assert!(sim.houses()[&a].vera_commander().unwrap().team.plan.is_none());

        // Restore Adaptive and test LastStand exit clears sole survivor's team state.
        {
            let house = sim.houses_mut_for_test().get_mut(&b).unwrap();
            house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
        }
        assert_eq!(coordinate(&mut sim, &rules, 180).len(), 2);
        sim.vera_commander_mut(b).unwrap().army.strategy.approach = Approach::LastStand;
        let briefs = coordinate(&mut sim, &rules, 190);
        assert!(briefs.is_empty());
        assert!(sim.houses()[&a].vera_commander().unwrap().team.plan.is_none());
        assert!(sim.houses()[&a].vera_commander().unwrap().team.report.is_none());
    }
}
