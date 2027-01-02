//! Purchase and assemble one shielded parasite assault. A request owns
//! the next matching factory object, never a hunter already on the map.
use super::*;
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::combat::combat_weapon::ParasiteVictimFacts;
use crate::sim::commander_bridge::PlayerBuildRoster;
use crate::sim::commander_state::{CurtainParty, Plan};
use crate::sim::vera_commander::army::jobs;
use crate::sim::vera_commander::{production::Situation, supply};

const MIN: usize = 5;
const MAX: usize = 9;

fn eligible(p: &Profile) -> bool {
    p.kind == Kind::Vehicle
        && p.parasite
        && p.hits_land
        && p.speed > 0
        && !p.naval
        && !p.flies
        && !p.organic
}

pub(super) fn host(sim: &Simulation, rules: &RuleSet, e: &Seen) -> bool {
    if e.invulnerable || e.kind != Kind::Vehicle {
        return false;
    }
    let Some((unit, core)) = sim.entities().get_with_core(e.id) else {
        return false;
    };
    sim.interner()
        .object_type(unit.type_ref(), rules)
        .is_some_and(|ty| {
            ParasiteVictimFacts::of(
                unit,
                core.status(),
                core.health(),
                ty,
                sim.resolved_terrain(),
                sim.entities().parasite(e.id).eater(),
            )
            .admits(false)
        })
}

fn eta(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> Option<i32> {
    let supers = sim.super_weapons().get(&owner)?;
    rules
        .super_weapon_order
        .iter()
        .filter_map(|name| {
            let sw = rules.super_weapon(name)?;
            if sw.kind != SuperWeaponKind::IronCurtain
                || sw.use_charge_drain
                || (rules.ares_form() && sw.money_amount != 0)
            {
                return None;
            }
            let instance = supers.get(&sim.interner().get(name)?)?;
            (instance.is_active() && !instance.is_suspended()).then(|| {
                if instance.is_ready() {
                    0
                } else {
                    instance
                        .charge_remaining(sim.session().binary_frame() as i32)
                        .max(0)
                }
            })
        })
        .min()
}

fn bind(party: &mut CurtainParty, frame: u32, id: Option<u64>) {
    if party.requested_until >= frame
        && party.requested_until != 0
        && let Some(id) = id
    {
        if !party.members.contains(&id) && party.members.len() < MAX {
            party.members.push(id);
        }
        party.requested_until = 0;
    }
}

fn spent(ready: Option<u32>, left: i32) -> bool {
    ready.is_some() && left > 0
}

// Called before the ordinary task draft, including the crate and prey planners.
pub(in crate::sim::vera_commander) fn mark(
    sim: &Simulation,
    rules: &RuleSet,
    view: &mut View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let Some(mut party) = state.curtain_party.take() else {
        return;
    };
    let Some(left) = eta(sim, rules, view.owner) else {
        return;
    };
    if spent(party.ready_since, left)
        || view.frame.saturating_sub(party.last_target) > 360
        || !profiles.get(party.unit_type).is_some_and(eligible)
    {
        return;
    }
    if left == 0 {
        party.ready_since.get_or_insert(view.frame);
    }
    let current = supply::orders(sim, view.owner)
        .find_map(|(ty, id)| (ty == party.unit_type).then_some(id).flatten());
    bind(&mut party, view.frame, current);
    party.members.retain(|&id| {
        sim.entities()
            .get(id)
            .is_some_and(|unit| unit.owner() == view.owner && unit.type_ref() == party.unit_type)
    });
    for u in &mut view.own {
        if !party.members.contains(&u.id) {
            continue;
        }
        if u.in_team || !orders.jobs.claim(u.id, jobs::Job::Curtain) {
            party.members.retain(|&id| id != u.id);
            continue;
        }
        u.in_team = true;
    }
    state.curtain_party = Some(party);
}

fn funded(spare: i32, cost: i32, have: usize, wanted: u8) -> bool {
    spare >= cost.saturating_mul(i32::from(wanted.saturating_sub(have.min(MAX) as u8)))
}

#[test]
fn siege_reserve_shrinks_after_each_recruit() {
    for have in 0..MAX {
        let balance = (MAX - have) as i32 * 500;
        assert!(funded(balance, 500, have, MAX as u8));
        assert!(!funded(balance - 1, 500, have, MAX as u8));
    }
    assert!(funded(2500, 500, 0, 5));
}

// Budget a full charge group and one occupied production slot. Use the
// rules' nominal build time since bonus factories can be lost on approach.
fn preparation(build: i32, speed: i32, cells: i32) -> i32 {
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed).max(1);
    let travel = cells.saturating_mul(256) / step;
    build.saturating_mul(MAX as i32 + 1)
        .saturating_add(travel)
        .saturating_add(180)
        .max(2700)
}

