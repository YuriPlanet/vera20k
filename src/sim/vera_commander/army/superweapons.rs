//! Commander-driven tactical superweapons for Brutal VERA AI (`MultiTactics=yes`).
//!
//! Retail `AI_TryFireSW` skips Iron Curtain and Chronosphere because original
//! AI fired them through team scripts, which Brutal VERA AI disables. This
//! module uses the exact player `Command::LaunchSuperWeapon` path for:
//! - **Iron Curtain**: shields advancing armored spearheads (never hitting any
//!   3x3 box containing friendly infantry) or saves a threatened key building.
//! - **Chronosphere**: sinks visible clusters of enemy heavy armor into deep
//!   water, or warps a friendly armored strike group behind enemy lines onto a
//!   passable 3x3 landing zone (never hitting friendly infantry).

mod countdown;
mod counter;
mod grid;
mod infiltration;
pub(in crate::sim::vera_commander) mod party;

const CURTAIN_CHARGE: u8 = 55;

/// Let the attack-move finish while the shield lasts. A unit with a
/// completed or interrupted order is available again immediately.
pub(super) fn charging(state: &ArmyState, unit: &Own) -> bool {
    unit.invulnerable && !unit.docked && !unit.deployed
        && matches!(unit.mission, Some(MissionType::Move | MissionType::Attack))
        && state.orders.get(&unit.id).is_some_and(|o| o.kind == CURTAIN_CHARGE)
}

pub(in crate::sim::vera_commander) mod strike;
mod forecast;
pub(in crate::sim::vera_commander) use forecast::prepare;
mod relocation;
use relocation::{removal, sea_transfer};

pub(super) fn imminent_sphere(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> bool {
    find_ready_super(sim, rules, owner, SuperWeaponKind::ChronoSphere).is_some()
        || sphere_eta(sim, rules, owner).is_some_and(|eta| eta <= 180)
}

pub(in crate::sim::vera_commander) fn staging(order: &LastOrder, frame: u32) -> bool {
    grid::staging(order, frame)
}
use super::tactics::friendly_infantry_in_3x3;
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::superweapon_type::SuperWeaponKind;

pub(in crate::sim::vera_commander) mod allied;

/// Minimum vehicle cluster worth before launching Iron Curtain or Chronosphere.
pub(super) const MIN_CLUSTER_VALUE: i64 = 2400;
/// Minimum friendly vehicles in a Chronosphere backdoor drop.
const MIN_CHRONO_DROP_UNITS: usize = 3;
/// Minimum friendly vehicles in an Iron Curtain armored push.
const MIN_IC_PUSH_UNITS: usize = 2;

/// Runs Iron Curtain and Chronosphere tactics.
///
/// Returns reserved or transferred units to exclude from regular land and naval orders.
#[allow(
    clippy::too_many_arguments,
    reason = "commander superweapon pass inputs, kept explicit"
)]
pub(super) fn manage_superweapons(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &[&Own],
    naval: &[&Own],
    enemy_buildings: &[(u64, (u16, u16), InternedId)],
    log: &mut Vec<String>,
) -> Vec<u64> {
    if !tuning.multi_tactics
        || tuning.turtle
        || !sim.session().game_options().super_weapons
        || module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS,
        )
    {
        return Vec::new();
    }

    try_iron_curtain(sim, rules, view, profiles, state, orders, main, tuning.next_gen, log);
    // Only the launch planner may direct the reserved crew, including
    // vehicles omitted from the ordinary combat column earlier this tick.
    let mut force = main.to_vec();
    force.extend(view.army().filter(|u| orders.warp_member(u.id)
        && !main.iter().any(|v| v.id == u.id)));
    orders.direct_warp(|orders| try_chronosphere(
        sim,
        rules,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        &force,
        naval,
        enemy_buildings,
        log,
    ))
}

/// Start buying the strike group while the sphere is charging.
pub(crate) fn sphere_eta(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> Option<i32> {
    let supers = sim.super_weapons().get(&owner)?;
    let frame = sim.session().binary_frame() as i32;
    rules
        .super_weapon_order
        .iter()
        .filter_map(|name| {
            let ty = rules.super_weapon(name)?;
            if ty.kind != SuperWeaponKind::ChronoSphere
                || ty.use_charge_drain
                || (rules.ares_form() && ty.money_amount != 0)
            {
                return None;
            }
            let instance = supers.get(&sim.interner().get(name)?)?;
            (instance.is_active() && !instance.is_suspended())
                .then(|| if instance.is_ready() { 0 } else { instance.charge_remaining(frame).max(0) })
        })
        .min()
}

/// Finds a ready, launchable superweapon of `kind` owned by `view.owner`.
fn find_ready_super<'a>(
    sim: &Simulation,
    rules: &'a RuleSet,
    owner: InternedId,
    kind: SuperWeaponKind,
) -> Option<(
    InternedId,
    &'a crate::rules::superweapon_type::SuperWeaponType,
)> {
    let house_supers = sim.super_weapons().get(&owner)?;
    let ares = rules.ares_form();
    for name in &rules.super_weapon_order {
        let Some(sw) = rules.super_weapon(name) else {
            continue;
        };
        if sw.kind != kind || sw.use_charge_drain || (ares && sw.money_amount != 0) {
            continue;
        }
        let Some(sw_type_id) = sim.interner().get(name) else {
            continue;
        };
        if house_supers
            .get(&sw_type_id)
            .is_some_and(|inst| inst.is_active() && inst.is_ready() && !inst.is_suspended())
        {
            return Some((sw_type_id, sw));
        }
    }
    None
}

/// Resolves the paired ChronoWarp superweapon type ID for a ChronoSphere.
fn find_chrono_warp(
    sim: &Simulation,
    rules: &RuleSet,
    sphere: &crate::rules::superweapon_type::SuperWeaponType,
) -> Option<InternedId> {
    if rules.ares_form() {
        let name = crate::sim::superweapon::ares_chrono_warp_for(rules, sphere)?;
        return sim.interner().get(name);
    }
    for name in &rules.super_weapon_order {
        let Some(sw) = rules.super_weapon(name) else {
            continue;
        };
        if sw.kind != SuperWeaponKind::ChronoWarp {
            continue;
        }
        let matches_pre = crate::sim::superweapon::pre_dependent(rules, sw)
            .is_none_or(|(_, pre)| pre.id.eq_ignore_ascii_case(&sphere.id));
        if matches_pre && let Some(id) = sim.interner().get(name) {
            return Some(id);
        }
    }
    None
}

#[allow(
    clippy::too_many_arguments,
    reason = "superweapon evaluation inputs, kept explicit"
)]
// Reserve most of the effect for combat. Use actual movement speed
// and the configured duration, with a small allowance for turning.
fn close_enough(speed: i32, range: i32, distance: i32, duration: i32) -> bool {
    if duration <= 0 { return distance <= 36*36; }
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed.max(0));
    let travel = (i64::from(step) * i64::from(duration) / (256 * 3)).clamp(0,10) as i32;
    distance <= (range.clamp(1,12) + travel).pow(2)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn curtain_keeps_time_to_fight_after_arrival() {
    assert!(close_enough(6,6,7*7,750));
    assert!(!close_enough(6,6,21*21,750));
    assert!(!close_enough(6,6,10*10,30));
    assert!(close_enough(10,1,5*5,750));
}

