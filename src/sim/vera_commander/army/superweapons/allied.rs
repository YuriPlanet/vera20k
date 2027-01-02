//! Coordinate stock launches through ordinary player commands. Allies
//! advertise readiness. Each commander scores targets from its own survey.
use super::grid::inside;
use super::*;
use crate::sim::commander_bridge::strike_partners;
type Cell = (u16, u16);
type OptionScore = (i64, Cell);

const DROP_WAIT: u32 = 900;
const SALVO_WAIT: u32 = 450;

// A partner losing power, changing targets or losing a launcher must not
// turn a short reservation into an indefinite hold.
fn reserve(start: &mut Option<u32>, now: u32, limit: u32, useful: bool) -> bool {
    useful && now.saturating_sub(*start.get_or_insert(now)) < limit
}

fn urgent(view: &View) -> bool {
    view.contacts()
        .any(|e| e.kind.fights() && distance_sq(e.cell, view.base_center) <= 16 * 16)
}

pub(super) fn await_curtain(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &mut ArmyState,
) -> bool {
    let allies = strike_partners(sim, rules, view.owner);
    let (ready, soon, _) = partner_timing(sim, rules, &allies, SuperWeaponKind::IronCurtain);
    reserve(
        &mut state.pair_wait[1],
        view.frame,
        DROP_WAIT,
        !ready && soon && !urgent(view),
    )
}

fn partner_timing(
    sim: &Simulation,
    rules: &RuleSet,
    allies: &[InternedId],
    kind: SuperWeaponKind,
) -> (bool, bool, bool) {
    let frame = sim.session().binary_frame() as i32;
    let (mut ready, mut soon, mut fired) = (false, false, false);
    for &owner in allies {
        let Some(list) = sim.super_weapons().get(&owner) else {
            continue;
        };
        for name in &rules.super_weapon_order {
            if !rules
                .super_weapon(name)
                .is_some_and(|s| s.kind == kind && !s.use_charge_drain)
            {
                continue;
            }
            let Some(sw) = sim.interner().get(name).and_then(|id| list.get(&id)) else {
                continue;
            };
            if !sw.is_active() || sw.is_suspended() {
                continue;
            }
            ready |= sw.is_ready();
            let window = if matches!(
                kind,
                SuperWeaponKind::ChronoSphere | SuperWeaponKind::IronCurtain
            ) {
                DROP_WAIT
            } else {
                SALVO_WAIT
            };
            soon |= !sw.is_ready() && (1..=window as i32).contains(&sw.charge_remaining(frame));
            fired |= !sw.is_ready()
                && sw.charge_start_tick() > 0
                && (0..=150).contains(&frame.saturating_sub(sw.charge_start_tick()));
        }
    }
    (ready, soon, fired)
}

fn split_target(earlier: usize, paired_with_missile: bool) -> bool {
    (earlier + usize::from(paired_with_missile)) % 2 == 1
}

fn select(mut candidates: Vec<OptionScore>, split: bool) -> Option<Cell> {
    candidates.sort_by_key(|&(v, c)| (std::cmp::Reverse(v), c));
    let &(value, best) = candidates.first()?;
    if split
        && let Some(&(_, other)) = candidates
            .iter()
            .find(|&&(v, c)| distance_sq(c, best) > 14 * 14 && v * 10 >= value * 7)
    {
        return Some(other);
    }
    Some(best)
}