#[test]
fn distant_columns_and_slow_builds_need_more_lead_time() {
    assert!(preparation(300, 10, 60) > preparation(300, 10, 10));
    assert!(preparation(400, 10, 20) > preparation(300, 10, 20));
    assert_eq!(preparation(1, 12, 1), 2700);
}

pub(in crate::sim::vera_commander) fn train(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    roster: &PlayerBuildRoster<'_>,
    state: &mut ArmyState,
    plan: &mut Plan,
    situation: &Situation,
    money: i32,
) {
    let urgent = situation.wants_mcv
        || situation.save_for_mcv
        || situation.income_inactive;
    if (urgent && state.curtain_party.is_none())
        || !sim.session().game_options().super_weapons
        || module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS,
        )
    {
        return;
    }
    let Some(left) = eta(sim, rules, view.owner) else {
        return;
    };
    // A ready charge already has a normal cast path. Start buying only
    // during recharge, otherwise failed plans would immediately restart.
    if left == 0 && state.curtain_party.is_none() {
        return;
    }
    let Some((cost, index, ty)) = profiles
        .production_candidates(UnitChoiceKind::Unit)
        .iter()
        .filter_map(|&(index, id, i)| {
            if !eligible(profiles.profile_at(i))
                || state
                    .curtain_party
                    .as_ref()
                    .is_some_and(|p| p.unit_type != id)
            {
                return None;
            }
            let t = sim.interner().object_type(id, rules)?;
            roster
                .can_build(sim, rules, t)
                .then(|| (sim.cost_of(view.owner, t, rules), index as i32, id))
        })
        .min()
    else {
        return;
    };
    let Some(p) = profiles.get(ty) else { return };
    let spare = money.saturating_sub(situation.building_reserve);
    let Some(product) = sim.interner().object_type(ty, rules) else { return };
    let build = crate::sim::production::type_build_time(product, rules, sim.production().live_rules());
    let across_map = i32::from(view.map_size.0) + i32::from(view.map_size.1);
    if state.curtain_party.is_none() && left > preparation(build, p.speed, across_map) {
        return;
    }
    let targets: Vec<_> = view
        .contacts()
        .filter(|e| {
            host(sim, rules, e)
                && profiles.get(e.type_id).is_some_and(|q| p.rate_vs(q) > 0)
                && reach_at(sim, p.zone, e.cell).is_some_and(|r| {
                    view.own.iter().any(|b| {
                        profiles
                            .get(b.type_id)
                            .is_some_and(|f| f.is_weapons_factory && !f.naval_factory)
                            && reaches(sim, r, b.cell, 5)
                    })
                })
        })
        .collect();
    let Some((_, _, _, _, goal, wanted)) = targets
        .iter()
        .filter_map(|e| {
            let count = targets
                .iter()
                .filter(|v| distance_sq(v.cell, e.cell) <= 12 * 12)
                .count()
                .min(MAX);
            if count < MIN {
                return None;
            }
            Some((
                // Prefer an accessible edge of the column over a denser
                // cluster far behind it. Keep a small lead for the old target.
                -isqrt(distance_sq(e.cell, view.base_center))
                    + if state
                        .curtain_party
                        .as_ref()
                        .is_some_and(|p| p.target == e.id)
                    {
                        15
                    } else {
                        0
                    }
                    + 3 * count as i32,
                count,
                -distance_sq(e.cell, view.base_center),
                std::cmp::Reverse(e.id),
                e.id,
                count as u8,
            ))
        })
        .max()
    else {
        return;
    };
    if state.curtain_party.is_none()
        && (spare < cost.saturating_mul(MIN as i32)
            || left > preparation(build, p.speed,
                view.contact(goal).map_or(0, |e| isqrt(distance_sq(e.cell, view.base_center)))))
    {
        return;
    }
    // Under siege fund the missing members only. Let an unfunded partial
    // group time out through mark() rather than renew its claim forever.
    let have = state.curtain_party.as_ref().map_or(0, |team| team.members.len());
    let defer = urgent || (situation.incoming_siege && !funded(spare, cost, have, wanted));
    if defer && have < MIN {
        return;
    }
    let party = state.curtain_party.get_or_insert_with(|| CurtainParty {
        unit_type: ty,
        ..Default::default()
    });
    party.target = goal;
    party.last_target = view.frame;
    party.wanted = wanted;
    if party.members.len() >= usize::from(wanted) {
        party.requested_until = 0;
        return;
    }
    // A matching object can already be in the queue behind the
    // current one. Keep its claim alive until the factory assigns an ID.
    party.requested_until = view.frame.saturating_add(180);
    if defer
        || spare < cost
        || supply::orders(sim, view.owner).any(|(t, _)| t == ty)
    {
        return;
    }
    // Use the normal cost, build limits and factory dispatch. Only request
    // one at a time so the current order and its exit count exactly once.
    plan.unit.retain(|&v| v != index);
    plan.unit.insert(0, index);
    plan.lead[0] = 1;
    plan.near[0] = 0;
}