fn try_iron_curtain(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &[&Own],
    assemble: bool,
    log: &mut Vec<String>,
) {
    if assemble
        && let Some((shield, _)) = find_ready_super(sim, rules, view.owner, SuperWeaponKind::IronCurtain)
        && let Some(cell) = counter::shield_site(sim, rules, view, profiles)
    {
        orders.launch_super_weapon(shield, cell);
        log.push(format!("superweapon: Iron Curtain protects a threatened Chronosphere at {cell:?}"));
        return;
    }
    if assemble && state.curtain_party.is_some() {
        if find_ready_super(sim, rules, view.owner, SuperWeaponKind::IronCurtain).is_some()
            && allied::reserve_curtain(sim, rules, view, state) { return; }
        if party::lead(sim, rules, view, profiles, state, orders, log) { return; }
    }
    let Some((sw_type_id, _)) = find_ready_super(sim, rules, view.owner, SuperWeaponKind::IronCurtain) else {
        state.pair_wait[0] = None;
        return;
    };

    if state.curtain_party.is_none() && allied::reserve_curtain(sim, rules, view, state) {
        return;
    }
    // A local armor engagement can start while the global army is
    // still rallying. Do not wait for every front to switch to Advance.
    if state.mode == Mode::Advance || (assemble && state.mode != Mode::Retreat) {
        // Use a reachable ground objective. A target across a strait
        // cannot justify gathering armor or spending the charge.
        let objective = |u: &Own, e: &Seen| {
            !e.invulnerable
                && (e.kind.building() || e.kind == Kind::Vehicle)
                && distance_sq(e.cell, u.cell) <= 36 * 36
                && profiles.get(u.type_id).zip(profiles.get(e.type_id)).is_some_and(|(p, q)| p.rate_vs(q) > 0 && (!p.parasite || party::host(sim, rules, e)))
                && reach_of(sim, profiles, u).is_none_or(|r| reaches(sim, r, e.cell, 2))
        };
        // The hunt and rear guard remove parasites from the main column.
        // Consider those close to a host without redirecting a live chase.
        let reserve = view.army().filter(|u| assemble && !u.docked
            && profiles.get(u.type_id).is_some_and(|p| p.parasite && !p.naval)
            && !main.iter().any(|a| a.id == u.id)
            && !matches!(u.mission, Some(MissionType::Attack | MissionType::Enter))
            && !state.trips.iter().any(|trip| trip.passengers.contains(&u.id)));
        let mut candidates = Vec::new();
        for u in main.iter().copied().chain(reserve) {
            if u.kind != Kind::Vehicle || u.invulnerable || u.docked {
                continue;
            }
            if !assemble {
                if (state.wave.contains(&u.id) || state.relief.contains(&u.id))
                    && (distance_sq(u.cell, state.target_cell) <= 20 * 20
                        || view.contacts().any(|e| {
                            (e.kind == Kind::Defense || e.kind.fights())
                                && distance_sq(e.cell, u.cell) <= 12 * 12
                        }))
                {
                    candidates.push(u);
                }
                continue;
            }
            if u.in_team
                || u.deployed
                || u.on_bridge
                || u.deploy_transitioning
                || orders.held(u.id)
                || state.boarding.contains_key(&u.id)
                || state.raiders.contains_key(&u.id)
                || u.mission == Some(MissionType::Enter)
                || !profiles.get(u.type_id).is_some_and(|p| {
                    !p.naval
                        && !p.flies
                        && !p.organic
                        && p.speed > 0
                        && p.hits_land
                        && (p.rate_vs_buildings() > 0 || p.parasite)
                        && !p.repairs()
                        && p.ground_range < crate::sim::ai_tower_caps::SIEGE_RANGE
                })
            {
                continue;
            }
            // Keep marching while a freshly applied shield would mostly
            // expire on the road. Parasites need an actual vehicle victim.
            if view.contacts().any(|e| objective(u,e) && profiles.get(u.type_id).is_some_and(|p|
                close_enough(p.speed,p.ground_range,distance_sq(u.cell,e.cell),
                        rules.general.iron_curtain_duration))) {
                candidates.push(u);
            }
        }
        if assemble && grid::gather(sim, view, profiles, state, orders, &candidates, false) {
            return;
        }
        let mut best: Option<(i64, usize, (u16, u16))> = None;
        let centers: BTreeSet<_> = candidates
            .iter()
            .flat_map(|u| grid::square(u.cell).filter(move |&cell| assemble || cell == u.cell))
            .collect();
        for center in centers {
            if friendly_infantry_in_3x3(view, profiles, center) {
                continue;
            }
            let (cx, cy) = (i32::from(center.0), i32::from(center.1));
            // Never grant 45s invulnerability to an adjacent enemy tank or building.
            let enemy_shielded = view.contacts().any(|e| {
                if e.kind.building() {
                    building_overlaps_3x3(sim, rules, e.cell, e.type_id, center)
                } else {
                    e.kind != Kind::Infantry
                        && (i32::from(e.cell.0) - cx).abs() <= 1
                        && (i32::from(e.cell.1) - cy).abs() <= 1
                }
            });
            if enemy_shielded {
                continue;
            }
            let mut value: i64 = 0;
            let mut count: usize = 0;
            for &unit in &candidates {
                if (i32::from(unit.cell.0) - cx).abs() <= 1 && (i32::from(unit.cell.1) - cy).abs() <= 1 {
                    value += i64::from(profiles.get(unit.type_id).map_or(0, |p| p.cost));
                    count += 1;
                }
            }
            if count >= MIN_IC_PUSH_UNITS
                && value >= MIN_CLUSTER_VALUE
                && best.is_none_or(|(v, c, cell)| {
                    (count, value, std::cmp::Reverse(center)) > (c, v, std::cmp::Reverse(cell))
                })
            {
                best = Some((value, count, center));
            }
        }
        if let Some((value, count, cell)) = best {
            if assemble {
                // A lone skirmish must not spend the army's shield while
                // a larger formation can still be assembled. Under fire,
                // commit six vehicles rather than wait for the last three.
                let under_fire = view.contacts().any(|e| {
                    profiles.get(e.type_id).is_some_and(|p| {
                        p.ground_range > 0 && distance_sq(e.cell, cell) <= p.ground_range.min(64).pow(2)
                    })
                });
                let ready = if under_fire { 6 } else { 9 };
                if count < candidates.len().min(ready) {
                    return;
                }
            }
            if assemble && rules.general.iron_curtain_duration > 0 {
                // A small leading group may not spend the charge before
                // the rest arrive. Keep fighting if there is no good cast.
                let support = main.iter().filter(|u| !u.docked && !u.invulnerable
                    && u.kind == Kind::Vehicle && distance_sq(u.cell,cell)<=12*12
                    && profiles.get(u.type_id).is_some_and(|p| p.speed>0 && p.hits_land
                        && !p.flies && !p.naval && !p.repairs() && !p.organic)).take(9).count();
                if count < 5 || count < support.min(7) { return; }
            }
            orders.launch_super_weapon(sw_type_id, cell);
            if assemble {
                let push: Vec<_> =
                    candidates.iter().copied().filter(|u| grid::inside(u.cell, cell)).collect();
                let dest = view
                    .contacts()
                    .filter(|e| push.iter().any(|u| objective(u, e)))
                    .min_by_key(|e| (distance_sq(cell, e.cell), e.id))
                    .map_or(state.target_cell, |e| e.cell);
                for u in &push {
                    state.orders.remove(&u.id);
                }
                let mut taken = BTreeSet::new();
                for u in &push {
                    if profiles.get(u.type_id).is_some_and(|p| p.parasite)
                        && let Some(target) = view.contacts().filter(|e| objective(u,e))
                            .min_by_key(|e| (taken.contains(&e.id), distance_sq(u.cell,e.cell), e.id))
                    {
                        taken.insert(target.id);
                        orders.attack(state, &[*u], target);
                    } else {
                        orders.attack_move(state, &[*u], dest);
                    }
                }
                for u in push {
                    if let Some(o) = state.orders.get_mut(&u.id)
                        && matches!(o.kind, ATTACK_MOVE | ATTACK)
                    {
                        o.kind = CURTAIN_CHARGE;
                    }
                    orders.hold(u.id);
                }
            }
            log.push(format!(
                "superweapon: Iron Curtain on {} advancing vehicles worth {} at {:?}",
                count, value, cell
            ));
            return;
        }
    }

    // Priority 2: Save a critical friendly building under heavy attack.
    let best_building = view
        .own
        .iter()
        .filter(|b| b.kind.building() && !b.invulnerable)
        .filter(|b| !friendly_infantry_in_3x3(view, profiles, b.cell))
        .filter_map(|b| {
            let profile = profiles.get(b.type_id)?;
            if b.hp * 100 >= profile.hp.max(1) * 55 {
                return None;
            }
            let ty = sim.interner().object_type(b.type_id, rules)?;
            let critical = ty.construction_yard
                || ty.super_weapon.is_some()
                || ty.factory_type().is_some()
                || profile.refinery
                || rules.build_tech_types.iter().any(|n| n.eq_ignore_ascii_case(&ty.id));
            if assemble {
                // Only interrupt a future push to prevent an imminent,
                // expensive loss. A passing scout is not a siege.
                if b.hp * 3 >= profile.hp.max(1)
                    || (!ty.construction_yard
                        && ty.super_weapon.is_none()
                        && !(critical
                            && profile.cost >= 1500
                            && view.own.iter().filter(|u| u.type_id == b.type_id).count() == 1))
                {
                    return None;
                }
                if view.contacts().any(|e| {
                    if e.kind.building() {
                        building_overlaps_3x3(sim, rules, e.cell, e.type_id, b.cell)
                    } else {
                        grid::inside(e.cell, b.cell) && e.kind != Kind::Infantry
                    }
                }) {
                    return None;
                }
                if !view.contacts().any(|e| {
                    profiles.get(e.type_id).is_some_and(|p| {
                        p.rate_vs(profile) > 0
                            && sim.entities().attack_target_of(e.id).and_then(|t| t.object_id()) == Some(b.id)
                    })
                }) {
                    return None;
                }
                return Some((building_worth(profiles, b.type_id), b.id, b.cell, b.type_id));
            }
            if !critical {
                return None;
            }
            let threatened =
                view.contacts().any(|e| e.kind.fights() && distance_sq(e.cell, b.cell) <= 12 * 12);
            threatened.then_some((building_worth(profiles, b.type_id), b.id, b.cell, b.type_id))
        })
        .max_by_key(|&(worth, id, _, _)| (worth, std::cmp::Reverse(id)));

    if let Some((_, _, cell, type_id)) = best_building {
        orders.launch_super_weapon(sw_type_id, cell);
        log.push(format!(
            "superweapon: Iron Curtain saves {} at {:?}",
            sim.interner().resolve(type_id),
            cell
        ));
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "superweapon evaluation inputs, kept explicit"
)]
fn try_chronosphere(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &[&Own],
    naval: &[&Own],
    enemy_buildings: &[(u64, (u16, u16), InternedId)],
    log: &mut Vec<String>,
) -> Vec<u64> {
    allied::bombard(sim, rules, view, state, orders);
    let crew: Vec<_> = main.iter().copied().filter(|u| orders.warp_member(u.id) && !orders.held(u.id)).collect();
    let race = tuning.next_gen && !crew.is_empty() && counter::contested(sim, rules, view);
    let pressure = if tuning.next_gen && (race
        || find_ready_super(sim, rules, view.owner, SuperWeaponKind::ChronoSphere).is_some())
    {
        counter::pressure(sim, rules, view, profiles)
    } else { counter::Pressure::default() };
    let exposed = pressure.remaining.is_some();
    let returning = crew.iter().any(|u| state.orders.get(&u.id)
        .is_some_and(|o| grid::screened(o, view.frame) || grid::closing(o, view.frame)));

    let Some((sphere_id, sphere_sw)) =
        find_ready_super(sim, rules, view.owner, SuperWeaponKind::ChronoSphere)
    else {
        state.pair_wait[1] = None;
        if race && !exposed && counter::screen(sim, rules, view, profiles, state, orders, &crew) {
            return grid::assembling(&crew, state, orders);
        }
        // A short recharge in the rules is only an estimate until the
        // launcher is online. Keep the factory exit clear even then.
        let final_approach = tuning.next_gen
            && sphere_eta(sim, rules, view.owner).is_some_and(|eta| eta <= countdown::FINAL_APPROACH);
        if !final_approach && tuning.next_gen && state.warp_plan.is_some() {
            if !crew.is_empty() {
                grid::gather(sim, view, profiles, state, orders, &crew, true);
            }
            return grid::assembling(&crew, state, orders);
        }
        if final_approach && !enemy_buildings.is_empty() && state.mode != Mode::Retreat {
            let mut waiting: Vec<_> = main.iter().copied().filter(|u| {
                !out_with_attack(state, u.id) && !orders.held(u.id)
                    && (orders.warp_member(u.id) || distance_sq(u.cell, view.base_center) <= 32 * 32)
            }).collect();
            // Keep the last cells open for guns leaving the factory.
            // Ordinary armor can still gather when no raid is planned.
            let gun = |u: &&Own| profiles.get(u.type_id).is_some_and(|p| p.chrono_striker);
            if state.warp_plan.is_some_and(|p| p.net > 0)
                && waiting.iter().copied().filter(gun).count() >= strike::MIN_GUNS
            {
                waiting.retain(gun);
            }
            if !grid::gather(sim,view,profiles,state,orders,&waiting,true)
                && let Some((center,ids,_))=find_friendly_chrono_cluster(view,profiles,&waiting,true)
                && ids.len()==9 {
                // A full square has no move left to issue. Its assembly
                // still owns the vehicles until the next launch decision.
                for &id in &ids {
                    grid::mark_assembled(state, id, center, view.frame);
                    if view.unit(id).is_some_and(|u| u.mission == Some(MissionType::Move)) {
                        orders.push([Command::Stop { entity_id: id }]);
                    }
                    orders.hold(id);
                }
                return ids;
            }
            return grid::assembling(&waiting, state, orders);
        }
        return Vec::new();
    };
    let Some(warp_id) = find_chrono_warp(sim, rules, sphere_sw) else {
        return Vec::new();
    };

    // A vehicle can still be visible at its old coordinates for several
    // frames after the engine has committed it to another teleport.
    let available_now = |id| !tuning.next_gen || !relocation::in_transit(sim, id);
    let siege_at = |src| {
        view.contacts().any(|e| grid::inside(e.cell, src) && available_now(e.id) && siege_in_range(e, view, profiles))
    };
    let emergency_at = |src| {
        siege_at(src) || (distance_sq(src, view.base_center) <= 16 * 16
            && view.contacts().any(|e| grid::inside(e.cell, src) && e.kind.fights() && !e.invulnerable && available_now(e.id)))
    };
    let armor = enemy_cluster(view, profiles, false, tuning.next_gen, available_now)
        .filter(|&(cell, _, _)| !tuning.next_gen || !pure_terrain(sim, cell, true));
    let navy = tuning.next_gen.then(|| enemy_cluster(view, profiles, true, true, available_now)).flatten();
    // A bigger cluster far from home must not hide a live raid. Compare
    // removing the raiders with the return on a ready building strike.
    let raiders = (!pressure.attackers.is_empty()).then(|| {
        enemy_cluster(view, profiles, false, true, |id| pressure.attackers.contains(&id))
    }).flatten();
    let raid_at = |src| raiders.is_some_and(|(cell, _, _)| cell == src);
    let target = if tuning.next_gen {
        [(raiders, true), (armor, true), (navy, false)].into_iter()
            .filter_map(|(cluster, water)| removal(sim, rules, view, memory, profiles, cluster?, water))
            .chain(relocation::aircraft::attack(sim, rules, view, profiles))
            .max_by_key(|&((src, value, _), _, _)| (siege_at(src), raid_at(src), emergency_at(src), value))
    } else {
        armor.zip(find_water_3x3(sim, view)).map(|(cluster, dest)| (cluster, dest, "sinks"))
    };
    let remove_enemy = |orders: &mut Orders<'_>, log: &mut Vec<String>| {
        if let Some(((src, value, count), dest, action)) = target {
            orders.launch_super_weapon(sphere_id, src);
            orders.launch_super_weapon(warp_id, dest);
            log.push(format!("superweapon: Chronosphere {action} {count} enemy units scored {value} from {src:?} to {dest:?}"));
        }
        Vec::new()
    };
    // Do not project the positions of mobile enemy units through a
    // recharge. A current threat to the base can interrupt assembly.
    let kill = target.map_or(0, |((_, value, _), _, _)| value);
    let counterstrike = target.is_some_and(|((src, _, _), _, _)| raid_at(src));
    let emergency = !counterstrike && target.is_some_and(|((src, _, _), _, _)| emergency_at(src));
    if (!tuning.next_gen && target.is_some()) || tuning.next_gen && (state.mode == Mode::Retreat || emergency) {
        return remove_enemy(orders, log);
    }
    let available: Vec<_> = main.iter().copied()
        .filter(|u| !orders.held(u.id) && !out_with_attack(state, u.id) && available_now(u.id))
        .collect();
    let main = if tuning.next_gen { &available[..] } else { main };
    // A forecast is not a ready squad. Do not spend a live opportunity
    // waiting for tanks that may still be in production. A formed raid
    // competes on its actual net return below.
    let drop = find_friendly_chrono_cluster(view, profiles, main, tuning.next_gen);
    let guns = drop.as_ref().map_or(0, |(_,ids,_)| strike::guns(view, profiles, ids));
    let demolition = tuning.next_gen && guns >= strike::MIN_GUNS;
    // Hold the alternate square only while it is safer to wait. A live
    // kill worth more than the raid is still available during the standoff.
    // A small raid on the yard alone need not consume a much stronger
    // counterattack. Do clear a direct threat to the launcher immediately
    // when we have no legal strike to compare with it.
    let urgent_counter = counterstrike && (exposed || crew.len() < strike::MIN_GUNS
        || state.warp_plan.is_none_or(|p| kill >= p.net));
    if urgent_counter && !demolition {
        return remove_enemy(orders, log);
    }
    if !demolition && !counterstrike && (race || returning) && !exposed
        && kill > 0 && state.warp_plan.is_some_and(|p| kill >= p.net)
    {
        return remove_enemy(orders, log);
    }
    if !urgent_counter && race && !exposed && counter::screen(sim, rules, view, profiles, state, orders, &crew) {
        return grid::assembling(&crew, state, orders);
    }
    // Four is a minimum. Wait for every reachable reinforcement still
    // closing on the square, unless the launcher will be lost first.
    let rival = (!crew.is_empty()).then(|| {
        view.enemies.iter().filter_map(|&owner| sphere_eta(sim, rules, owner)).min()
    }).flatten();
    let deadline = counter::window(pressure.remaining, rival);
    let at_risk = deadline.is_some();
    let assembling = if let Some((cell, _, _)) = &drop {
        guns < crew.len() && grid::can_grow(sim, view, profiles, state, &crew, *cell, deadline)
    } else { returning };
    if !urgent_counter && assembling && crew.len() >= strike::MIN_GUNS
        && grid::gather(sim, view, profiles, state, orders, &crew, true)
    {
        return grid::assembling(&crew, state, orders);
    }
    if demolition && guns < 9 && crew.len() < 9 && !at_risk && target.is_none()
        && let Some((src, ids, _)) = &drop
        && ids.iter().all(|id| orders.warp_member(*id))
        && counter::leaving_factory(sim, rules, view, profiles, state, &crew, *src)
    {
        for &id in ids {
            grid::mark_assembled(state, id, *src, view.frame);
            orders.hold(id);
        }
        return ids.clone();
    }
    let ready = drop.as_ref().is_some_and(|(_,ids,_)| strike::ready(ids.len(), guns));
    if tuning.next_gen && !demolition && !enemy_buildings.is_empty() && target.is_none()
        && grid::gather(sim, view, profiles, state, orders, main, true)
    {
        return grid::assembling(main, state, orders);
    }
    if tuning.next_gen && target.is_none() && !ready
        && let Some((id, src, dest)) = sea_transfer(sim, view, profiles, tuning, orders, naval)
    {
        orders.launch_super_weapon(sphere_id, src);
        orders.launch_super_weapon(warp_id, dest);
        orders.hold(id);
        log.push(format!("superweapon: Chronosphere moves ship {id} from {src:?} to {dest:?}"));
        return vec![id];
    }
    // Preserve a live kill or an assembled attack. A boarded spy can
    // otherwise use a clear landing that lines up with the current rear exit.
    if tuning.next_gen && target.is_none() && !state.insertions.is_empty()
        && !ready
        && let Some((id,src,dest))=infiltration::delivery(sim,rules,view,memory,profiles,state,sphere_sw)
    {
        orders.launch_super_weapon(sphere_id,src);
        orders.launch_super_weapon(warp_id,dest);
        orders.hold(id);
        log.push(format!("superweapon: deliver spy carrier {id} from {src:?} to {dest:?}"));
        return vec![id];
    }
    let evaluate = |(src, squad_ids, value): ((u16,u16),Vec<u64>,i64)| {
        let guns = strike::guns(view, profiles, &squad_ids);
        if tuning.next_gen && !strike::ready(squad_ids.len(), guns) {
            return None;
        }
        let offsets: Vec<_> = squad_ids
            .iter()
            .filter_map(|&id| view.unit(id))
            .map(|u| {
                (
                    i32::from(u.cell.0) - i32::from(src.0),
                    i32::from(u.cell.1) - i32::from(src.1),
                )
            })
            .collect();
        let payload: Vec<_> = squad_ids.iter().filter_map(|&id| profiles.get(view.unit(id)?.type_id)).collect();
        let replacement = squad_ids.iter().filter_map(|&id| {
            let ty = sim.interner().object_type(view.unit(id)?.type_id, rules)?;
            Some(i64::from(crate::sim::world::cost_of(sim.interner(), sim.houses(), view.owner, ty, rules).max(1)))
        }).sum::<i64>();
        let aim = find_chrono_landing(
            sim,
            rules,
            view,
            memory,
            profiles,
            tuning,
            state,
            enemy_buildings,
            if tuning.next_gen { replacement } else { value },
            &offsets,
            &payload,
            false,
        )?;
        Some((src, squad_ids, value, guns, aim))
    };
    // A siege square may not have a legal landing. Keep the ordinary
    // armor option when its footprint fits and it can beat the live kill.
    let mut attack = drop.and_then(evaluate);
    if demolition && attack.as_ref().is_none_or(|a| !forecast::prefer_raid(a.4.3, kill)) {
        attack = source_square(view, profiles, main, true, true).and_then(evaluate);
    }
    let Some((src, squad_ids, value, guns, (target_id, target_cell, landing, net))) = attack else {
        return remove_enemy(orders, log);
    };
    let demolition = tuning.next_gen && guns >= strike::MIN_GUNS;
    if tuning.next_gen && !forecast::prefer_raid(net, kill) {
        return remove_enemy(orders, log);
    }

    if !counterstrike && !at_risk && squad_ids.len() >= 2
        && !view.contacts().any(|e| {
            profiles.get(e.type_id).is_some_and(|p| {
                let range = p.ground_range.clamp(0, 512);
                range > 0 && distance_sq(src, e.cell) <= (range + 2).pow(2)
            })
        })
        && allied::await_curtain(sim, rules, view, state)
    {
        for &id in &squad_ids {
            if view.unit(id).is_some_and(|u| {
                matches!(u.mission, Some(MissionType::Move | MissionType::Attack))
            }) {
                orders.push([Command::Stop { entity_id: id }]);
                state.orders.remove(&id);
            }
            orders.hold(id);
        }
        return squad_ids;
    }
    orders.launch_super_weapon(sphere_id, src);
    orders.launch_super_weapon(warp_id, landing);
    state.wave.retain(|id| !squad_ids.contains(id));
    if demolition {
        state.demolition_raid.extend_from_slice(&squad_ids);
    }
    for &id in &squad_ids {
        state.raiders.insert(id, target_id);
    }
    log.push(format!(
        "superweapon: Chronosphere drops {} vehicles worth {} from {:?} to {:?} onto {} at {:?}",
        squad_ids.len(),
        value,
        src,
        landing,
        memory
            .objects
            .get(&target_id)
            .map_or("?", |o| sim.interner().resolve(o.type_id)),
        target_cell
    ));
    squad_ids
}

