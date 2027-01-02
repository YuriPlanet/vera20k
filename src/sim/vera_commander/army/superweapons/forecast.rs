//! Decide whether a future raid pays for its likely losses. Never reserve an
//! enemy group or assume it will still be on the same tiles after recharge.
use super::*;
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::commander_bridge::PlayerBuildRoster;
use crate::sim::commander_state::WarpPlan;
use crate::sim::world::cost_of;

type Cell = (u16, u16);

pub(super) fn prefer_raid(net: i64, live_kill: i64) -> bool {
    net >= MIN_CLUSTER_VALUE && net > live_kill.max(0)
}

fn review(plan: WarpPlan, eta: i32, frame: u32) -> bool {
    eta > plan.eta || frame >= plan.review
}

pub(in crate::sim::vera_commander::army) fn prepare<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    buildings: &[(u64, Cell, InternedId)],
    walkers: &[&'a Own],
) -> Vec<&'a Own> {
    let active = tuning.next_gen
        && tuning.multi_tactics
        && !tuning.turtle
        && sim.session().game_options().super_weapons;
    let building = || {
        let choice = sim.houses().get(&view.owner)?.ai_production().building_choice();
        let defense = sim.production().factories()
            .view(view.owner, crate::sim::production::ProductionCategory::Defense)
            .and_then(|f| f.object).filter(|o| o.commander_order)
            .and_then(|o| sim.interner().object_type(o.type_id, rules))
            .filter(|ty| ty.super_weapon.as_deref().and_then(|name| rules.super_weapon(name))
                .is_some_and(|sw| sw.kind == SuperWeaponKind::ChronoSphere));
        let ty = defense.or_else(|| rules.building_type_at(choice))?;
        let sw = rules.super_weapon(ty.super_weapon.as_deref()?)?;
        (sw.kind == SuperWeaponKind::ChronoSphere && !sw.use_charge_drain
            && (!rules.ares_form() || sw.money_amount == 0)
            && find_chrono_warp(sim, rules, sw).is_some()).then_some(sw.recharge_time_frames.max(1))
    };
    let Some(eta) = active.then(|| sphere_eta(sim, rules, view.owner).or_else(building)).flatten() else {
        state.warp_plan = None;
        return Vec::new();
    };
    if module_claims(
        sim.houses(),
        sim.ext_modules(),
        view.owner,
        vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS,
    ) {
        state.warp_plan = None;
        return Vec::new();
    }
    // A restarted timer begins a fresh cycle. Revisit a failed plan if a
    // factory or prerequisite comes online during the charge.
    let mut plan = state.warp_plan.unwrap_or_default();
    if review(plan, eta, view.frame) {
        plan = estimate(sim, rules, view, memory, profiles, tuning, state, buildings);
        plan.review = view
            .frame
            .saturating_add(if plan.net > 0 { 1500 } else { 450 });
    }
    plan.eta = eta;
    state.warp_plan = Some(plan);
    if plan.net <= 0 || state.mode == Mode::Retreat {
        return Vec::new();
    }
    let mut reserved: Vec<_> = walkers
        .iter()
        .copied()
        .filter(|u| {
            u.kind == Kind::Vehicle
                && !u.docked
                && !u.deployed
                && !u.deploy_transitioning
                && !u.invulnerable
                && !u.on_bridge
                && !orders.held(u.id)
                && !state.boarding.contains_key(&u.id)
                && !state.raiders.contains_key(&u.id)
                && !out_with_attack(state, u.id)
                && distance_sq(u.cell, view.base_center) <= 32 * 32
                && (Some(u.type_id) == plan.cover
                    || profiles.get(u.type_id).is_some_and(|p| p.chrono_striker))
                && !view.contacts().any(|e| {
                    profiles.get(e.type_id).is_some_and(|p| {
                        p.ground_range > 0
                            && distance_sq(e.cell, u.cell)
                                <= (p.ground_range.clamp(0, 64) + 1).pow(2)
                    })
                })
        })
        .collect();
    reserved.sort_by_key(|u| (Some(u.type_id) == plan.cover, u.id));
    reserved.truncate(9);
    // During recharge only move the safe home reserve. Waiting until the
    // main column rejoins this list can pull a gun back to the front.
    if eta > 1800 && !reserved.is_empty() {
        grid::gather(sim, view, profiles, state, orders, &reserved, true);
    }
    reserved
}

