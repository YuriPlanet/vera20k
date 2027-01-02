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
    Approach, Mode, TeamAssignment, TeamPlan, TeamPosture, TeamReport, TeamRole,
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
    /// Combined committed army credit value on THIS member's assigned front.
    pub combined_value: i64,
    /// Count of allies assigned to offensive roles on THIS member's front.
    pub attackers: usize,
    /// Arrival-sync delay from `since` before a closer Spearhead launches.
    pub launch_delay: u32,
    /// Whether another assigned attacker on THIS member's front is advancing.
    pub partner_advancing: bool,
    /// True when the operation launched under long-buildup relaxed odds.
    pub relaxed: bool,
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

/// Evaluates eligible mutually allied VERA AI cliques (2+ members) that have
/// at least one member in `due_owners`, updates each canonical leader's
/// [`TeamPlan`], clears stale team state on solo/ineligible houses, and
/// returns each coordinated member's [`TeamBrief`].
pub(crate) fn coordinate(
    sim: &mut Simulation,
    rules: &RuleSet,
    frame: u32,
    due_owners: &[InternedId],
) -> BTreeMap<InternedId, TeamBrief> {
    let cliques = eligible_cliques(sim, rules);
    let mut coordinated = BTreeMap::<InternedId, TeamBrief>::new();
    let mut in_clique = Vec::<InternedId>::new();
    for clique in &cliques {
        in_clique.extend_from_slice(clique);
    }

    // Preserve any recent TeamPlan owned by a former leader (e.g. defeated or
    // entered LastStand) before clearing non-clique houses, so 3+ ally cliques
    // hand off leadership cleanly without aborting an active Assault/Defend.
    let all_houses: Vec<InternedId> = sim.houses().order().to_vec();
    let mut orphaned_plans: Vec<(InternedId, TeamPlan)> = Vec::new();
    for &id in &all_houses {
        if let Some(plan) = sim
            .houses()
            .get(&id)
            .and_then(|h| h.vera_commander())
            .and_then(|c| c.team.plan.as_ref())
            && !cliques.iter().any(|c| c[0] == id)
        {
            orphaned_plans.push((id, plan.clone()));
        }
    }

    // Clear stale team state on any house not currently in a 2+ clique so 1v1
    // stays untouched and a sole surviving ally seamlessly returns to solo play.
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

        // Inherit a recent orphaned plan if our canonical leader just changed.
        let leader_has_plan = sim
            .houses()
            .get(&leader)
            .and_then(|h| h.vera_commander())
            .is_some_and(|c| c.team.plan.is_some());
        let inherited = sim
            .houses()
            .get(&leader)
            .and_then(|h| h.vera_commander())
            .and_then(|c| c.team.plan.clone())
            .or_else(|| {
                orphaned_plans
                    .iter()
                    .filter(|(_, p)| {
                        frame.saturating_sub(p.updated) <= REPORT_STALE_FRAMES
                            && p.assignments.iter().any(|&(m, _, _)| members.contains(&m))
                    })
                    .max_by_key(|(_, p)| p.updated)
                    .map(|(_, p)| p.clone())
            });
        // Persist leadership handoff immediately even on a non-clique-due frame
        // because the former leader's plan was just cleared above.
        if !leader_has_plan
            && let Some(ref handoff) = inherited
            && let Some(cmd) = sim.vera_commander_mut(leader)
        {
            cmd.team.plan = Some(handoff.clone());
        }

        let clique_due = members.iter().any(|id| due_owners.contains(id));
        if !clique_due {
            continue;
        }

        let previous = inherited.unwrap_or(TeamPlan {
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
                    .is_some_and(eligible_tuning)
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

fn eligible_tuning(t: &crate::rules::vera_ai::BrainTuning) -> bool {
    t.team_command && !t.turtle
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
    if other.report.army_value < 1800 || other.report.mobile_count < 3 {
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
        let spear_count = dists.len().clamp(1, SPEARHEAD_CAP);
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
/// (capped at 2.5x force) and preserves a floor of `raw_odds >= 15` so
/// hard-countered armies never suicide while 1v2 force ratios (~40%+) scale up.
pub(crate) fn team_scaled_odds(raw_odds: i64, own_value: i64, combined_value: i64) -> i64 {
    if raw_odds < 15 || own_value <= 0 || combined_value <= own_value {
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
    connected: &impl Fn((u16, u16), (u16, u16)) -> bool,
) -> Vec<TeamAssignment> {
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
        let reachable_flank = flank.filter(|&sec| connected(s.report.rally, sec));
        let assignment = if idx < SPEARHEAD_CAP {
            (TeamRole::Spearhead, Some(primary))
        } else if idx == SPEARHEAD_CAP {
            (TeamRole::Flank, Some(reachable_flank.unwrap_or(primary)))
        } else if let Some(sec) = reachable_flank {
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
        let defend_need = (anchor.report.distress_value
            - anchor.report.home_defense_value / 2)
            .max(2000);
        let mut responders: Vec<MemberSnapshot> = snapshots
            .iter()
            .copied()
            .filter(|other| {
                if !can_respond(other, &anchor, &connected) {
                    return false;
                }
                // Only count an advancing ally as a viable Responder if it will
                // actually recall under `army.rs`'s exact recall rule (or was
                // just assigned Responder and is waiting for its next think tick).
                if other.report.mode == Mode::Advance || other.report.advancing {
                    let centroid = if other.report.army_centroid == (0, 0) {
                        other.report.rally
                    } else {
                        other.report.army_centroid
                    };
                    let near =
                        distance_sq(centroid, anchor.report.distress_cell) <= 85 * 85;
                    let just_launched =
                        frame.saturating_sub(other.report.mode_frame) < 450;
                    let awaiting_recall = plan.posture == TeamPosture::Defend
                        && frame.saturating_sub(plan.since) < 90
                        && plan
                            .assignments
                            .iter()
                            .any(|&(id, role, _)| id == other.id && role == TeamRole::Responder);
                    just_launched || awaiting_recall || (defend_need >= 3000 && near)
                } else {
                    true
                }
            })
            .collect();
        // Prefer idle/gathered allies before interrupting an active advance.
        responders.sort_by_key(|other| {
            (
                other.report.mode == Mode::Advance || other.report.advancing,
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
        // Only enter alliance Defend when at least one reachable Responder can
        // actually help—never freeze unreachable/island allies with zero relief.
        let should_defend = interrupt_assault && !responders.is_empty();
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
                plan.stage_since = 0;
            }
            plan.last_distress = frame;
            plan.defend_ally = Some(anchor.id);
            plan.defend_cell = anchor.report.distress_cell;
            plan.defend_need = defend_need;
            plan.counter_window = false;
            plan.had_retreat = false;
            plan.relaxed = false;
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

    // Qualified attackers that can actually reach the primary front.
    // Island-trapped (`!land_open`) or split-land allies stay out of primary
    // unless their own target chooser already confirmed a reachable target in
    // `primary`'s cluster (e.g. walled/coastal enemy building >6 cells from
    // Normal ground).
    let reaches_primary = |r: &TeamReport| {
        r.land_open
            && primary_cluster.is_none_or(|c| {
                connected(r.rally, c.cell)
                    || r.front_ping.is_some_and(|p| {
                        distance_sq(p, c.cell) <= FRONT_CLUSTER_CELLS * FRONT_CLUSTER_CELLS
                    })
            })
    };
    let qualified: Vec<MemberSnapshot> = snapshots
        .iter()
        .copied()
        .filter(|s| {
            let r = &s.report;
            let real_wave = (r.army_value >= s.min_attack * 4 / 5 && r.mobile_count >= 3)
                || (r.army_value >= s.min_attack && r.mobile_count >= 2);
            !is_distressed(r)
                && r.mode != Mode::Retreat
                && member_rested(r, frame)
                && real_wave
                && reaches_primary(r)
        })
        .collect();
    // Members close to ready on the primary front that justify a brief staging
    // hold (and can join as a 3rd+ Flank wing alongside 2 full Spearheads).
    let staging_candidates: Vec<MemberSnapshot> = snapshots
        .iter()
        .copied()
        .filter(|s| {
            let r = &s.report;
            !is_distressed(r)
                && r.mode != Mode::Retreat
                && member_rested(r, frame)
                && r.army_value >= s.min_attack / 2
                && r.mobile_count >= 2
                && reaches_primary(r)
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
        .any(|s| s.report.army_value >= s.min_attack * 4 / 3);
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
            plan.had_retreat = false;
            plan.relaxed = false;
            let waited = frame.saturating_sub(plan.since);
            if plan.counter_window && waited >= 900 {
                plan.counter_window = false;
            }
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
            // Match solo VERA AI's opening window so early economy/factories
            // finish before committing unless combined force is overwhelming.
            if frame < 3600 && combined_ready < min_atk * 3 {
                return;
            }
            // Size primary-front combined value accurately: on split fronts
            // (3+ allies with a distinct `flank_cell`), only the SPEARHEAD_CAP
            // closest allies actually fight on `primary.cell`.
            let primary_assignments = assign_offensive_roles(
                members,
                &assault_pool,
                primary.cell,
                flank_cell,
                &connected,
            );
            let primary_ready: i64 = primary_assignments
                .iter()
                .filter(|&&(_, role, sector)| {
                    matches!(role, TeamRole::Spearhead | TeamRole::Flank)
                        && sector.is_some_and(|c| distance_sq(c, primary.cell) <= 20 * 20)
                })
                .filter_map(|&(id, _, _)| assault_pool.iter().find(|s| s.id == id))
                .map(|s| s.report.army_value)
                .sum();
            let defense_est = primary.defense.max(min_atk);
            let team_floor = if plan.counter_window || waited >= BUILDUP_TIMEOUT_FRAMES {
                min_atk * 8 / 5
            } else {
                min_atk * 2
            };
            // Evaluate combined Lanchester combat odds strictly for members
            // assigned to `primary.cell` whose scouted `front_ping` is on
            // `primary`'s base/front, scaled by `primary_ready`.
            let scaled_odds: Vec<i64> = primary_assignments
                .iter()
                .filter(|&&(_, role, sector)| {
                    matches!(role, TeamRole::Spearhead | TeamRole::Flank)
                        && sector.is_some_and(|c| distance_sq(c, primary.cell) <= 20 * 20)
                })
                .filter_map(|&(id, _, _)| assault_pool.iter().find(|s| s.id == id))
                .filter_map(|s| {
                    let ping = s.report.front_ping?;
                    (distance_sq(ping, primary.cell) <= 40 * 40).then(|| {
                        team_scaled_odds(
                            s.report.front_raw_odds,
                            s.report.army_value,
                            primary_ready,
                        )
                    })
                })
                .collect();
            let best_scaled = scaled_odds.iter().copied().max().unwrap_or(0);
            let relaxed_launch = waited >= BUILDUP_TIMEOUT_FRAMES && best_scaled >= 90;
            let combat_ok = scaled_odds.is_empty()
                || best_scaled >= 120
                || (primary_ready >= full_atk && best_scaled >= 60)
                || relaxed_launch;
            let multi_ready = assault_pool.len() >= 2
                && primary_ready >= team_floor
                && combat_ok
                && (primary_ready * 100 >= defense_est * 105
                    || primary_ready >= full_atk
                    || (waited >= BUILDUP_TIMEOUT_FRAMES
                        && primary_ready * 100 >= defense_est * 75));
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
                    || (assault_pool[0].report.army_value >= full_atk
                        && assault_pool[0].report.front_raw_odds >= 60));
            let solo_overflow = solo_combat_ok
                && (assault_pool[0].report.army_value >= full_atk / 2
                    || (waited >= 450
                        && assault_pool[0].report.army_value >= assault_pool[0].min_attack
                        && assault_pool[0].report.front_raw_odds >= 180)
                    || (waited >= 900
                        && assault_pool[0].report.army_value
                            >= assault_pool[0].min_attack * 3 / 2
                        && assault_pool[0].report.front_raw_odds >= 120)
                    || (waited >= 1200
                        && assault_pool[0].report.army_value >= assault_pool[0].min_attack
                        && assault_pool[0].report.front_raw_odds >= 150)
                    || (waited >= 1800
                        && assault_pool[0].report.ready_to_push
                        && assault_pool[0].report.army_value
                            >= assault_pool[0].min_attack * 3 / 2));

            if multi_ready || wait_for_partner || solo_overflow {
                plan.posture = TeamPosture::Stage;
                // Keep `plan.since` at the Buildup start frame so cancelled or
                // timed-out staging cycles never starve buildup timers.
                plan.stage_since = frame;
                plan.focus_cell = Some(primary.cell);
                plan.flank_cell = flank_cell;
                plan.counter_window = false;
                plan.had_retreat = false;
                plan.relaxed = relaxed_launch || (primary_ready >= full_atk && best_scaled < 120);
                let assigned_pool = if wait_for_partner {
                    &staging_candidates
                } else {
                    &assault_pool
                };
                plan.committed_value = assigned_pool.iter().map(|s| s.report.army_value).sum();
                plan.assignments = assign_offensive_roles(
                    members,
                    assigned_pool,
                    primary.cell,
                    flank_cell,
                    &connected,
                );
            }
        }
        TeamPosture::Stage => {
            let Some(primary) = primary_cluster else {
                plan.posture = TeamPosture::Buildup;
                plan.stage_since = 0;
                plan.cooldown_until = frame.saturating_add(300);
                plan.focus_cell = None;
                plan.flank_cell = None;
                plan.relaxed = false;
                plan.assignments = members
                    .iter()
                    .copied()
                    .map(|id| (id, TeamRole::Hold, None))
                    .collect();
                return;
            };
            if assault_pool.is_empty() && staging_candidates.is_empty() {
                plan.posture = TeamPosture::Buildup;
                plan.stage_since = 0;
                plan.cooldown_until = frame.saturating_add(300);
                plan.focus_cell = Some(primary.cell);
                plan.flank_cell = flank_cell;
                plan.relaxed = false;
                plan.assignments = members
                    .iter()
                    .copied()
                    .map(|id| (id, TeamRole::Hold, Some(primary.cell)))
                    .collect();
                return;
            }
            plan.focus_cell = Some(primary.cell);
            plan.flank_cell = flank_cell;
            let stage_start = if plan.stage_since > 0 {
                plan.stage_since
            } else {
                plan.since
            };
            let staged = frame.saturating_sub(stage_start);
            // Small hysteresis on solo readiness during Stage so a 1-frame odds
            // flicker (e.g. 86% -> 82%) does not cancel a committed staging hold.
            let solo_ready = assault_pool.len() == 1
                && (assault_pool[0].report.front_ping.is_none()
                    || assault_pool[0].report.front_raw_odds >= 70
                    || (assault_pool[0].report.army_value >= full_atk / 2
                        && assault_pool[0].report.front_raw_odds >= 55));
            // If a partner dropped below staging readiness during Stage and the
            // remaining ally cannot solo-break the front, cancel cleanly back
            // to Buildup after `STAGE_MIN_FRAMES` with a short cooldown—without
            // resetting `plan.since` so long-buildup escape timers don't starve.
            if staged >= STAGE_MIN_FRAMES
                && assault_pool.len() < 2
                && staging_candidates.len() < 2
                && !solo_ready
            {
                plan.posture = TeamPosture::Buildup;
                plan.stage_since = 0;
                plan.cooldown_until = frame.saturating_add(300);
                plan.relaxed = false;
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
            plan.assignments =
                assign_offensive_roles(members, pool, primary.cell, flank_cell, &connected);

            if launch_now {
                plan.posture = TeamPosture::Assault;
                plan.since = frame;
                plan.stage_since = 0;
                plan.had_retreat = false;
            } else if staged >= STAGE_MAX_FRAMES {
                // Timed out in Stage with no viable launch group: return to
                // Buildup with a cooldown so wait_for_partner cannot livelock,
                // while keeping `plan.since` intact so long buildup doesn't reset.
                plan.posture = TeamPosture::Buildup;
                plan.stage_since = 0;
                plan.cooldown_until = frame.saturating_add(300);
                plan.relaxed = false;
                plan.assignments = members
                    .iter()
                    .copied()
                    .map(|id| (id, TeamRole::Hold, Some(primary.cell)))
                    .collect();
            }
        }
        TeamPosture::Assault => {
            // Prune departed members (e.g. defeated or LastStand former leader)
            // so they never occupy SPEARHEAD_CAP slots or inflate `attackers`,
            // and ensure every current member has an assignment entry.
            plan.assignments.retain(|&(id, _, _)| members.contains(&id));
            for &id in members {
                if !plan.assignments.iter().any(|&(m, _, _)| m == id) {
                    plan.assignments.push((id, TeamRole::Hold, plan.focus_cell));
                }
            }
            let elapsed = frame.saturating_sub(plan.since);
            // Any attacker that already retreated during this Assault steps down
            // to Hold so it regroups instead of trickling back into the fight,
            // and `plan.had_retreat` persists until the Assault ends.
            for (id, role, _) in &mut plan.assignments {
                if matches!(*role, TeamRole::Spearhead | TeamRole::Flank)
                    && let Some(s) = snapshots.iter().find(|s| s.id == *id)
                    && s.report.retreat_frame >= plan.since
                    && s.report.retreat_frame > 0
                {
                    plan.had_retreat = true;
                    *role = TeamRole::Hold;
                }
            }
            // Dynamically promote a rested `Hold` ally that finished building a
            // real wave while teammates are still actively pushing, provided it
            // can actually reach the active Assault focus.
            let any_active_now = plan.assignments.iter().any(|&(id, role, _)| {
                matches!(role, TeamRole::Spearhead | TeamRole::Flank)
                    && snapshots
                        .iter()
                        .find(|s| s.id == id)
                        .is_some_and(|s| s.report.mode == Mode::Advance || s.report.advancing)
            });
            if any_active_now && elapsed < ASSAULT_MAX_FRAMES / 2 {
                let mut primary_spears = plan
                    .assignments
                    .iter()
                    .filter(|&&(_, role, sec)| {
                        role == TeamRole::Spearhead
                            && sec.is_some_and(|c| {
                                plan.focus_cell
                                    .is_some_and(|f| distance_sq(c, f) <= 20 * 20)
                            })
                    })
                    .count();
                for (id, role, sector) in &mut plan.assignments {
                    if *role != TeamRole::Hold {
                        continue;
                    }
                    let Some(s) = assault_pool.iter().find(|s| s.id == *id) else {
                        continue;
                    };
                    if s.report.retreat_frame >= plan.since && s.report.retreat_frame > 0 {
                        continue;
                    }
                    let reaches_focus = plan.focus_cell.is_none_or(|f| {
                        connected(s.report.rally, f)
                            || s.report.front_ping.is_some_and(|p| {
                                distance_sq(p, f) <= FRONT_CLUSTER_CELLS * FRONT_CLUSTER_CELLS
                            })
                    });
                    if !reaches_focus {
                        continue;
                    }
                    if primary_spears < SPEARHEAD_CAP {
                        *role = TeamRole::Spearhead;
                        *sector = plan.focus_cell.or(*sector);
                        primary_spears += 1;
                    } else {
                        let reachable_flank =
                            plan.flank_cell.filter(|&sec| connected(s.report.rally, sec));
                        *role = TeamRole::Flank;
                        *sector = reachable_flank.or(plan.focus_cell).or(*sector);
                    }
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

            // Refresh focus and assignment sectors if the old target area is
            // gone and nobody is advancing on it yet.
            if !any_advancing
                && let Some(primary) = primary_cluster
                && plan.focus_cell.is_none_or(|old| {
                    distance_sq(old, primary.cell) > FRONT_CLUSTER_CELLS * FRONT_CLUSTER_CELLS
                })
            {
                let old_focus = plan.focus_cell;
                let old_flank = plan.flank_cell;
                plan.focus_cell = Some(primary.cell);
                plan.flank_cell = flank_cell;
                for &mut (id, role, ref mut sector) in &mut plan.assignments {
                    let rally = snapshots.iter().find(|s| s.id == id).map(|s| s.report.rally);
                    let reachable_flank = flank_cell.filter(|&sec| {
                        rally.is_none_or(|r| connected(r, sec))
                    });
                    match role {
                        TeamRole::Spearhead if *sector == old_focus => {
                            *sector = Some(primary.cell);
                        }
                        TeamRole::Spearhead if old_flank.is_some() && *sector == old_flank => {
                            *sector = Some(reachable_flank.unwrap_or(primary.cell));
                        }
                        TeamRole::Flank => {
                            *sector = Some(reachable_flank.unwrap_or(primary.cell));
                        }
                        TeamRole::Hold => {
                            *sector = Some(primary.cell);
                        }
                        _ => {}
                    }
                }
            }

            let aborted_early = plan.had_retreat && !any_advancing && elapsed >= 150;
            let wave_finished = elapsed >= ASSAULT_LAUNCH_GRACE && !any_advancing;
            let timed_out = elapsed >= ASSAULT_MAX_FRAMES;

            if all_dead_or_gone || aborted_early || wave_finished || timed_out {
                plan.posture = TeamPosture::Buildup;
                plan.since = frame;
                plan.cooldown_until = frame.saturating_add(if plan.had_retreat {
                    REGROUP_COOLDOWN_REPELLED
                } else {
                    REGROUP_COOLDOWN_CLEAN
                });
                plan.had_retreat = false;
                plan.relaxed = false;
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

    // Scope `combined_value`, `attackers`, and `partner_advancing` strictly to
    // teammates attacking the SAME sector (within 20 cells) so split fronts
    // in 3v3/4v4 never cross-inflate odds or launch thresholds.
    let same_sector = |s: Option<(u16, u16)>| match (sector, s) {
        (Some(a), Some(b)) => distance_sq(a, b) <= 20 * 20,
        (None, None) => true,
        _ => false,
    };
    let front_attackers: Vec<InternedId> = plan
        .assignments
        .iter()
        .filter(|&&(_, r, s)| matches!(r, TeamRole::Spearhead | TeamRole::Flank) && same_sector(s))
        .map(|&(id, _, _)| id)
        .collect();
    let attackers = front_attackers.len();
    let combined_value = if front_attackers.is_empty() {
        plan.committed_value
    } else {
        front_attackers
            .iter()
            .filter_map(|id| snapshots.iter().find(|s| s.id == *id))
            .map(|s| s.report.army_value)
            .sum()
    };
    let partner_advancing = front_attackers.iter().any(|&id| {
        id != member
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
        let eta = |s: &MemberSnapshot| {
            s.report
                .approach_time
                .filter(|&(sector, _)| sector == target)
                .map(|(_, frames)| frames)
        };
        // Use the same clock for every member on this front. Mixing
        // estimates pairwise could make all three columns wait.
        let timed = front_attackers.iter().all(|&id| {
            snapshots
                .iter()
                .find(|s| s.id == id)
                .and_then(eta)
                .is_some()
        });
        for &id in front_attackers.iter().filter(|&&id| id != member) {
            let Some(other) = snapshots.iter().find(|s| s.id == id) else {
                continue;
            };
            let delay = if timed && let (Some(a), Some(b)) = (eta(own), eta(other)) {
                b.saturating_sub(a).saturating_sub(30)
            } else {
                let delta = isqrt(distance_sq(other.report.rally, target))
                    - isqrt(distance_sq(own.report.rally, target));
                if delta >= 18 {
                    ((delta - 10) * 7) as u32
                } else {
                    0
                }
            };
            launch_delay = launch_delay.max(delay.min(MAX_LAUNCH_DELAY));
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
        combined_value,
        attackers,
        launch_delay,
        partner_advancing,
        relaxed: plan.relaxed,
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
                approach_time: None,
                mode: Mode::Gather,
                mode_frame: 0,
                army_centroid: base,
                retreat_frame: 0,
                advancing: false,
                drop_request: None,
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
        let mut sc = snap(c, (60, 30), 6000, Some((110, 110)), 4500);
        sc.report.land_open = false;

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
        sa.report.mobile_count = 6;
        evaluate_plan(&mut plan, &members, &[sa, sb2, sc2], 4750, connected);
        assert_eq!(plan.posture, TeamPosture::Stage);
        // Isolated island ally `c` must stay Hold (never assigned to primary front).
        assert!(plan
            .assignments
            .iter()
            .any(|&(m, r, _)| m == c && r == TeamRole::Hold));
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

        // A nearer ally may have the slower column or a bridge detour.
        let mut timed = snaps;
        timed[0].report.approach_time = Some(((100, 20), 950));
        timed[1].report.approach_time = Some(((100, 20), 760));
        assert_eq!(build_brief(&plan, &timed, near).launch_delay, 0);
        assert_eq!(build_brief(&plan, &timed, far).launch_delay, 160);
        let (_, _, third, _) = make_ids();
        let mut trio = plan.clone();
        trio.assignments
            .push((third, TeamRole::Flank, Some((100, 20))));
        let mixed = [
            timed[0],
            timed[1],
            snap(third, (50, 20), 6500, Some((100, 20)), 5030),
        ];
        assert_eq!(build_brief(&trio, &mixed, far).launch_delay, 0);
        assert!(build_brief(&trio, &mixed, near).launch_delay > 0);
        timed[0].report.approach_time = Some(((100, 20), 2000));
        assert_eq!(
            build_brief(&plan, &timed, far).launch_delay,
            MAX_LAUNCH_DELAY
        );
        timed[0].report.approach_time = Some(((20, 20), 950));
        assert_eq!(build_brief(&plan, &timed, far).launch_delay, 0);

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
        sa.report.front_raw_odds = 12;
        sb.report.front_raw_odds = 10;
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
        // Verify Lanchester combined-odds scaling keeps hard-counter floor (< 15%)
        // while properly crediting 2v1 / 3v1 allied mass.
        assert_eq!(team_scaled_odds(12, 5000, 12000), 12);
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
        assert!(coordinate(&mut sim, &rules, 90, &[a, b]).is_empty());

        // Seat both as VERA AI commanders, reset alliances, verify unallied (1v1) stays empty.
        sim.house_alliances_mut_for_test().clear();
        {
            let house = sim.houses_mut_for_test().get_mut(&a).unwrap();
            house.set_is_human_for_test(false);
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.play_ai_profile(AiProfile::Adaptive, &rules, 1, 0);
        }
        let briefs = coordinate(&mut sim, &rules, 100, &[a, b]);
        assert!(briefs.is_empty());
        assert_eq!(sim.houses()[&a].vera_commander().unwrap().team, TeamCoordState::default());
        assert_eq!(sim.houses()[&b].vera_commander().unwrap().team, TeamCoordState::default());

        // One-way alliance: still inactive.
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
        assert!(coordinate(&mut sim, &rules, 130, &[a, b]).is_empty());

        assert!(crate::sim::commander_bridge::strike_partners(&sim,&rules,a).is_empty());
        // Mutual alliance: activates with exactly ONE canonical plan owner.
        sim.house_alliances_mut_for_test()
            .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
        assert_eq!(crate::sim::commander_bridge::strike_partners(&sim,&rules,a),vec![b]);
        // Calling coordinate when no clique member is due does not evaluate or emit briefs.
        assert!(coordinate(&mut sim, &rules, 155, &[]).is_empty());
        let briefs = coordinate(&mut sim, &rules, 160, &[a]);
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
        assert!(coordinate(&mut sim, &rules, 175, &[a, b]).is_empty());
        assert!(sim.houses()[&a].vera_commander().unwrap().team.plan.is_none());

        // Restore Adaptive and test LastStand exit clears sole survivor's team state.
        {
            let house = sim.houses_mut_for_test().get_mut(&b).unwrap();
            house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
        }
        assert_eq!(coordinate(&mut sim, &rules, 180, &[a, b]).len(), 2);
        sim.vera_commander_mut(b).unwrap().army.strategy.approach = Approach::LastStand;
        let briefs = coordinate(&mut sim, &rules, 190, &[a, b]);
        assert!(briefs.is_empty());
        assert!(sim.houses()[&a].vera_commander().unwrap().team.plan.is_none());
        assert!(sim.houses()[&a].vera_commander().unwrap().team.report.is_none());
    }

    #[test]
    fn split_front_briefs_isolate_combined_value_attackers_and_partner_advancing() {
        let (a, b, c, _) = make_ids();
        let members = [a, b, c];
        let plan = TeamPlan {
            posture: TeamPosture::Assault,
            since: 5000,
            focus_cell: Some((100, 30)),
            flank_cell: Some((95, 95)),
            committed_value: 19500,
            assignments: vec![
                (a, TeamRole::Spearhead, Some((100, 30))),
                (b, TeamRole::Spearhead, Some((100, 30))),
                (c, TeamRole::Flank, Some((95, 95))),
            ],
            ..Default::default()
        };
        let mut sa = snap(a, (20, 20), 6500, Some((100, 30)), 5030);
        sa.report.mode = Mode::Advance;
        sa.report.advancing = true;
        let sb = snap(b, (25, 35), 6000, Some((100, 30)), 5030);
        let sc = snap(c, (20, 85), 7000, Some((95, 95)), 5030);
        let snaps = [sa, sb, sc];

        let brief_b = build_brief(&plan, &snaps, b);
        assert_eq!(brief_b.attackers, 2);
        assert_eq!(brief_b.combined_value, 12500);
        assert!(brief_b.partner_advancing);

        // Flank ally on distinct secondary front sees only its own force, never
        // the Spearhead pair's combined value or partner_advancing flag.
        let brief_c = build_brief(&plan, &snaps, c);
        assert_eq!(brief_c.attackers, 1);
        assert_eq!(brief_c.combined_value, 7000);
        assert!(!brief_c.partner_advancing);
        assert_eq!(brief_c.launch_delay, 0);

        // During Buildup, a secondary-front ally's high raw odds must not inflate
        // primary-front launch odds when the two Spearheads are hard-countered.
        let mut buildup = TeamPlan {
            posture: TeamPosture::Buildup,
            since: 1000,
            ..Default::default()
        };
        let mut ba = snap(a, (20, 20), 6000, Some((100, 30)), 4000);
        let mut bb = snap(b, (25, 35), 6000, Some((102, 32)), 4000);
        let mut bc = snap(c, (20, 85), 6000, Some((95, 95)), 4000);
        ba.report.front_raw_odds = 12;
        bb.report.front_raw_odds = 10;
        bc.report.front_raw_odds = 200;
        evaluate_plan(&mut buildup, &members, &[ba, bb, bc], 4000, |_, _| true);
        assert_eq!(buildup.posture, TeamPosture::Buildup);
    }

    #[test]
    fn stage_timeout_sets_cooldown_and_prevents_livelock() {
        let (a, b, _, _) = make_ids();
        let members = [a, b];
        let mut plan = TeamPlan {
            posture: TeamPosture::Buildup,
            since: 1000,
            ..Default::default()
        };
        let mut sa = snap(a, (20, 20), 6800, Some((100, 100)), 4000);
        sa.report.front_raw_odds = 60;
        let mut sb = snap(b, (25, 40), 4000, Some((102, 98)), 4000);
        sb.report.front_raw_odds = 50;
        sb.report.ready_to_push = false;
        // Enters Stage via wait_for_partner (`a` full, `b` >= 2/3 min_attack).
        // `plan.since` must remain at the Buildup start frame (1000) while
        // `plan.stage_since` tracks Stage duration (4000).
        evaluate_plan(&mut plan, &members, &[sa, sb], 4000, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Stage);
        assert_eq!(plan.since, 1000);
        assert_eq!(plan.stage_since, 4000);

        // At STAGE_MAX_FRAMES with `b` still not full-ready and `a` unable to
        // solo-break (raw_odds = 60 < 70), Stage cancels to Buildup with cooldown
        // and keeps `plan.since == 1000` so buildup age never starves.
        let t_out = 4000 + STAGE_MAX_FRAMES;
        sa.report.frame = t_out;
        sb.report.frame = t_out;
        evaluate_plan(&mut plan, &members, &[sa, sb], t_out, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Buildup);
        assert_eq!(plan.since, 1000);
        assert_eq!(plan.stage_since, 0);
        assert!(plan.cooldown_until > t_out);

        // Next evaluation inside cooldown stays in Buildup (no Stage<->Buildup livelock).
        sa.report.frame = t_out + 30;
        sb.report.frame = t_out + 30;
        evaluate_plan(&mut plan, &members, &[sa, sb], t_out + 30, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Buildup);

        // After cooldown expires, re-entering Stage STILL preserves original
        // `plan.since == 1000` so `waited` continues advancing past 2400+.
        let after_cd = plan.cooldown_until + 30;
        sa.report.frame = after_cd;
        sb.report.frame = after_cd;
        evaluate_plan(&mut plan, &members, &[sa, sb], after_cd, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Stage);
        assert_eq!(plan.since, 1000);
        assert_eq!(plan.stage_since, after_cd);
    }

    #[test]
    fn assault_retreat_persists_had_retreat_and_refreshes_assignment_sectors() {
        let (a, b, _, _) = make_ids();
        let members = [a, b];
        let mut plan = TeamPlan {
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
        let mut sa = snap(a, (20, 20), 6000, Some((100, 100)), 5090);
        sa.report.mode = Mode::Advance;
        sa.report.advancing = true;
        let mut sb = snap(b, (25, 40), 5500, Some((100, 100)), 5090);
        sb.report.retreat_frame = 5070;
        // Before elapsed >= 150, `b` steps down to Hold and `had_retreat` latches.
        evaluate_plan(&mut plan, &members, &[sa, sb], 5090, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Assault);
        assert!(plan.had_retreat);
        assert!(plan.assignments.contains(&(b, TeamRole::Hold, Some((100, 100)))));

        // Once `a` stops advancing after elapsed >= 150, persisted `had_retreat`
        // aborts early with REGROUP_COOLDOWN_REPELLED (even though `b` is already Hold).
        sa.report.frame = 5180;
        sa.report.mode = Mode::Gather;
        sa.report.advancing = false;
        sb.report.frame = 5180;
        evaluate_plan(&mut plan, &members, &[sa, sb], 5180, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Buildup);
        assert_eq!(plan.cooldown_until, 5180 + REGROUP_COOLDOWN_REPELLED);
        assert!(!plan.had_retreat);

        // Mid-Assault dynamic promotion + departed-leader pruning: a former
        // leader no longer in `members` is pruned from `assignments` so it
        // doesn't occupy a SPEARHEAD_CAP slot, letting rested `b2` promote to
        // Spearhead while retreated `c2` stays Hold.
        let (gone, a2, b2, c2) = make_ids();
        let mut promote = TeamPlan {
            posture: TeamPosture::Assault,
            since: 5000,
            focus_cell: Some((100, 100)),
            committed_value: 12000,
            assignments: vec![
                (gone, TeamRole::Spearhead, Some((100, 100))),
                (a2, TeamRole::Spearhead, Some((100, 100))),
                (b2, TeamRole::Hold, Some((100, 100))),
                (c2, TeamRole::Hold, Some((100, 100))),
            ],
            ..Default::default()
        };
        let mut pa = snap(a2, (20, 20), 6500, Some((100, 100)), 5300);
        pa.report.mode = Mode::Advance;
        pa.report.advancing = true;
        let pb = snap(b2, (25, 40), 6000, Some((100, 100)), 5300);
        let mut pc = snap(c2, (30, 50), 6000, Some((100, 100)), 5300);
        pc.report.retreat_frame = 5100;
        evaluate_plan(&mut promote, &[a2, b2, c2], &[pa, pb, pc], 5300, |_, _| true);
        assert_eq!(promote.posture, TeamPosture::Assault);
        assert!(!promote.assignments.iter().any(|&(id, _, _)| id == gone));
        assert!(promote
            .assignments
            .contains(&(b2, TeamRole::Spearhead, Some((100, 100)))));
        assert!(promote
            .assignments
            .contains(&(c2, TeamRole::Hold, Some((100, 100)))));

        // Separately, when focus shifts > FRONT_CLUSTER_CELLS before anyone
        // advances during Assault (including 4-ally split fronts), assignment
        // sectors refresh cleanly across Spearhead, secondary Spearhead, and Hold.
        let (f1, f2, f3, f4) = make_ids();
        let mut refresh = TeamPlan {
            posture: TeamPosture::Assault,
            since: 6000,
            focus_cell: Some((40, 40)),
            flank_cell: Some((40, 110)),
            committed_value: 24000,
            assignments: vec![
                (f1, TeamRole::Spearhead, Some((40, 40))),
                (f2, TeamRole::Hold, Some((40, 40))),
                (f3, TeamRole::Flank, Some((40, 110))),
                (f4, TeamRole::Spearhead, Some((40, 110))),
            ],
            ..Default::default()
        };
        let mut r1 = snap(f1, (20, 20), 6000, Some((110, 110)), 6060);
        r1.report.alt_front_ping = Some((110, 30));
        let r2 = snap(f2, (25, 40), 6000, Some((112, 108)), 6060);
        let r3 = snap(f3, (25, 60), 6000, Some((110, 110)), 6060);
        let r4 = snap(f4, (25, 80), 6000, Some((110, 110)), 6060);
        evaluate_plan(
            &mut refresh,
            &[f1, f2, f3, f4],
            &[r1, r2, r3, r4],
            6060,
            |_, _| true,
        );
        assert_eq!(refresh.posture, TeamPosture::Assault);
        assert_eq!(refresh.focus_cell, Some((110, 110)));
        assert_eq!(refresh.flank_cell, Some((110, 30)));
        assert!(refresh.assignments.contains(&(f1, TeamRole::Spearhead, Some((110, 110)))));
        assert!(refresh.assignments.contains(&(f2, TeamRole::Hold, Some((110, 110)))));
        assert!(refresh.assignments.contains(&(f3, TeamRole::Flank, Some((110, 30)))));
        assert!(refresh.assignments.contains(&(f4, TeamRole::Spearhead, Some((110, 30)))));
    }

    #[test]
    fn defend_skips_when_unreachable_and_prefers_idle_responder_over_advancing() {
        let (a, b, c, _) = make_ids();
        let mut plan = TeamPlan {
            posture: TeamPosture::Buildup,
            since: 1000,
            ..Default::default()
        };
        let mut sa = snap(a, (20, 20), 2000, Some((100, 100)), 4500);
        sa.report.distress_value = 4000;
        sa.report.home_defense_value = 2000;
        sa.report.distress_cell = (22, 22);
        let sb = snap(b, (40, 22), 5500, Some((100, 100)), 4500);

        // When no ally can ground-reach the distressed anchor, do NOT enter Defend.
        evaluate_plan(&mut plan, &[a, b], &[sa, sb], 4500, |_, _| false);
        assert_eq!(plan.posture, TeamPosture::Buildup);

        // Ally with only 2 mobile units cannot satisfy `reinforce_team`'s 3-unit
        // dispatch floor, so do NOT enter a zero-relief Defend.
        let mut sb_two = sb;
        sb_two.report.mobile_count = 2;
        evaluate_plan(&mut plan, &[a, b], &[sa, sb_two], 4500, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Buildup);

        // Advancing ally whose home rally is nearby but whose wave centroid is
        // > 85 cells away and `mode_frame` is old (>= 450f) will not recall, so
        // do NOT count it as a phantom Responder.
        let mut sb_far_wave = sb;
        sb_far_wave.report.mode = Mode::Advance;
        sb_far_wave.report.advancing = true;
        sb_far_wave.report.mode_frame = 3800;
        sb_far_wave.report.army_centroid = (120, 120);
        evaluate_plan(&mut plan, &[a, b], &[sa, sb_far_wave], 4500, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Buildup);

        // With 3 allies where closer `b` is advancing (even if recallable) and
        // farther `c` is idle at home, prefer idle `c` as the single Responder.
        let mut sb_adv = sb;
        sb_adv.report.mode = Mode::Advance;
        sb_adv.report.advancing = true;
        sb_adv.report.mode_frame = 4300;
        sb_adv.report.army_centroid = (40, 22);
        let sc_idle = snap(c, (60, 22), 5500, Some((100, 100)), 4500);
        evaluate_plan(
            &mut plan,
            &[a, b, c],
            &[sa, sb_adv, sc_idle],
            4500,
            |_, _| true,
        );
        assert_eq!(plan.posture, TeamPosture::Defend);
        assert!(plan
            .assignments
            .contains(&(c, TeamRole::Responder, Some((22, 22)))));
        assert!(plan
            .assignments
            .iter()
            .any(|&(id, role, _)| id == b && role == TeamRole::Hold));
    }

    #[test]
    fn unreachable_island_ally_cannot_inflate_primary_assault_odds() {
        let (a, b, _, _) = make_ids();
        let members = [a, b];
        let mut plan = TeamPlan {
            posture: TeamPosture::Buildup,
            since: 1000,
            ..Default::default()
        };
        let mut sa = snap(a, (20, 20), 6000, Some((100, 100)), 4000);
        sa.report.front_raw_odds = 55;
        let mut sb = snap(b, (20, 80), 9000, Some((100, 100)), 4000);
        sb.report.front_raw_odds = 55;

        // `b` is on a disconnected landmass with no target near primary (100, 100):
        // must be excluded so `a` does not launch a hopeless solo wave expecting `b`.
        sb.report.front_ping = None;
        let connected = |from: (u16, u16), to: (u16, u16)| !(from == (20, 80) && to == (100, 100));
        evaluate_plan(&mut plan, &members, &[sa, sb], 4000, connected);
        assert_eq!(plan.posture, TeamPosture::Buildup);

        // Same if `b` reports `land_open == false` (island), even with a ping.
        sb.report.front_ping = Some((100, 100));
        sb.report.land_open = false;
        evaluate_plan(&mut plan, &members, &[sa, sb], 4000, |_, _| true);
        assert_eq!(plan.posture, TeamPosture::Buildup);
    }

    #[test]
    fn clique_exclusions_and_three_ally_leader_handoff_preserve_live_plan() {
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        use crate::sim::house_state::{HouseDifficulty, HouseState};
        use vera20k_wasm_ext_abi::{DOMAIN_FORCES, Status};

        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[General]\nVeraAI=yes\n\
             [Countries]\n0=Americans\n1=Russians\n2=French\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 29);
        let c = sim.interner_mut_for_test().intern("French");
        let mut french = HouseState::new(c, 2, None, false, 0, 10);
        french.set_difficulty_for_test(HouseDifficulty::Hard);
        french.set_current_iq_for_test(rules.general.max_iq_levels);
        sim.houses_mut_for_test().register(french);

        let a = sim.interner().get("Americans").unwrap();
        let b = sim.interner().get("Russians").unwrap();
        for (slot, id) in [a, b, c].into_iter().enumerate() {
            let house = sim.houses_mut_for_test().get_mut(&id).unwrap();
            house.set_is_human_for_test(false);
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.play_ai_profile(AiProfile::Adaptive, &rules, slot as i32, 0);
        }

        // Non-transitive alliance: A<->B and B<->C, but A is NOT allied with C.
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
        sim.house_alliances_mut_for_test()
            .insert("RUSSIANS".into(), ["AMERICANS".into(), "FRENCH".into()].into());
        sim.house_alliances_mut_for_test()
            .insert("FRENCH".into(), ["RUSSIANS".into()].into());
        let briefs = coordinate(&mut sim, &rules, 100, &[a, b, c]);
        assert_eq!(briefs.len(), 2);
        assert!(briefs.contains_key(&b));
        assert!(briefs.contains_key(&a) ^ briefs.contains_key(&c));

        // Full 3-way mutual alliance: leader is sim.houses().order()[0] (Russians).
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["RUSSIANS".into(), "FRENCH".into()].into());
        sim.house_alliances_mut_for_test()
            .insert("FRENCH".into(), ["RUSSIANS".into(), "AMERICANS".into()].into());
        assert_eq!(coordinate(&mut sim, &rules, 200, &[a, b, c]).len(), 3);
        let leader = sim.houses().order()[0];
        let next_leader = sim.houses().order()[1];
        assert_eq!(leader, b);
        assert!(sim.houses()[&leader].vera_commander().unwrap().team.plan.is_some());

        // Seed an active Assault plan on the canonical leader.
        let seeded = TeamPlan {
            posture: TeamPosture::Assault,
            since: 4000,
            updated: 4050,
            focus_cell: Some((90, 90)),
            committed_value: 15000,
            assignments: vec![
                (b, TeamRole::Spearhead, Some((90, 90))),
                (a, TeamRole::Spearhead, Some((90, 90))),
                (c, TeamRole::Flank, Some((90, 90))),
            ],
            ..Default::default()
        };
        sim.vera_commander_mut(leader).unwrap().team.plan = Some(seeded.clone());

        // Former leader enters LastStand; even on a non-clique-due frame
        // (`due_owners = []`), leadership hands off cleanly without dropping the plan.
        sim.vera_commander_mut(leader)
            .unwrap()
            .army
            .strategy
            .approach = Approach::LastStand;
        assert!(coordinate(&mut sim, &rules, 4080, &[]).is_empty());
        assert!(sim.houses()[&leader].vera_commander().unwrap().team.plan.is_none());
        let handed = sim.houses()[&next_leader]
            .vera_commander()
            .unwrap()
            .team
            .plan
            .as_ref()
            .expect("new canonical leader must inherit active TeamPlan");
        assert_eq!(handed.posture, TeamPosture::Assault);
        assert_eq!(handed.since, 4000);
        assert_eq!(handed.focus_cell, Some((90, 90)));

        // DOMAIN_FORCES WASM module claim excludes a house from coordination,
        // leaving only one eligible ally and deactivating the clique.
        assert_eq!(
            sim.claim_for_test("French", DOMAIN_FORCES as u8, &rules),
            Status::Ok
        );
        assert!(coordinate(&mut sim, &rules, 4100, &[a, c]).is_empty());
        assert!(sim.houses()[&next_leader]
            .vera_commander()
            .unwrap()
            .team
            .plan
            .is_none());

        // Stock Vera profile (`TeamCommand=no`) excludes allies from team
        // coordination, and `eligible_tuning` enforces `team_command && !turtle`.
        use crate::rules::vera_ai::BrainTuning;
        sim.vera_commander_mut(leader)
            .unwrap()
            .army
            .strategy
            .approach = Approach::Develop;
        for (slot, id) in [a, b].into_iter().enumerate() {
            sim.houses_mut_for_test()
                .get_mut(&id)
                .unwrap()
                .play_ai_profile(AiProfile::Vera, &rules, slot as i32, 0);
        }
        assert!(coordinate(&mut sim, &rules, 4110, &[a, b]).is_empty());
        assert!(!eligible_tuning(&BrainTuning {
            team_command: false,
            turtle: false,
            ..BrainTuning::default()
        }));
        assert!(!eligible_tuning(&BrainTuning {
            team_command: true,
            turtle: true,
            ..BrainTuning::default()
        }));
        assert!(eligible_tuning(&BrainTuning {
            team_command: true,
            turtle: false,
            ..BrainTuning::default()
        }));
    }

    #[test]
    fn run_vera_commanders_preserves_and_hands_off_plan_when_leader_enters_last_stand() {
        use crate::run_vera_commanders;
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        use crate::sim::commander_state::Remembered;
        use crate::sim::house_state::{HouseDifficulty, HouseState, MatchStatistics};
        use crate::sim::world::FrameEffects;

        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[General]\nVeraAI=yes\n\
             [Countries]\n0=Americans\n1=Russians\n2=French\n3=Germans\n\
             [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Gun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
             [InfantryTypes]\n0=E1\n\
             [E1]\nStrength=125\nCost=200\nSpeed=4\nSight=6\nOwner=Americans,Russians,French,Germans\nPrimary=Gun\n\
             [VehicleTypes]\n0=HTNK\n\
             [HTNK]\nStrength=400\nCost=1000\nSpeed=6\nSight=6\nOwner=Germans\nPrimary=Gun\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 31);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let c = sim.interner_mut_for_test().intern("French");
        let enemy = sim.interner_mut_for_test().intern("Germans");
        for (slot, id) in [(2u8, c), (3u8, enemy)] {
            let mut house = HouseState::new(id, slot, None, false, 0, 10);
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.set_current_iq_for_test(rules.general.max_iq_levels);
            sim.houses_mut_for_test().register(house);
        }

        let a = sim.interner().get("Americans").unwrap();
        let b = sim.interner().get("Russians").unwrap();
        for (slot, id) in [a, b, c].into_iter().enumerate() {
            let house = sim.houses_mut_for_test().get_mut(&id).unwrap();
            house.set_is_human_for_test(false);
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.play_ai_profile(AiProfile::Adaptive, &rules, slot as i32, 0);
        }
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["RUSSIANS".into(), "FRENCH".into()].into());
        sim.house_alliances_mut_for_test()
            .insert("RUSSIANS".into(), ["AMERICANS".into(), "FRENCH".into()].into());
        sim.house_alliances_mut_for_test()
            .insert("FRENCH".into(), ["AMERICANS".into(), "RUSSIANS".into()].into());

        // `leader` (`Russians`) has no yard/factories, 1 E1, prior building losses,
        // a remembered enemy HTNK (> own force), and collapse_since already elapsed.
        let leader = sim.houses().order()[0];
        let next_leader = sim.houses().order()[1];
        assert_eq!(leader, b);
        let _e1 = sim
            .spawn_object("E1", "Russians", 4, 4, 0, &rules)
            .unwrap();
        let htnk = sim
            .spawn_object("HTNK", "Germans", 20, 20, 0, &rules)
            .unwrap();
        let htnk_ty = sim.interner().get("HTNK").unwrap();
        sim.houses_mut_for_test()
            .get_mut(&leader)
            .unwrap()
            .set_stats_for_test(MatchStatistics::from_totals_for_test(0, 0, 0, 2, 0));

        let seeded = TeamPlan {
            posture: TeamPosture::Assault,
            since: 2150,
            updated: 2170,
            focus_cell: Some((20, 20)),
            committed_value: 15000,
            assignments: vec![
                (b, TeamRole::Spearhead, Some((20, 20))),
                (a, TeamRole::Spearhead, Some((20, 20))),
                (c, TeamRole::Flank, Some((20, 20))),
            ],
            ..Default::default()
        };
        {
            let cmd = sim.vera_commander_mut(leader).unwrap();
            cmd.next_think = 2200;
            cmd.army.strategy.collapse_since = Some(1900);
            cmd.memory.objects.insert(
                htnk,
                Remembered {
                    owner: enemy,
                    type_id: htnk_ty,
                    cell: (20, 20),
                    hp: 400,
                    seen: 2100,
                    building: false,
                    lost: false,
                    cargo: Vec::new(),
                },
            );
            cmd.team.plan = Some(seeded);
        }
        {
            let cmd_a = sim.vera_commander_mut(a).unwrap();
            cmd_a.next_think = 2300;
            cmd_a.team.report = Some(snap(a, (6, 6), 6000, Some((20, 20)), 2180).report);
        }
        {
            let cmd_c = sim.vera_commander_mut(c).unwrap();
            cmd_c.next_think = 2300;
            cmd_c.team.report = Some(snap(c, (8, 8), 6000, Some((20, 20)), 2180).report);
        }

        // Tick 2200: leader thinks, transitions into LastStand inside think_with_cache.
        // Its team.report clears immediately, while its owned team.plan stays intact
        // for handoff on the next coordinator tick.
        sim.session_mut_for_test().set_binary_frame_for_test(2200);
        run_vera_commanders(&mut sim, &rules, &mut FrameEffects::default());
        let after_collapse = sim.houses()[&leader].vera_commander().unwrap();
        assert_eq!(after_collapse.army.strategy.approach, Approach::LastStand);
        assert!(after_collapse.team.report.is_none());
        assert!(
            after_collapse.team.plan.is_some(),
            "LastStand transition must preserve owned team.plan for next-tick handoff"
        );

        // Tick 2300: remaining allies think; team::coordinate hands off the live
        // Assault plan to next_leader, prunes leader, and clears leader's team state.
        sim.session_mut_for_test().set_binary_frame_for_test(2300);
        run_vera_commanders(&mut sim, &rules, &mut FrameEffects::default());
        assert!(sim.houses()[&leader].vera_commander().unwrap().team.plan.is_none());
        let handed = sim.houses()[&next_leader]
            .vera_commander()
            .unwrap()
            .team
            .plan
            .as_ref()
            .expect("next canonical leader must inherit active Assault plan");
        assert_eq!(handed.posture, TeamPosture::Assault);
        assert_eq!(handed.focus_cell, Some((20, 20)));
        assert!(!handed.assignments.iter().any(|&(id, _, _)| id == leader));
    }

    #[test]
    fn team_coord_state_snapshot_roundtrip_and_legacy_serde_compat() {
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        use crate::sim::commander_state::{CommanderState, TeamCoordState};
        use crate::sim::house_state::HouseDifficulty;
        use crate::sim::snapshot::GameSnapshot;

        // Legacy CommanderState JSON lacking the `team` field deserializes cleanly.
        let mut json = serde_json::to_value(CommanderState::default()).unwrap();
        json.as_object_mut().unwrap().remove("team");
        let legacy: CommanderState = serde_json::from_value(json).unwrap();
        assert_eq!(legacy.team, TeamCoordState::default());

        // Populated TeamCoordState roundtrips identically through GameSnapshot.
        crate::test_fixture::on_game_stack(|| {
            let rules = RuleSet::from_ini(&clear_ground_ini(
                "[General]\nVeraAI=yes\n[Countries]\n0=Americans\n1=Russians\n",
            ))
            .unwrap();
            let mut sim = rival_arena(&rules, 31);
            sim.intern_rule_type_ids(&rules);
            sim.resolve_type_handles(&rules);
            let a = sim.interner().get("Americans").unwrap();
            let b = sim.interner().get("Russians").unwrap();
            for (slot, id) in [a, b].into_iter().enumerate() {
                let house = sim.houses_mut_for_test().get_mut(&id).unwrap();
                house.set_is_human_for_test(false);
                house.set_difficulty_for_test(HouseDifficulty::Hard);
                house.play_ai_profile(AiProfile::Adaptive, &rules, slot as i32, 0);
            }
            let populated = TeamCoordState {
                report: Some(TeamReport {
                    frame: 4200,
                    base: (12, 14),
                    rally: (16, 18),
                    army_value: 7200,
                    mobile_count: 8,
                    ready_to_push: true,
                    land_open: true,
                    distress_value: 3200,
                    home_defense_value: 2500,
                    distress_cell: (13, 15),
                    front_ping: Some((26, 26)),
                    alt_front_ping: Some((26, 8)),
                    front_defense: 4800,
                    front_raw_odds: 95,
                    front_score: 1200,
                    approach_time: Some(((26, 26), 425)),
                    mode: Mode::Gather,
                    mode_frame: 3800,
                    army_centroid: (16, 18),
                    retreat_frame: 3600,
                    advancing: false,
                drop_request: None,
                }),
                plan: Some(TeamPlan {
                    posture: TeamPosture::Defend,
                    since: 4150,
                    stage_since: 0,
                    updated: 4200,
                    last_distress: 4200,
                    focus_cell: Some((26, 26)),
                    flank_cell: Some((26, 8)),
                    defend_ally: Some(a),
                    defend_cell: (13, 15),
                    defend_need: 2950,
                    committed_value: 6800,
                    assignments: vec![
                        (a, TeamRole::Anchor, Some((13, 15))),
                        (b, TeamRole::Responder, Some((13, 15))),
                    ],
                    cooldown_until: 4500,
                    counter_window: true,
                    had_retreat: true,
                    relaxed: true,
                }),
            };
            sim.vera_commander_mut(b).unwrap().team = populated.clone();

            let bytes = GameSnapshot::save_validated(&sim, 1, 2, "team_coord", 0);
            let restored = GameSnapshot::load(&bytes)
                .unwrap()
                .restore_references_for_test()
                .unwrap();
            assert_eq!(
                restored.houses()[&b].vera_commander().unwrap().team,
                populated
            );
        });
    }
}