fn is_sinkable_enemy_vehicle(profile: &Profile) -> bool {
    matches!(profile.kind, Kind::Vehicle | Kind::Harvester | Kind::Mcv)
        && !profile.flies
        && !profile.naval
        && !matches!(
            profile.zone,
            MovementZone::Amphibious
                | MovementZone::AmphibiousCrusher
                | MovementZone::AmphibiousDestroyer
                | MovementZone::Water
                | MovementZone::WaterBeach
        )
}

// A ship can bombard an outlying building from beyond the base radius.
// Use the effective weapon and armor, not the distance to the yard.
fn siege_in_range(enemy: &Seen, view: &View, profiles: &Profiles) -> bool {
    let Some(gun) = profiles.get(enemy.type_id) else { return false };
    enemy.kind == Kind::Naval && !enemy.invulnerable && gun.hits_land
        && gun.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE
        && view.own.iter().any(|u| {
            u.kind.building() && distance_sq(enemy.cell, u.cell) <= (gun.ground_range.min(64) + 2).pow(2)
                && profiles.get(u.type_id).is_some_and(|asset| gun.rate_vs(asset) > 0)
        })
}

fn enemy_cluster(
    view: &View, profiles: &Profiles, ships: bool, adaptive: bool, available: impl Fn(u64) -> bool,
) -> Option<((u16, u16), i64, usize)> {
    cluster_in_square(view, profiles, ships, adaptive, false, available)
}