fn estimate(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
    buildings: &[(u64, Cell, InternedId)],
) -> WarpPlan {
    if buildings.is_empty() {
        return WarpPlan::default();
    }
    let roster = PlayerBuildRoster::of(sim, rules, view.owner);
    let mut guns = Vec::new();
    let mut cover = None;
    for &(index, id, slot) in profiles.production_candidates(UnitChoiceKind::Unit) {
        let p = profiles.profile_at(slot);
        let escort = p.kind == Kind::Vehicle
            && p.direct_fire
            && !p.organic
            && !p.naval
            && !p.flies
            && p.speed > 0
            && p.hits_land
            && p.disguise_when_still;
        if !p.chrono_striker && !escort {
            continue;
        }
        let Some(ty) = rules.type_array_at(
            crate::rules::object_type::ObjectCategory::Vehicle,
            index as i32,
        ) else {
            continue;
        };
        if super::super::super::national::skip(rules, ty, p)
            || !roster.can_build(sim, rules, ty)
            || rules.ares_form() && (!ty.ares_chronoshift().allow || !ty.warpable)
        {
            continue;
        }
        let cost = i64::from(cost_of(sim.interner(), sim.houses(), view.owner, ty, rules).max(1));
        if p.chrono_striker {
            guns.push((id, p, cost));
        } else if cover.is_none_or(|(_, _, c)| cost < c) {
            cover = Some((id, p, cost));
        }
    }
    let offsets: Vec<_> = (-1..=1)
        .flat_map(|x| (-1..=1).map(move |y| (x, y)))
        .collect();
    let mut best = WarpPlan::default();
    for (id, gun, cost) in guns {
        let mut payload = vec![gun; 9];
        let mut total = 9 * cost;
        if let Some((_, guard, price)) = cover {
            payload[7..].fill(guard);
            total += 2 * (price - cost);
        }
        let Some((_, _, _, net)) = find_chrono_landing(
            sim, rules, view, memory, profiles, tuning, state, buildings, total, &offsets,
            &payload, true,
        ) else {
            continue;
        };
        if net >= MIN_CLUSTER_VALUE && net > best.net {
            best.striker = Some(id);
            best.cover = cover.map(|(k, _, _)| k);
            best.net = net;
        }
    }
    best
}

// Share a single firing window across the targets. A second structure
// cannot receive the same opening salvo. Stranded armor risks a counterattack
// even when no local defender has a clear shot at the landing square.
fn proceeds(mut targets: Vec<(i64, i64)>, cost: i64, exposure: i64, crush: i64) -> i64 {
    targets.sort_unstable_by(|&(v, t), &(w, s)| (w * t).cmp(&(v * s)));
    let mut left = 240;
    let mut gross = crush;
    for (value, frames) in targets {
        if left < frames {
            break;
        }
        gross += value;
        left -= frames;
    }
    gross - (cost / 4 + exposure.max(0)).min(cost)
}