pub(super) fn bombard(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    use SuperWeaponKind::{LightningStorm, MultiMissile};
    let ready = [MultiMissile, LightningStorm]
        .map(|kind| find_ready_super(sim, rules, view.owner, kind).map(|(id, _)| id));
    for (i, weapon) in ready.iter().enumerate() {
        if weapon.is_none() {
            state.pair_wait[i + 2] = None;
        }
    }
    if ready == [None, None] {
        return;
    }
    let partners = strike_partners(sim, rules, view.owner);
    if partners.is_empty() {
        return;
    }
    let front = partners
        .iter()
        .copied()
        .chain([view.owner])
        .find_map(|id| {
            let plan = sim
                .houses()
                .get(&id)?
                .vera_commander()?
                .team
                .plan
                .as_ref()?;
            matches!(
                plan.posture,
                crate::sim::commander_state::TeamPosture::Stage
                    | crate::sim::commander_state::TeamPosture::Assault
            )
            .then_some(plan.focus_cell)
            .flatten()
        })
        .or_else(|| (state.mode == Mode::Advance).then_some(state.target_cell));
    let sites: Vec<_> = view
        .contacts()
        .filter(|e| e.kind.building() && !e.invulnerable)
        .filter_map(|e| {
            let ty = sim.interner().object_type(e.type_id, rules)?;
            if ty.wall || ty.cost <= 0 {
                return None;
            }
            let economy =
                ty.refinery || ty.ore_purifier || ty.factory_plant || ty.construction_yard;
            let breach =
                ty.is_base_defense && front.is_some_and(|f| distance_sq(f, e.cell) <= 16 * 16);
            Some((
                e.cell,
                i64::from(ty.cost)
                    + if breach {
                        4000
                    } else if economy {
                        1500
                    } else {
                        0
                    },
            ))
        })
        .collect();
    let candidates: Vec<_> = sites
        .iter()
        .filter(|&&(c, _)| {
            !view.own.iter().any(|u| distance_sq(c, u.cell) <= 10 * 10)
                && !view
                    .allies
                    .iter()
                    .any(|u| distance_sq(c, u.cell) <= 10 * 10)
        })
        .map(|&(c, _)| {
            (
                sites
                    .iter()
                    .filter(|&&(p, _)| distance_sq(c, p) <= 5 * 5)
                    .map(|&(_, v)| v)
                    .sum(),
                c,
            )
        })
        .collect();
    let best = select(candidates.clone(), false);
    // Prefer a double hit on an intact, valuable structure. For soft
    // clusters keep the option of covering two comparable districts.
    let hard = best.is_some_and(|c| {
        view.contacts().any(|e| {
            e.kind.building()
                && !e.invulnerable
                && distance_sq(c, e.cell) <= 4
                && e.hp >= 800
                && sites.iter().any(|&(s, w)| s == e.cell && w >= 2000)
        })
    });
    let valuable = hard || candidates.iter().any(|&(score, _)| score >= 5000);
    for (i, id) in ready.into_iter().enumerate() {
        let Some(id) = id else { continue };
        let (charged, soon, fired) = partner_timing(
            sim,
            rules,
            &partners,
            if i == 0 { LightningStorm } else { MultiMissile },
        );
        let same = if i == 0 { MultiMissile } else { LightningStorm };
        let (same_ready, same_soon, same_fired) = partner_timing(sim, rules, &partners, same);
        let wait = valuable
            && (soon || same_soon)
            && !charged
            && !same_ready
            && !fired
            && !same_fired
            && ready[1 - i].is_none()
            && front.is_none()
            && !urgent(view);
        if reserve(&mut state.pair_wait[i + 2], view.frame, SALVO_WAIT, wait) {
            continue;
        }
        // Nuclear missiles take the first aim point. Among simultaneous
        // weapons of one kind, break ties by canonical house order.
        let earlier = sim
            .houses()
            .order()
            .iter()
            .take_while(|&&h| h != view.owner)
            .copied()
            .filter(|h| partners.contains(h))
            .filter(|&h| {
                let (ready, _, fired) = partner_timing(
                    sim,
                    rules,
                    &[h],
                    if i == 0 { MultiMissile } else { LightningStorm },
                );
                ready || fired
            })
            .count();
        if let Some(cell) = select(
            candidates.clone(),
            !hard && split_target(earlier, i == 1 && (charged || fired || ready[0].is_some())),
        ) {
            orders.launch_super_weapon(id, cell);
        }
    }
}

pub(super) fn request(sim: &Simulation, owner: InternedId) -> Option<Cell> {
    let state = sim.houses().get(&owner)?.vera_commander()?;
    let (frame, cell) = state.team.report?.drop_request?;
    (sim.session().battle_frame().saturating_sub(frame) <= 180).then_some(cell)
}