fn cluster_in_square(
    view: &View, profiles: &Profiles, ships: bool, adaptive: bool, landing: bool,
    available: impl Fn(u64) -> bool,
) -> Option<((u16, u16), i64, usize)> {
    // Tally each cell once. Score the nine cells around each tank,
    // keeping friendly fire exclusions and a total tie break by cell.
    use vera20k_util::util::lookup_hash::LookupMap;
    let mut cells = LookupMap::<(u16, u16), (i64, usize, bool)>::default();
    let mut urgent = BTreeSet::new();
    for enemy in view.contacts().filter(|e| !e.invulnerable && !e.on_bridge && e.hp > 0) {
        if let Some(profile) = profiles
            .get(enemy.type_id)
            .filter(|p| if ships {
                p.naval && matches!(p.zone, MovementZone::Water | MovementZone::WaterBeach)
                    && p.kind == Kind::Naval
            } else {
                is_sinkable_enemy_vehicle(p)
            })
        {
            if !available(enemy.id) { continue; }
            let (worth, count, _) = cells.entry(enemy.cell).or_default();
            if adaptive && ships && siege_in_range(enemy, view, profiles) {
                urgent.insert(enemy.cell);
            }
            *worth += i64::from(profile.cost.max(0));
            *count += 1;
        }
    }
    if cells.is_empty() {
        return None;
    }
    // The center of a partially filled landing square may be empty.
    // A click there still catches all four corners. Keep the legacy search.
    if landing {
        let gaps: Vec<_> = cells.keys().copied().flat_map(grid::square)
            .filter(|&center| !cells.contains_key(&center) && grid::square(center)
                .filter(|c| cells.contains_key(c)).take(2).count() == 2)
            .collect();
        for center in gaps {
            cells.entry(center).or_default();
        }
    }
    for unit in view.own.iter().filter(|u| !u.kind.building()) {
        cells.entry(unit.cell).or_default().2 = true;
    }
    for ally in view
        .allies
        .iter()
        .filter(|u| !u.category.is_structure())
    {
        cells.entry(ally.cell).or_default().2 = true;
    }
    cells
        .iter()
        .filter_map(|(&(x, y), &(_, count, _))| {
            if count == 0 && !landing {
                return None;
            }
            let (mut value, mut tanks) = (0, 0);
            let mut siege = false;
            for row in y.saturating_sub(1)..=y.saturating_add(1) {
                for col in x.saturating_sub(1)..=x.saturating_add(1) {
                    if let Some(&(worth, n, friendly)) = cells.get(&(col, row)) {
                        if friendly {
                            return None;
                        }
                        siege |= urgent.contains(&(col, row));
                        value += worth;
                        tanks += n;
                    }
                }
            }
            // Score miners at replacement cost against the same cast
            // budget as tanks. Only a siege in progress bypasses it.
            let floor = if siege { 1 } else if ships { 2000 } else { MIN_CLUSTER_VALUE };
            (value >= floor).then_some((siege, value, tanks, count > 0, std::cmp::Reverse((x, y))))
        })
        .max()
        .map(|(_, value, count, _, std::cmp::Reverse(cell))| (cell, value, count))
}