// Leave time to turn, get through traffic and attach before protection ends.
fn reach_budget(speed: i32, duration: i32) -> i32 {
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed);
    (i64::from(step) * i64::from(duration.max(0)) / (256 * 3)).min(28) as i32
}

fn center(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    orders: &Orders<'_>,
    party: &CurtainParty,
    goal: &Seen,
    p: &Profile,
) -> Option<(u16, u16)> {
    let r = reach_at(sim, p.zone, goal.cell)?;
    let reach = reach_budget(p.speed, rules.general.iron_curtain_duration);
    let nearby: Vec<_> = view
        .contacts()
        .filter(|e| {
            distance_sq(e.cell, goal.cell) <= (2 * reach).pow(2)
                && host(sim, rules, e)
                && profiles.get(e.type_id).is_some_and(|q| p.rate_vs(q) > 0)
                && reaches(sim, r, e.cell, 1)
        })
        .map(|e| e.cell)
        .collect();
    let safe = |at| {
        let d = distance_sq(at, goal.cell);
        (6 * 6..=reach * reach).contains(&d)
            && nearby
                .iter()
                .filter(|&&c| distance_sq(at, c) <= reach * reach)
                .take(MIN)
                .count()
                >= MIN
            && !view.contacts().any(|e| {
                profiles.get(e.type_id).is_some_and(|gun| {
                    gun.rate_vs(p) > 0
                        && distance_sq(at, e.cell) <= (gun.ground_range.clamp(0, 128) + 2).pow(2)
                })
            })
            && !view
                .own
                .iter()
                .any(|u| !party.members.contains(&u.id) && !u.airborne && grid::inside(u.cell, at))
            && grid::square(at).count() == MAX
            && grid::square(at)
                .all(|c| reaches(sim, r, c, 0) && !orders.blocks_ground_cell(c, false))
    };
    if let Some(c) = party.center.filter(|&c| safe(c)) {
        return Some(c);
    }
    // Approach the near side of the target to avoid crossing the front.
    let from = party
        .members
        .iter()
        .find_map(|&id| view.unit(id).filter(|u| !u.docked).map(|u| u.cell))
        .unwrap_or(view.base_center);
    (6i16..=reach as i16)
        .rev()
        .step_by(2)
        .flat_map(|n| {
            [
                (n, 0),
                (-n, 0),
                (0, n),
                (0, -n),
                (n, n),
                (n, -n),
                (-n, n),
                (-n, -n),
            ]
        })
        .filter_map(|(x, y)| {
            Some((
                goal.cell.0.checked_add_signed(x)?,
                goal.cell.1.checked_add_signed(y)?,
            ))
        })
        .filter(|&at| distance_sq(from, at) < distance_sq(from, goal.cell) && safe(at))
        .min_by_key(|&at| (distance_sq(at, from), at))
}

// Purchase early, but keep the group at home until the slowest member
// needs to travel. Include a margin for traffic and formation changes.
fn departure(cells: i32, speed: i32, left: i32) -> bool {
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed).max(1);
    let travel = cells.saturating_mul(256) / step;
    left <= travel.saturating_mul(2).saturating_add(300)
}

#[test]
fn a_training_window_is_not_a_departure_order() {
    assert!(!departure(50, 10, 2200));
    assert!(departure(50, 10, 450));
    assert!(departure(0, 10, 0));
}

fn sufficient(inside: usize, wanted: u8, wait: u32) -> bool {
    inside >= MIN && (inside >= usize::from(wanted) || wait >= 450)
}