// Each ready partner can protect only one landing. During parallel
// planning, use the same house order as cover_landings. A partner with
// a drop already in flight cannot promise its charge a second time.
pub(super) fn can_credit_curtain(sim: &Simulation, rules: &RuleSet, sender: InternedId) -> bool {
    strike_partners(sim, rules, sender).into_iter().any(|partner| {
        if find_ready_super(sim, rules, partner, SuperWeaponKind::IronCurtain).is_none() {
            return false;
        }
        let peers = strike_partners(sim, rules, partner);
        if peers.iter().any(|&id| request(sim, id).is_some()) {
            return false;
        }
        peers.into_iter().find(|&id| {
            id == sender || (sim.houses().get(&id).and_then(|h| h.vera_commander())
                .is_some_and(|c| c.next_think <= sim.session().battle_frame())
                && find_ready_super(sim, rules, id, SuperWeaponKind::ChronoSphere).is_some())
        }) == Some(sender)
    })
}

fn can_finish(available: usize, price: i32, paid: i32, funds: i32) -> bool {
    let missing = strike::MIN_GUNS.saturating_sub(available) as i32;
    funds.saturating_add(paid) >= missing.saturating_mul(price)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn factory_payments_do_not_cancel_the_allied_shield() {
    assert!(can_finish(0, 1200, 0, 4800));
    assert!(can_finish(0, 1200, 600, 4200));
    assert!(!can_finish(0, 1200, 600, 4199));
    assert!(can_finish(1, 1200, 0, 3600));
    assert!(can_finish(4, 1200, 0, 0));
}

pub(super) fn reserve_curtain(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &mut ArmyState,
) -> bool {
    let partners = strike_partners(sim, rules, view.owner);
    if partners.iter().any(|&id| request(sim, id).is_some()) {
        return !urgent(view);
    }
    // A shield charges faster than a sphere. Reserve one for a funded raid
    // as soon as spending it locally would miss the partner's first launch.
    if !urgent(view) && state.mode != Mode::Retreat && partners.iter().any(|&sender| {
        let Some(c) = sim.houses().get(&sender).and_then(|h| h.vera_commander()) else { return false };
        let Some(plan) = c.army.warp_plan.filter(|p| p.net > 0) else { return false };
        let Some(eta) = sphere_eta(sim, rules, sender) else { return false };
        if eta <= 0 || !strike::first_charge(sim, rules, sender) { return false; }
        let Some(gun) = plan.striker else { return false };
        let Some(ty) = sim.interner().object_type(gun, rules) else { return false };
        // An order spends its credits over many ticks. Count its paid part
        // until it leaves the factory, then count the vehicle exactly once.
        let entities = sim.entities();
        let home = sim.houses().get(&sender).and_then(|h| h.base_center());
        let here = |id| entities.is_alive(id) && !entities.in_limbo(id)
            && entities.get(id).is_some_and(|e| e.type_ref() == gun
                && (home.is_some_and(|cell| distance_sq(cell, (e.position.rx(), e.position.ry())) <= 32 * 32)
                    || c.army.orders.get(&id).is_some_and(|o| grid::staging(o, view.frame))));
        let available = entities.owned_ids(sender, EntityCategory::Unit).iter()
            .filter(|&&id| here(id)).take(strike::MIN_GUNS).count();
        let price = sim.cost_of(sender, ty, rules).max(1);
        let paid = strike::paid_toward_guns(
            sim, sender, gun, price, strike::MIN_GUNS - available, here);
        let funds = crate::sim::credit_income::available_money(sim.houses(), sender);
        can_finish(available, price, paid, funds)
            && strike_partners(sim, rules, sender)
            .into_iter()
            .find_map(|owner| {
                let (_, sw) = find_ready_super(sim, rules, owner, SuperWeaponKind::IronCurtain)?;
                Some(owner == view.owner && eta < sw.recharge_time_frames)
            }) == Some(true)
    }) {
        return true;
    }
    let (charged, soon, _) = partner_timing(sim, rules, &partners, SuperWeaponKind::ChronoSphere);
    reserve(
        &mut state.pair_wait[0],
        view.frame,
        DROP_WAIT + 180,
        (soon || charged) && !urgent(view) && state.mode != Mode::Retreat,
    )
}

// The engine skips latched units. Coordinates change before state 5
// finishes PostWarpValidation, where an invulnerable occupant can kill
// the incoming tank. A completed warp may already have been removed.
fn landed(latched: bool, phase: Option<u8>) -> bool {
    !latched && !matches!(phase, Some(1..=5))
}

// After validation the engine clears the warp on the next tick. Use that
// one decision to point the landed guns at buildings immediately.
pub(in crate::sim::vera_commander) fn just_landed(sim: &Simulation, state: &ArmyState) -> bool {
    state.demolition_raid.iter().any(|&id| {
        sim.entities().get(id).is_some_and(|e| {
            !e.chrono_warp_latch() && e.chrono_warp().is_some_and(|w| w.state() == 7)
        })
    })
}

// Warp travel time varies. Check coordinates on every command frame, without
// advancing the strategic clock or issuing another movement order.
pub(in crate::sim::vera_commander) fn cover_landings(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) -> bool {
    let mut spawned = false;
    for index in 0..sim.houses().order().len() {
        let sender = sim.houses().order()[index];
        let Some(center) = request(sim, sender) else {
            continue;
        };
        let Some(state) = sim.houses().get(&sender).and_then(|h| h.vera_commander()) else {
            continue;
        };
        let arrived = state
            .army
            .raiders
            .keys()
            .filter(|&&id| {
                sim.entities().get(id).is_some_and(|u| {
                    u.owner() == sender
                        && u.category() == EntityCategory::Unit
                        && landed(u.chrono_warp_latch(), u.chrono_warp().map(|w| w.state()))
                        && inside(center, (u.position.rx(), u.position.ry()))
                        && !crate::sim::superweapon::invulnerability::is_invulnerable(
                            sim.entities().invulnerability(id).as_ref(),
                            sim.session().binary_frame(),
                        )
                })
            })
            .take(2)
            .count();
        if arrived < 2 {
            continue;
        }
        let Some((owner, curtain)) =
            strike_partners(sim, rules, sender)
                .into_iter()
                .find_map(|id| {
                    find_ready_super(sim, rules, id, SuperWeaponKind::IronCurtain)
                        .map(|(sw, _)| (id, sw))
                })
        else {
            continue;
        };
        let profiles = Profiles::new(sim.interner(), rules);
        let Some(view) = View::read(sim, rules, &profiles, owner, true, true) else {
            continue;
        };
        if friendly_infantry_in_3x3(&view, &profiles, center)
            || view.contacts().any(|e| {
                if e.kind.building() {
                    building_overlaps_3x3(sim, rules, e.cell, e.type_id, center)
                } else {
                    inside(center, e.cell)
                        && sim
                            .entities()
                            .get(e.id)
                            .is_some_and(|u| u.category() == EntityCategory::Unit)
                        && !profiles.get(e.type_id).is_some_and(|p| p.organic)
                }
            })
        {
            continue;
        }
        let mut orders = Orders::new(owner, sim.session().tick(), view.frame);
        orders.launch_super_weapon(curtain, center);
        spawned |= sim.apply_house_order_groups(orders.into_groups(), rules, effects);
    }
    spawned | protect_launchers(sim, rules, effects)
}

// A protected volley can destroy the launcher between strategic thinks.
// Check once after the shield comes up, when the attackers have targets.
// The timer is only a wake-up signal. The view must confirm a live attack.
fn protect_launchers(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) -> bool {
    let frame = sim.session().binary_frame() as i32;
    if frame <= 1 || !sim.super_weapons().values().any(|list| list.iter().any(|(id, sw)| {
        sw.charge_start_tick() == frame - 1 && sw.is_active() && !sw.is_ready()
            && rules.super_weapon(sim.interner().resolve(*id))
                .is_some_and(|ty| ty.kind == SuperWeaponKind::IronCurtain)
    })) {
        return false;
    }
    let mut spawned = false;
    for index in 0..sim.houses().order().len() {
        let owner = sim.houses().order()[index];
        let Some((shield, _)) = find_ready_super(sim, rules, owner, SuperWeaponKind::IronCurtain) else {
            continue;
        };
        if !crate::sim::commander_bridge::plans_strikes(sim, rules, owner) {
            continue;
        }
        let profiles = Profiles::new(sim.interner(), rules);
        let Some(view) = View::read(sim, rules, &profiles, owner, true, true) else { continue };
        let Some(cell) = counter::shield_site(sim, rules, &view, &profiles) else { continue };
        let mut orders = Orders::new(owner, sim.session().tick(), view.frame);
        orders.launch_super_weapon(shield, cell);
        spawned |= sim.apply_house_order_groups(orders.into_groups(), rules, effects);
    }
    spawned
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn landing_uses_the_original_warp_footprint() {
    assert!(!landed(true, Some(0)));
    assert!(!landed(false, Some(5)));
    assert!(landed(false, Some(6)));
    assert!(landed(false, None));
    assert!(inside((23, 105), (24, 106)));
    assert!(!inside((23, 105), (25, 105)));
    assert!(!inside((0, 0), (0, 2)));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn allied_strikes_split_only_for_a_comparable_separate_cluster() {
    let choices = vec![(100, (30, 30)), (98, (32, 30)), (70, (60, 30))];
    assert_eq!(
        select(choices.clone(), split_target(0, false)),
        Some((30, 30))
    );
    assert_eq!(
        select(choices.clone(), split_target(1, false)),
        Some((60, 30))
    );
    assert_eq!(
        select(choices.clone(), split_target(0, true)),
        Some((60, 30))
    );
    assert_eq!(select(choices, true), Some((60, 30)));
    assert_eq!(
        select(vec![(100, (30, 30)), (69, (60, 30))], true),
        Some((30, 30))
    );
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn reservations_expire_and_allow_urgent_launches() {
    let mut start = None;
    assert!(!reserve(&mut start, 10, DROP_WAIT, false));
    assert_eq!(start, None);
    assert!(reserve(&mut start, 20, DROP_WAIT, true));
    assert!(!reserve(&mut start, 21, DROP_WAIT, false));
    assert!(reserve(&mut start, 919, DROP_WAIT, true));
    assert!(!reserve(&mut start, 920, DROP_WAIT, true));
    assert!(!reserve(&mut start, 1500, DROP_WAIT, true));
}

// Thinks run in parallel. Two allied commanders can see the very same
// parked squadron before either source click is committed. Keep both
// clicks together and let the later house reconsider on its next think.
pub(in crate::sim::vera_commander) fn claim_removal(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    groups: &mut Vec<Vec<crate::sim::command::CommandEnvelope>>,
    claims: &mut Vec<(InternedId, Cell)>,
) -> bool {
    let click = |order: &crate::sim::command::CommandEnvelope| {
        let Command::LaunchSuperWeapon {sw_type_id, target_rx, target_ry} = order.payload else {
            return None;
        };
        let kind = rules.super_weapon(sim.interner().resolve(sw_type_id))?.kind;
        matches!(kind, SuperWeaponKind::ChronoSphere | SuperWeaponKind::ChronoWarp)
            .then_some((kind, (target_rx, target_ry)))
    };
    let Some((_, source)) = groups.iter().flatten().filter_map(click)
        .find(|(kind, _)| *kind == SuperWeaponKind::ChronoSphere) else { return true };
    if claims.iter().any(|&(ally, at)| {
        inside(at, source) && sim.house_alliances().is_allied(sim.interner(), owner, ally)
    }) {
        for group in groups.iter_mut() {
            group.retain(|order| click(order).is_none());
        }
        groups.retain(|group| !group.is_empty());
        false
    } else {
        claims.push((owner, source));
        true
    }
}