fn is_pure_water_3x3(sim: &Simulation, center: (u16, u16)) -> bool {
    pure_terrain(sim, center, true)
}

fn pure_terrain(sim: &Simulation, center: (u16, u16), water: bool) -> bool {
    let Some(grid) = sim.zone_grid() else {
        return false;
    };
    let (Some(water_map), Some(land_map)) = (
        grid.map_for(MovementZone::Water),
        grid.map_for(MovementZone::Normal),
    ) else {
        return false;
    };
    let terrain = sim.resolved_terrain();
    let (cx, cy) = (i32::from(center.0), i32::from(center.1));
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (x, y) = (cx + dx, cy + dy);
            if x < 1 || y < 1 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                return false;
            }
            let (ux, uy) = (x as u16, y as u16);
            if (water_map.zone_at(ux, uy, MovementLayer::Ground) != ZONE_INVALID) != water
                || (land_map.zone_at(ux, uy, MovementLayer::Ground) != ZONE_INVALID) == water
            {
                return false;
            }
            if terrain
                .and_then(|t| t.cell(ux, uy))
                .is_some_and(|c| c.bridge_facts.has_structural_bridge())
            {
                return false;
            }
        }
    }
    true
}

fn find_water_3x3(sim: &Simulation, view: &View) -> Option<(u16, u16)> {
    find_square(view, |cell| is_pure_water_3x3(sim, cell))
}