// Keep the rally stable throughout the charge. Give a genuinely ready
// formation a bounded head start over a routine cast elsewhere.
pub(super) fn lead(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    log: &mut Vec<String>,
) -> bool {
    let Some(mut party) = state.curtain_party.take() else {
        return false;
    };
    let Some(p) = profiles.get(party.unit_type) else {
        return false;
    };
    let Some(left) = eta(sim, rules, view.owner) else {
        return false;
    };
    let mut committed = false;
    if let Some(goal) = view.contact(party.target).filter(|e| host(sim, rules, e))
        && view.frame.saturating_sub(party.last_target) <= 180
        && party.members.len() >= MIN
    {
        let mut group: Vec<_> = party
            .members
            .iter()
            .filter_map(|&id| view.unit(id))
            .filter(|u| !u.docked && !orders.held(u.id) && u.hp > 0)
            .collect();
        group.sort_by_key(|u| u.id);
        let wait = view
            .frame
            .saturating_sub(party.ready_since.unwrap_or(view.frame));
        if let Some(at) = center(sim, rules, view, profiles, orders, &party, goal, p) {
            let farthest = group.iter().map(|u| distance_sq(u.cell, at)).max().unwrap_or(0);
            if !departure(isqrt(farthest), p.speed, left) {
                // The reservation itself keeps new units out of other plans.
                state.curtain_party = Some(party);
                return false;
            }
            party.center = Some(at);
            let inside = group.iter().filter(|u| grid::inside(u.cell, at)).count();
            if left == 0
                && sufficient(inside, party.wanted, wait)
                && !friendly_infantry_in_3x3(view, profiles, at)
                && !view.contacts().any(|e| {
                    grid::inside(e.cell, at)
                        || e.kind.building()
                            && building_overlaps_3x3(sim, rules, e.cell, e.type_id, at)
                })
                && let Some((power, _)) =
                    find_ready_super(sim, rules, view.owner, SuperWeaponKind::IronCurtain)
            {
                let mut hosts: Vec<_> = view
                    .contacts()
                    .filter(|e| {
                        distance_sq(e.cell, at)
                            <= reach_budget(p.speed, rules.general.iron_curtain_duration).pow(2)
                            && host(sim, rules, e)
                            && profiles.get(e.type_id).is_some_and(|q| p.rate_vs(q) > 0)
                            && reach_at(sim, p.zone, at).is_some_and(|r| reaches(sim, r, e.cell, 1))
                    })
                    .collect();
                hosts.sort_by_key(|e| (distance_sq(e.cell, at), e.id));
                if hosts.len() >= MIN {
                    orders.launch_super_weapon(power, at);
                    for (u, e) in group.iter().filter(|u| grid::inside(u.cell, at)).zip(hosts) {
                        state.orders.remove(&u.id);
                        orders.attack(state, &[*u], e);
                        if let Some(o) = state.orders.get_mut(&u.id).filter(|o| o.kind == ATTACK) {
                            o.kind = CURTAIN_CHARGE;
                        }
                        orders.hold(u.id);
                    }
                    log.push(format!(
                        "Iron Curtain covers {inside} reserved attackers at {at:?}"
                    ));
                    return true;
                }
            }
            let mut free: Vec<_> = grid::square(at)
                .filter(|&cell| !group.iter().any(|u| u.cell == cell))
                .collect();
            for u in &group {
                if !grid::inside(u.cell, at)
                    && let Some(cell) = free.pop()
                {
                    orders.move_to_exact(state, u, cell);
                }
                orders.hold(u.id);
            }
            committed = left == 0 && group.len() >= MIN && wait < 600;
        }
    }
    state.curtain_party = Some(party);
    committed
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn shield_recruits_only_the_requested_product_and_releases_after_launch() {
    let mut party = CurtainParty {
        requested_until: 140,
        ..Default::default()
    };
    bind(&mut party, 100, None);
    bind(&mut party, 102, Some(44));
    bind(&mut party, 109, Some(45));
    assert_eq!(party.members, [44]);
    assert!(!spent(Some(110), 0));
    assert!(spent(Some(110), 4500));
    assert!(!spent(None, 4500));
    assert!(reach_budget(10, 750) > reach_budget(5, 750));
    assert!(reach_budget(10, 750) > reach_budget(10, 120));
    assert!(!sufficient(4, 9, 600));
    assert!(!sufficient(6, 9, 100));
    assert!(sufficient(9, 9, 1));
    assert!(sufficient(6, 9, 450));
}
#[cfg(all(test, tests_sim_commander))]
#[test]
fn one_charge_frees_the_formation_and_dispatches_distinct_hosts() {
    use crate::sim::superweapon::SuperWeaponInstance;
    use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Russians").unwrap();
    let enemy = sim.interner().get("Americans").unwrap();
    let power = sim.interner().get("IronCurtainSpecial").unwrap();
    let mut ic = SuperWeaponInstance::new(power, owner, 0);
    ic.set_is_active_for_test(true);
    ic.set_is_ready_for_test(true);
    crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, owner, power, ic);
    let mut view = huts_view(120, vec![], vec![]);
    view.owner = owner;
    view.enemies.push(enemy);
    let ps = Profiles::new(sim.interner(), rules);
    let ty = sim.interner().get("DRON").unwrap();
    // No type ID or country participates in matching a production role.
    let mut alternate = ps.get(ty).unwrap().clone();
    assert!(eligible(&alternate));
    alternate.parasite = false;
    assert!(!eligible(&alternate));
    alternate.parasite = true;
    alternate.naval = true;
    assert!(!eligible(&alternate));
    let mut party = CurtainParty {
        unit_type: ty,
        wanted: 9,
        center: Some((42, 51)),
        last_target: 120,
        ..Default::default()
    };
    for at in grid::square((42, 51)) {
        let id = sim
            .spawn_object("DRON", "Russians", at.0, at.1, 0, rules)
            .unwrap();
        let mut u = engineer_at(id, at);
        u.category = crate::map::entities::EntityCategory::Unit;
        u.kind = Kind::Vehicle;
        u.type_id = ty;
        u.hp = 100;
        view.own.push(u);
        party.members.push(id);
    }
    for at in grid::square((52, 51)) {
        let id = sim
            .spawn_object("MTNK", "Americans", at.0, at.1, 0, rules)
            .unwrap();
        if at == (52, 51) {
            party.target = id;
        }
        view.seen.push(Seen {
            id,
            owner: enemy,
            type_id: sim.interner().get("MTNK").unwrap(),
            kind: Kind::Vehicle,
            cell: at,
            hp: 300,
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        });
    }
    // The nearest tank is already occupied. All nine recruits should
    // attack other hosts even though this one would win on distance.
    let occupied = sim
        .spawn_object("MTNK", "Americans", 50, 51, 0, rules)
        .unwrap();
    let eater = sim
        .spawn_object("DRON", "Russians", 49, 51, 0, rules)
        .unwrap();
    let victim = Seen {
        id: occupied,
        cell: (50, 51),
        ..view.seen[0].clone()
    };
    assert!(host(&sim, rules, &victim));
    sim.entities_mut_for_test()
        .parasite_mut(occupied)
        .unwrap()
        .set_eater_for_test(Some(eater));
    assert!(!host(&sim, rules, &victim));
    view.seen.push(victim);
    let mut state = ArmyState {
        curtain_party: Some(party),
        ..Default::default()
    };
    let mut orders = Orders::new(owner, 120, 120);
    mark(&sim, rules, &mut view, &ps, &mut state, &mut orders);
    assert_eq!(view.army().count(), 0);
    for u in &view.own {
        assert_eq!(orders.jobs.owner(u.id), Some(jobs::Job::Curtain));
        assert!(!orders.jobs.claim(u.id, jobs::Job::Service));
        assert!(!orders.jobs.claim(u.id, jobs::Job::Raid));
    }
    assert!(lead(
        &sim,
        rules,
        &view,
        &ps,
        &mut state,
        &mut orders,
        &mut vec![]
    ));
    assert!(state.curtain_party.is_none());
    let mut hits = BTreeSet::new();
    let mut casts = 0;
    for order in orders.groups().iter().flatten() {
        match order.payload {
            Command::LaunchSuperWeapon { .. } => casts += 1,
            Command::Attack { target_id, .. } => {
                assert_eq!(casts, 1);
                hits.insert(target_id);
            }
            _ => {}
        }
    }
    assert_eq!((casts, hits.len()), (1, 9));
    assert!(!hits.contains(&occupied));
    sim.entities_mut_for_test()
        .parasite_mut(occupied)
        .unwrap()
        .set_eater_for_test(None);
    assert!(host(&sim, rules, view.seen.last().unwrap()));
    // The following observation rebuilds ownership without a party.
    for u in &mut view.own {
        u.in_team = false;
    }
    let mut next = Orders::new(owner, 150, 150);
    mark(&sim, rules, &mut view, &ps, &mut state, &mut next);
    assert_eq!(view.army().count(), 9);
    assert!(
        view.own
            .iter()
            .all(|u| next.jobs.claim(u.id, jobs::Job::Raid))
    );
}