pub(super) fn net_value(
    profiles: &Profiles,
    payload: &[&Profile],
    buildings: &[(u64, Cell, InternedId)],
    contacts: &[&Seen],
    center: Cell,
    offsets: &[(i32, i32)],
    cost: i64,
    forecast: bool,
    crush: bool,
    protection: i32,
) -> i64 {
    let demolition = payload.iter().filter(|p| p.chrono_striker).count() >= strike::MIN_GUNS;
    let mut targets = Vec::new();
    for &(_, at, id) in buildings {
        let Some(target) = profiles.get(id) else {
            continue;
        };
        if target.cost <= 0 || target.hp <= 0 {
            continue;
        }
        let rate: i64 = payload
            .iter()
            .filter(|p| distance_sq(at, center) <= p.ground_range.clamp(0, 64).pow(2))
            .map(|p| p.rate_vs(target).max(0))
            .sum();
        if rate <= 0 {
            continue;
        }
        let frames = (i64::from(target.hp) * 1000 + rate - 1) / rate;
        if frames <= 240 {
            // A disabled construction or tech chain costs more than the building alone.
            let critical = target.construction_yard || target.is_tech_building || target.is_weapons_factory;
            let value = i64::from(target.cost) * if demolition && critical { 2 } else { 1 };
            targets.push((value, frames));
        }
    }
    let (mut exposure, mut victims) = (0, 0);
    for e in contacts {
        let Some(p) = profiles.get(e.type_id) else {
            continue;
        };
        let offset = (
            i32::from(e.cell.0) - i32::from(center.0),
            i32::from(e.cell.1) - i32::from(center.1),
        );
        if !forecast
            && crush
            && offsets.contains(&offset)
            && !e.invulnerable
            && !e.on_bridge
            && !p.flies
            && !e.kind.building()
        {
            victims += i64::from(p.cost.max(0));
        } else if p.ground_range > 0
            && distance_sq(center, e.cell) <= (p.ground_range.clamp(0, 64) + 1).pow(2)
        {
            exposure += payload
                .iter()
                .map(|u| {
                    p.rate_vs(u).max(0) * 240 / 1000 * i64::from(u.cost.max(0))
                        / i64::from(u.hp.max(1))
                })
                .max()
                .unwrap_or(0);
        }
    }
    proceeds(targets, cost, exposed_damage(exposure, protection), victims)
}