fn find_square(view: &View, accepts: impl Fn((u16, u16)) -> bool) -> Option<(u16, u16)> {
    let (w, h) = view.map_size;
    if w < 4 || h < 4 {
        return None;
    }
    // Coarse deterministic lattice scan (step 4 cells) keeps cost negligible.
    let mut y = 2u16;
    while y.saturating_add(2) < h {
        let mut x = 2u16;
        while x.saturating_add(2) < w {
            let cell = (x, y);
            if accepts(cell) {
                return Some(cell);
            }
            let Some(next_x) = x.checked_add(4) else {
                break;
            };
            x = next_x;
        }
        let Some(next_y) = y.checked_add(4) else {
            break;
        };
        y = next_y;
    }
    None
}

fn find_friendly_chrono_cluster(
    view: &View,
    profiles: &Profiles,
    main: &[&Own],
    prefer_strikers: bool,
) -> Option<((u16, u16), Vec<u64>, i64)> {
    source_square(view, profiles, main, prefer_strikers, false)
}

fn source_square(
    view: &View, profiles: &Profiles, main: &[&Own],
    prefer_strikers: bool, ordinary_only: bool,
) -> Option<((u16, u16), Vec<u64>, i64)> {
    let vehicles: Vec<&Own> = main
        .iter()
        .copied()
        .filter(|u| {
            u.kind == Kind::Vehicle
                && !u.docked
                && !u.deployed
                && !u.deploy_transitioning
                && !u.invulnerable
        })
        .collect();
    let mut best: Option<(usize, i64, usize, (u16, u16), Vec<u64>)> = None;
    // A ring with its middle slot still empty has no central anchor.
    let centers: BTreeSet<_> = vehicles.iter().flat_map(|u| grid::square(u.cell))
        .filter(|&c| prefer_strikers || vehicles.iter().any(|u| u.cell == c)).collect();
    for center in centers {
        // CRITICAL: Chronosphere kills infantry and organic units in the 3x3 box!
        if friendly_infantry_in_3x3(view, profiles, center) {
            continue;
        }
        let (cx, cy) = (i32::from(center.0), i32::from(center.1));
        // Never warp allied units, non-combat/excluded own units (Harvester,
        // MCV, Transport, scout, etc.), or enemy vehicles along with our squad.
        let bystander_inside = view.allies.iter().any(|a| {
            !a.category.is_structure()
                && (i32::from(a.cell.0) - cx).abs() <= 1
                && (i32::from(a.cell.1) - cy).abs() <= 1
        }) || view.own.iter().any(|u| {
            !u.kind.building()
                && (i32::from(u.cell.0) - cx).abs() <= 1
                && (i32::from(u.cell.1) - cy).abs() <= 1
                && !vehicles.iter().any(|v| v.id == u.id)
        }) || view.contacts().any(|e| {
            !e.kind.building()
                && (i32::from(e.cell.0) - cx).abs() <= 1
                && (i32::from(e.cell.1) - cy).abs() <= 1
        });
        if bystander_inside {
            continue;
        }
        let mut strikers = 0;
        let mut ids = Vec::new();
        let mut value: i64 = 0;
        for &u in &vehicles {
            if (i32::from(u.cell.0) - cx).abs() <= 1 && (i32::from(u.cell.1) - cy).abs() <= 1 {
                ids.push(u.id);
                if let Some(profile) = profiles.get(u.type_id) {
                    strikers += usize::from(prefer_strikers && profile.chrono_striker);
                    value += i64::from(profile.cost);
                }
            }
        }
        if ordinary_only && (strikers >= strike::MIN_GUNS || !strike::ready(ids.len(), strikers)) {
            continue;
        }
        ids.sort_unstable();
        if ids.len() >= MIN_CHRONO_DROP_UNITS
            && value >= MIN_CLUSTER_VALUE
            && best.as_ref().is_none_or(|&(p, v, c, cell, _)| {
                let rank = |guns, count, cost, at| {
                    let raid = guns >= strike::MIN_GUNS;
                    (raid, raid.then_some(guns), prefer_strikers.then_some(count),
                        guns, cost, count, std::cmp::Reverse(at))
                };
                rank(strikers, ids.len(), value, center) > rank(p, c, v, cell)
            })
        {
            best = Some((strikers, value, ids.len(), center, ids));
        }
    }
    best.map(|(_, v, _, cell, ids)| (cell, ids, v))
}

fn building_overlaps_3x3(
    sim: &Simulation,
    rules: &RuleSet,
    origin: (u16, u16),
    type_id: InternedId,
    center: (u16, u16),
) -> bool {
    let (fw, fh) = sim
        .interner()
        .object_type(type_id, rules)
        .map_or((3i32, 3i32), |ty| {
            let (w, h) = ty.foundation.dimensions();
            (i32::from(w.max(1)), i32::from(h.max(1)))
        });
    let (bx, by) = (i32::from(origin.0), i32::from(origin.1));
    let (cx, cy) = (i32::from(center.0), i32::from(center.1));
    bx <= cx + 1 && bx + fw - 1 >= cx - 1 && by <= cy + 1 && by + fh - 1 >= cy - 1
}

/// The occupants do not change between candidate landing cells. Keep
/// building footprints as rectangles and index mobile blockers by cell.
struct LandingObstacles {
    cells: BTreeSet<(u16, u16)>,
    buildings: BTreeSet<((u16, u16), InternedId)>,
}

impl LandingObstacles {
    fn read(sim: &Simulation, rules: &RuleSet, view: &View, memory: &Memory, crush: bool) -> Self {
        let mut cells = BTreeSet::new();
        let mut buildings = BTreeSet::new();
        for b in memory.objects.values().filter(|b| b.building) {
            buildings.insert((b.cell, b.type_id));
        }
        for unit in &view.own {
            if unit.kind.building() {
                buildings.insert((unit.cell, unit.type_id));
            } else {
                cells.insert(unit.cell);
            }
        }
        for unit in &view.allies {
            if unit.category.is_structure() {
                buildings.insert((unit.cell, unit.type_id));
            } else {
                cells.insert(unit.cell);
            }
        }
        let mut occupied = BTreeSet::new();
        for e in view.contacts() {
            if e.kind.building() {
                buildings.insert((e.cell, e.type_id));
            } else if !crush || e.invulnerable || e.on_bridge || e.hp <= 0
                // A warp removes only one occupant. The bridge layer also
                // takes precedence over any unit standing underneath it.
                || !occupied.insert(e.cell)
                || sim.resolved_terrain().and_then(|terrain| terrain.cell(e.cell.0, e.cell.1))
                    .is_some_and(|cell| cell.bridge_facts.has_structural_bridge())
                || !matches!(e.kind, Kind::Infantry | Kind::Vehicle | Kind::Harvester
                    | Kind::Engineer | Kind::Mcv)
                || sim.interner().object_type(e.type_id, rules)
                    .is_none_or(|ty| ty.considered_aircraft || ty.jumpjet || ty.naval)
            {
                cells.insert(e.cell);
            }
        }
        Self { cells, buildings }
    }
}

fn is_clear_land_3x3(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    obstacles: &LandingObstacles,
    center: (u16, u16),
) -> bool {
    let Some(land_map) = sim
        .zone_grid()
        .and_then(|g| g.map_for(MovementZone::Normal))
    else {
        return false;
    };
    let (w, h) = view.map_size;
    let (cx, cy) = (i32::from(center.0), i32::from(center.1));
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (x, y) = (cx + dx, cy + dy);
            if x < 1 || y < 1 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                return false;
            }
            let (ux, uy) = (x as u16, y as u16);
            if (w > 0 && ux >= w) || (h > 0 && uy >= h) {
                return false;
            }
            if obstacles.cells.contains(&(ux, uy))
                || land_map.zone_at(ux, uy, MovementLayer::Ground) == ZONE_INVALID
            {
                return false;
            }
        }
    }
    !obstacles.buildings.iter().any(|&(cell, id)| {
        building_overlaps_3x3(sim, rules, cell, id, center)
    })
}

// Compare the best approach to each building. Every 10 credits of net
// landing value contribute one point alongside the strategic target score.
fn destination_score(priority: i64, defense: i64, quality: i64) -> i64 {
    priority * 1000 / (500 + defense) + quality / 10
}

/// Only the occupied source offsets land a vehicle. A victim in an empty
/// corner of the square contributes nothing. Count return fire per arrival.
fn landing_score(
    contacts: &[&Seen],
    profiles: &Profiles,
    center: (u16, u16),
    offsets: &[(i32, i32)],
) -> i64 {
    let mut score = 0;
    for &e in contacts {
        let Some(p) = profiles.get(e.type_id) else {
            continue;
        };
        let dx = i32::from(e.cell.0) - i32::from(center.0);
        let dy = i32::from(e.cell.1) - i32::from(center.1);
        if dx.abs() > 32 || dy.abs() > 32 {
            continue;
        }
        if offsets.contains(&(dx, dy))
            && !e.invulnerable
            && !e.on_bridge
            && !p.flies
            && !e.kind.building()
        {
            score += i64::from(p.cost.max(0));
        } else if p.ground_range > 0 {
            for &(x, y) in offsets {
                if (x - dx).pow(2) + (y - dy).pow(2) <= p.ground_range.saturating_add(1).saturating_pow(2) {
                    score -= i64::from(p.cost.clamp(100, 3000)) / 12;
                }
            }
        }
    }
    score
}

#[allow(
    clippy::too_many_arguments,
    reason = "landing site selection inputs, kept explicit"
)]
fn find_chrono_landing(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
    enemy_buildings: &[(u64, (u16, u16), InternedId)],
    squad_value: i64,
    offsets: &[(i32, i32)],
    payload: &[&Profile],
    forecast: bool,
) -> Option<(u64, (u16, u16), (u16, u16), i64)> {
    let mut best: Option<(i64, u64, (u16, u16), (u16, u16), i64)> = None;
    let obstacles = LandingObstacles::read(sim, rules, view, memory, tuning.next_gen && !rules.ares());
    // Only occupied source offsets crush an enemy. An uncovered
    // vehicle in a gap would block the allied curtain after landing.
    let pair = tuning.next_gen && !forecast && offsets.len() >= 2
        && crate::sim::commander_bridge::strike_partners(sim, rules, view.owner)
            .into_iter().any(|owner| {
                find_ready_super(sim, rules, owner, SuperWeaponKind::IronCurtain).is_some()
            });
    let protected = pair && allied::can_credit_curtain(sim, rules, view.owner);
    let mut blockers = BTreeSet::new();
    if pair {
        for e in view.contacts().filter(|e| !e.kind.building() && !relocation::in_transit(sim, e.id)) {
            if sim.entities().get(e.id).is_some_and(|u| u.category() == EntityCategory::Unit)
                && !profiles.get(e.type_id).is_some_and(|p| p.organic)
            {
                blockers.insert(e.cell);
            }
        }
    }
    for &(id, cell, type_id) in enemy_buildings {
        let Some(ty) = sim.interner().object_type(type_id, rules) else {
            continue;
        };
        let priority = if ty.construction_yard || ty.super_weapon.is_some() {
            400
        } else if rules
            .build_tech_types
            .iter()
            .any(|n| n.eq_ignore_ascii_case(&ty.id))
        {
            360
        } else if tuning.next_gen && (ty.refinery || ty.ore_purifier || ty.factory_plant) {
            385
        } else if ty.power > 0 {
            320
        } else if super::super::model::is_refinery(rules, ty) || ty.factory_type().is_some() {
            300
        } else {
            continue;
        };
        let local_def = enemy_near(memory, profiles, cell, tuning.guard_radius, true);
        let max_def = if state.mode == Mode::Advance {
            squad_value * 110 / 100
        } else {
            squad_value * 75 / 100
        };
        if !tuning.next_gen && local_def.value > max_def {
            continue;
        }
        // Look for a clear 3x3 land patch 4..=7 cells away.
        let mut landing = None;
        // A ring reaches seven cells on each axis. The score looks another
        // 32 cells out, so a 56-cell search covers even the opposite corners.
        let contacts = if tuning.next_gen {
            view.nearby(std::iter::once((cell, 56)), |e| !relocation::in_transit(sim, e.id))
        } else {
            Vec::new()
        };
        let mut quality = i64::MIN;
        'ring: for r in 4..=7i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let (x, y) = (i32::from(cell.0) + dx, i32::from(cell.1) + dy);
                    if x < 2 || y < 2 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                        continue;
                    }
                    let cand = (x as u16, y as u16);
                    let score = if tuning.next_gen {
                        let blocked = !blockers.is_empty() && exposed_gap(cand, offsets, &blockers);
                        landing_score(&contacts, profiles, cand, if forecast { &[] } else { offsets })
                            - if blocked { squad_value } else { 0 }
                            - i64::from((dx * dx + dy * dy).saturating_sub(49)) * 4
                    } else {
                        0
                    };
                    if score > quality && is_clear_land_3x3(sim, rules, view, &obstacles, cand) {
                        quality = score;
                        landing = Some(cand);
                        if !tuning.next_gen {
                            break 'ring;
                        }
                    }
                }
            }
        }
        let Some(landing) = landing else {
            continue;
        };
        let net = if tuning.next_gen {
            // Count only cover available for this actual landing. A
            // missing tank can leave a hostile vehicle inside the shield.
            let protection = if protected && !exposed_gap(landing, offsets, &blockers) {
                rules.general.iron_curtain_duration
            } else { 0 };
            forecast::net_value(profiles, payload, enemy_buildings, &contacts, landing,
                offsets, squad_value, forecast, !rules.ares(), protection)
        } else { 0 };
        let score = destination_score(priority, local_def.value, quality) + net;
        if best.is_none_or(|(s, other_id, ..)| score > s || (score == s && id < other_id)) {
            best = Some((score, id, cell, landing, net));
        }
    }
    best.map(|(_, id, cell, landing, net)| (id, cell, landing, net))
}

#[cfg(all(test, tests_sim_commander))]
pub(super) fn find_enemy_armor_cluster_for_test(
    view: &View,
    profiles: &Profiles,
) -> Option<((u16, u16), i64, usize)> {
    enemy_cluster(view, profiles, false, true, |_| true)
}

#[cfg(all(test, tests_sim_commander))]
pub(super) fn find_friendly_chrono_cluster_for_test(
    view: &View,
    profiles: &Profiles,
    main: &[&Own],
) -> Option<((u16, u16), Vec<u64>, i64)> {
    find_friendly_chrono_cluster(view, profiles, main, false)
}

#[cfg(all(test, tests_sim_commander))]
pub(super) fn is_clear_land_3x3_for_test(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    center: (u16, u16),
) -> bool {
    let obstacles = LandingObstacles::read(sim, rules, view, memory, false);
    is_clear_land_3x3(sim, rules, view, &obstacles, center)
}