// Only the exposed part of the firing window can cost tanks. The
// replacement allowance for a stranded squad still applies afterwards.
fn exposed_damage(exposure: i64, protection: i32) -> i64 {
    exposure * i64::from(240 - protection.clamp(0, 240)) / 240
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn plan_a_new_cycle_then_compare_live_losses_and_collisions() {
    let plan = WarpPlan {
        eta: 0,
        review: 9000,
        ..Default::default()
    };
    assert!(review(plan, 6300, 101));
    assert!(!review(WarpPlan { eta: 6300, ..plan }, 6200, 201));
    let structures = vec![(4000, 90), (3000, 100), (2000, 180)];
    let net = proceeds(structures.clone(), 10000, 500, 0);
    assert_eq!(net, 4000);
    assert_eq!(exposed_damage(6000, 120), 3000);
    assert_eq!(exposed_damage(6000, 0), 6000);
    assert_eq!(proceeds(structures.clone(), 10000, exposed_damage(6000, 750), 0), 4500);
    assert!(!prefer_raid(1, 0));
    assert!(!prefer_raid(MIN_CLUSTER_VALUE - 1, 0));
    assert!(prefer_raid(MIN_CLUSTER_VALUE, 0));
    assert!(prefer_raid(net, 3000));
    assert!(!prefer_raid(net, 5000));
    assert!(prefer_raid(
        proceeds(structures.clone(), 10000, 500, 1500),
        5000
    ));
    assert!(!prefer_raid(proceeds(structures, 10000, 6000, 0), 0));
}
#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_full_raid_can_still_yield_to_a_better_kill_on_the_cast_frame() {
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::superweapon::SuperWeaponInstance;
    use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};
    let rules=RuleSet::from_ini(&clear_ground_ini(
        "[Water]\nFloat=100%\n\
         [SuperWeaponTypes]\n0=Source\n1=Destination\n\
         [Source]\nType=ChronoSphere\nRechargeTime=1\nPreClick=yes\n\
         [Destination]\nType=ChronoWarp\nPostClick=yes\nPreDependent=ChronoSphere\n\
         [Warheads]\n0=Siege\n[Siege]\nVerses=100%,100%,100%,75%,50%,50%,200%,200%,200%,100%,100%\n\
         [Beam]\nDamage=100\nRange=10\nROF=40\nWarhead=Siege\n\
         [VehicleTypes]\n0=LANCE\n1=ARMOR\n\
         [LANCE]\nStrength=200\nCost=1200\nSpeed=5\nPrimary=Beam\n\
         [ARMOR]\nStrength=500\nCost=1800\nSpeed=5\nPrimary=Beam\n\
         [BuildingTypes]\n0=YARD\n[YARD]\nConstructionYard=yes\nStrength=500\nCost=2500\nArmor=wood\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 6, 96);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    flood(
        &mut sim,
        &rules,
        96,
        (20..40).flat_map(|x| (60..80).map(move |y| (x, y))),
    );
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    for name in ["Source", "Destination"] {
        let id = sim.interner().get(name).unwrap();
        let mut instance = SuperWeaponInstance::new(id, owner, 0);
        instance.set_is_active_for_test(true);
        instance.set_is_ready_for_test(true);
        crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, owner, id, instance);
    }
    let key = |s: &str| sim.interner().get(s).unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let units = grid::square((17, 17))
        .enumerate()
        .map(|(i, cell)| Own {
            kind: Kind::Vehicle,
            type_id: key("LANCE"),
            category: EntityCategory::Unit,
            ..engineer_at(i as u64 + 1, cell)
        })
        .collect();
    let mut v = huts_view(1000, units, vec![]);
    v.owner = owner;
    v.map_size = (96, 96);
    let mut targets = Vec::new();
    for (id, x) in [(20, 46), (21, 50), (22, 54)] {
        targets.push((id, (x, 50), key("YARD")));
        v.seen.push(Seen {
            id,
            owner: enemy,
            kind: Kind::Building,
            type_id: key("YARD"),
            hp: 500,
            cell: (x, 50),
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        });
    }
    let tuning = BrainTuning {
        multi_tactics: true,
        next_gen: true,
        ..Default::default()
    };
    let cast = |v: &View| {
        let mut orders = Orders::new(owner, 1000, 1000);
        let mut state = ArmyState::default();
        let taken = try_chronosphere(
            &sim,
            &rules,
            v,
            &Memory::default(),
            &profiles,
            &tuning,
            &mut state,
            &mut orders,
            &v.army().collect::<Vec<_>>(),
            &[],
            &targets,
            &mut Vec::new(),
        );
        let cells: Vec<_> = orders
            .groups()
            .iter()
            .flatten()
            .filter_map(|e| match e.payload {
                Command::LaunchSuperWeapon {
                    target_rx,
                    target_ry,
                    ..
                } => Some((target_rx, target_ry)),
                _ => None,
            })
            .collect();
        assert_eq!(cells.len(), 2);
        assert_eq!(state.demolition_raid, taken);
        (taken.len(), cells[0])
    };
    assert_eq!(cast(&v), (9, (17, 17)));
    let rest = v.own.split_off(4);
    assert_eq!(cast(&v).0, 4, "launch a formed siege squad on the first ready turn");
    // A cheap vehicle at point blank range must not divert this landing.
    let mut state = ArmyState::default();
    for u in &mut v.own {
        u.cell = (46, 46);
        state.raiders.insert(u.id, 20);
        state.demolition_raid.push(u.id);
    }
    v.seen.push(Seen {
        id: 42, owner: enemy, kind: Kind::Vehicle, type_id: key("ARMOR"),
        hp: 1, cell: (46,47), on_bridge: false, cargo: vec![], invulnerable: false,
    });
    let mut orders = Orders::new(owner, 1000, 1000);
    super::super::transports::hold_raid_targets(
        &sim, &rules, &v, &profiles, &mut state, &mut orders,
    );
    let shots: Vec<_> = orders.groups().iter().flatten().filter_map(|cmd| match cmd.payload {
        Command::Attack { target_id, .. } => Some(target_id),
        _ => None,
    }).collect();
    assert!(!shots.is_empty());
    assert!(shots.iter().all(|id| (20..=22).contains(id)));
    v.seen.pop();
    for (u,cell) in v.own.iter_mut().zip(grid::square((17,17))) { u.cell = cell; }
    v.own.extend(rest);
    for (i, cell) in grid::square((65, 30)).enumerate() {
        v.seen.push(Seen {
            id: 50 + i as u64,
            owner: enemy,
            kind: Kind::Vehicle,
            type_id: key("ARMOR"),
            hp: 500,
            cell,
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        });
    }
    assert!(enemy_cluster(&v, &profiles, false, true).is_some());
    assert!(find_water_3x3(&sim, &v).is_some());
    assert_eq!(cast(&v), (0, (65, 30)));
}