#[cfg(all(test, tests_sim_commander))]
pub(super) fn is_pure_water_3x3_for_test(sim: &Simulation, center: (u16, u16)) -> bool {
    is_pure_water_3x3(sim, center)
}

#[cfg(all(test, tests_sim_commander))]
#[allow(
    clippy::too_many_arguments,
    reason = "test wrapper mirroring try_iron_curtain"
)]
pub(super) fn try_iron_curtain_for_test(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &[&Own],
) {
    try_iron_curtain(sim, rules, view, profiles, state, orders, main, true, &mut Vec::new());
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn warp_values_only_enemies_under_actual_tank_offsets() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules=RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nCost=900\nSpeed=5\n[InfantryTypes]\n0=GI\n[GI]\nStrength=100\nCost=200\nSpeed=4\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 5, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut terrain = sim.resolved_terrain().unwrap().clone();
    terrain.cell_mut_for_test(20, 19).unwrap().bridge_facts = crate::map::bridge_facts::BridgeCellFacts {
        raw_flags: crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL,
        fixed_deck_level: Some(4),
        ..Default::default()
    };
    sim.install_resolved_terrain_for_new_map(terrain);
    let mut view = super::tests::huts_view(500, vec![], vec![]);
    for (id, name, kind, x) in [
        (1, "TANK", Kind::Vehicle, 20),
        (2, "GI", Kind::Infantry, 21),
    ] {
        view.seen.push(Seen {
            id,
            owner: sim.interner().get("Americans").unwrap(),
            type_id: sim.interner().get(name).unwrap(),
            kind,
            cell: (x, 20),
            hp: 100,
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        });
    }
    let live = |offsets: &[(i32, i32)], forecast| forecast::net_value(
        &profiles, &[], &[], &view.contacts().collect::<Vec<_>>(),
        (20,20), offsets, 0, forecast, true, 0,
    );
    assert_eq!(live(&[(0,0)], true), 0);
    assert_eq!(live(&[(0,0)], false), 900);
    assert_eq!(live(&[(0,0), (1,0)], false), 1100);
    let allowed = |view: &View| {
        let obstacles = LandingObstacles::read(&sim, &rules, view, &Memory::default(), true);
        is_clear_land_3x3(&sim, &rules, view, &obstacles, (20, 20))
    };
    let contacts = view.nearby(std::iter::once(((20, 20), 56)), |_| true);
    assert!(allowed(&view));
    assert_eq!(landing_score(&contacts, &profiles, (20, 20), &[(0, 0)]), 900);
    assert_eq!(landing_score(&contacts, &profiles, (20, 20), &[(1, 0)]), 200);
    assert_eq!(
        landing_score(&contacts, &profiles, (20, 20), &[(0, 0), (1, 0)]),
        1100
    );
    let yard = destination_score(400, 0, 0);
    let ore = destination_score(385, 0, landing_score(&contacts, &profiles, (20, 20), &[(0, 0)]));
    assert!(ore > yard);
    assert!(destination_score(385, 0, -500) < yard);
    view.seen[1].cell = (20, 20);
    assert!(!allowed(&view), "the second occupant survives");
    view.seen[1].cell = (20, 19);
    assert!(!allowed(&view), "a unit under the deck is not a landing victim");
    view.seen[1].cell = (21, 20);
    view.seen[0].invulnerable = true;
    assert!(!allowed(&view));
    view.seen[0].invulnerable = false;
    view.seen[0].on_bridge = true;
    assert!(!allowed(&view));
    view.seen[0].on_bridge = false;
    view.seen[0].kind = Kind::Air;
    assert!(!allowed(&view));
    view.seen[0].cell = (22, 20);
    assert!(allowed(&view));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn chrono_values_miners_and_prioritizes_an_exposed_siege_ship() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use super::tests::huts_view;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[BuildingTypes]\n0=HOME\n[HOME]\nStrength=500\n[VehicleTypes]\n0=SHIP\n1=MINER\n2=RAIDER\n[RAIDER]\nPrimary=Long\nNaval=yes\nMovementZone=Water\nCost=1600\nStrength=400\nSpeed=4\n[Long]\nDamage=50\nRange=18\nROF=20\nProjectile=SHELL\nWarhead=AP\n[SHIP]\nPrimary=Gun\nNaval=yes\nMovementZone=Water\nCost=2000\nStrength=600\nSpeed=4\n[Gun]\nDamage=50\nRange=5\nROF=20\nProjectile=SHELL\nWarhead=AP\n[SHELL]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n[MINER]\nHarvester=yes\nCost=1400\nStrength=600\nSpeed=4\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 7, 40);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut v = huts_view(500, Vec::new(), Vec::new());
    for (id, name, kind) in [(1, "MINER", Kind::Harvester), (2, "MINER", Kind::Harvester), (3, "SHIP", Kind::Naval)] {
        v.seen.push(Seen {
            id, owner: sim.interner_mut_for_test().intern("Enemy"), kind, cell: (10, 10),
            type_id: sim.interner().get(name).unwrap(), hp: 600, on_bridge: false,
            cargo: Vec::new(), invulnerable: false,
        });
    }
    assert!(enemy_cluster(&v, &profiles, false, false, |_| true).is_some());
    assert_eq!(enemy_cluster(&v, &profiles, false, true, |_| true), Some(((10, 10), 2800, 2)));
    assert_eq!(enemy_cluster(&v, &profiles, true, true, |_| true), Some(((10, 10), 2000, 1)));
    // A departed miner cannot complete the pair. A departing ship is
    // not a naval target even when it was the only contact in its cell.
    assert!(enemy_cluster(&v, &profiles, false, true, |id| id != 1).is_none());
    assert!(enemy_cluster(&v, &profiles, true, true, |id| id != 3).is_none());
    v.seen.remove(0);
    assert!(enemy_cluster(&v, &profiles, false, true, |_| true).is_none());
    let mut raider = v.seen[1].clone();
    raider.type_id = sim.interner().get("RAIDER").unwrap();
    raider.id = 40;
    raider.cell = (31, 12);
    v.seen.push(raider);
    assert_eq!(enemy_cluster(&v, &profiles, true, true, |_| true).unwrap().0, (10, 10));
    v.own.push(Own {
        kind: Kind::Building,
        type_id: sim.interner().get("HOME").unwrap(),
        ..super::tests::engineer_at(71, (30, 26))
    });
    assert_eq!(enemy_cluster(&v, &profiles, true, true, |_| true).unwrap().0, (31, 12));
    v.seen[2].invulnerable = true;
    assert_eq!(enemy_cluster(&v, &profiles, true, true, |_| true).unwrap().0, (10, 10));
}

fn exposed_gap(center: (u16, u16), offsets: &[(i32, i32)], blockers: &BTreeSet<(u16, u16)>) -> bool {
    (-1i16..=1).any(|x| (-1i16..=1).any(|y| {
        !offsets.contains(&(i32::from(x), i32::from(y)))
            && blockers.contains(&(center.0.saturating_add_signed(x), center.1.saturating_add_signed(y)))
    }))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_enemy_between_arrivals_can_block_the_curtain() {
    let enemy = BTreeSet::from([(20, 21)]);
    assert!(exposed_gap((20,20), &[(-1, 1), (1, 1)], &enemy));
    assert!(!exposed_gap((20,20), &[(0, 1), (1, 1)], &enemy));
    assert!(!exposed_gap((24,20), &[(0, 0)], &enemy));
}
