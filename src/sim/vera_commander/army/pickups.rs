//! Opportunistic runs to live bonus crates, after defense and ferry assignments.
use super::*;
type Cell = (u16, u16);

/// Candidates tried per crate and think before it counts as guarded.
const MOST_REFUSED: u8 = 8;

pub(super) fn live(sim: &Simulation, rules: &RuleSet) -> Vec<Cell> {
    let Some(grid) = sim.overlay_grid() else {
        return vec![];
    };
    let cells: Vec<_> = sim
        .crate_authority()
        .slots()
        .iter()
        .filter(|s| !s.is_empty())
        .filter_map(|s| {
            let cell = (u16::try_from(s.cell_x).ok()?, u16::try_from(s.cell_y).ok()?);
            let id = grid.cell(cell.0, cell.1).overlay_id?;
            rules
                .overlay_registry()
                .flags(id)?
                .crate_type
                .then_some(cell)
        })
        .collect();
    cells
}

// A movement zone connects regions, but the last tile still has to
// admit this collector's actual speed type (especially on a shoreline).
fn can_step(sim: &Simulation, profiles: &Profiles, ty: InternedId, cell: Cell) -> bool {
    let Some(unit) = profiles.get(ty) else { return false };
    sim.resolved_terrain().and_then(|map| map.cell(cell.0, cell.1))
        .and_then(|c| c.speed_costs.cost_for_speed_type(unit.speed_type))
        .is_some_and(|cost| !cost.is_zero())
}

// Do not recruit a collector for an overlay on an impassable cliff.
fn near_post(unit: Cell, post: Cell, goal: Cell) -> bool {
    const LEASH: i32 = 8;
    distance_sq(unit, goal) <= LEASH * LEASH && distance_sq(post, goal) <= LEASH * LEASH
}
#[cfg(all(test, tests_sim_commander))]
#[test]
fn nearby_pickups_keep_a_watcher_within_one_short_trip_of_its_post() {
    assert!(near_post((54, 85), (55, 85), (48, 87)));
    assert!(!near_post((54, 85), (60, 85), (48, 87)));
    assert!(!near_post((60, 85), (54, 85), (48, 87)));
}

// Air movement alone cannot collect a ground crate.
fn admits_collector(sim: &Simulation, cell: Cell) -> bool {
    use crate::rules::locomotor_type::SpeedType;
    sim.resolved_terrain().and_then(|map| map.cell(cell.0, cell.1)).is_some_and(|c| {
        SpeedType::ALL_WITH_LAND_ROWS.iter().any(|&kind| c.speed_costs.cost_for_speed_type(kind)
                .is_some_and(|cost| !cost.is_zero()))
    })
}

fn needs_water_access(sim: &Simulation, cell: Cell) -> bool {
    use crate::rules::locomotor_type::SpeedType;
    reach_at(sim, MovementZone::Water, cell).is_some()
        || sim.resolved_terrain().and_then(|map| map.cell(cell.0, cell.1)).is_some_and(|c| {
            let pass = |kind| c.speed_costs.cost_for_speed_type(kind)
                .is_some_and(|cost| !cost.is_zero());
            !pass(SpeedType::Foot) && !pass(SpeedType::Track)
                && (pass(SpeedType::Hover) || pass(SpeedType::Amphibious) || pass(SpeedType::Float))
        })
}

pub(crate) fn on_home_land(sim: &Simulation, base: Cell, cell: Cell) -> bool {
    let zone = MovementZone::Normal;
    let home =
        reach_at(sim, zone, base).or_else(|| reach_at(sim, zone, zone_cell(sim, zone, base)?));
    home.is_some_and(|r| reaches(sim, r, cell, 0))
}

// Unladen amphibious vehicles can reach island and water crates on
// their own. The destination still has to admit their actual speed type.
fn amphibious_runner(p: &Profile) -> bool {
    p.kind == Kind::Vehicle && p.speed > 0 && !p.flies && !p.repairs()
        && super::super::production::crosses_water(p)
}

// A map can place or spawn crates even when random crates are disabled.
// Existing units can collect them. Only budget special recruits for a
// game that replenishes crates.
fn recruitment_targets(sim: &Simulation, rules: &RuleSet) -> Vec<Cell> {
    if sim.session().game_options().crates {
        live(sim, rules)
    } else {
        Vec::new()
    }
}

/// A remote pickup is a reason to unlock a collector independently
/// of the fleet's target. Check the real vehicle and factory coastline.
pub(crate) fn remote_pickups(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, ty: InternedId,
) -> usize {
    let Some(runner) = profiles.get(ty).filter(|p| amphibious_runner(p)) else { return 0 };
    recruitment_targets(sim, rules).into_iter().filter(|&cell| {
        can_step(sim, profiles, ty, cell)
            && (needs_water_access(sim, cell) || !on_home_land(sim, view.base_center, cell))
            && reach_at(sim, runner.zone, cell).is_some_and(|r| view.own.iter().any(|u|
                profiles.get(u.type_id).is_some_and(|p| p.is_weapons_factory && !p.naval_factory)
                    && reaches(sim, r, u.cell, 5)))
            && !view.own.iter().any(|u| distance_sq(u.cell, cell) <= 16
                && can_step(sim, profiles, u.type_id, cell) && !u.airborne && !u.docked)
            && !view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|p|
                p.rate_vs(runner) > 0 && distance_sq(cell, e.cell) <= (p.ground_range.clamp(0,100)+3).pow(2)))
    }).take(2).count()
}

pub(crate) fn wants_boat(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &ArmyState,
) -> bool {
    let cells = recruitment_targets(sim, rules);
    if cells.is_empty() {
        return false;
    }
    let available = |u: &Own| {
        !u.in_team && !u.docked && !state.wave.contains(&u.id)
            && !state.repair_queue.contains_key(&u.id)
            && profiles.get(u.type_id).is_some_and(|p| {
                (u.kind == Kind::Transport && super::super::production::crosses_water(p))
                    || (amphibious_runner(p) && u.hp > p.hp / 2
                        && (matches!(u.mission, Some(MissionType::Guard | MissionType::AreaGuard))
                            || state.orders.get(&u.id).is_some_and(|o| o.kind == MOVE
                                && cells.iter().any(|&c| o.target == cell_key(c)))))
            })
    };
    cells.iter().copied().any(|cell| {
        admits_collector(sim, cell)
            && (needs_water_access(sim, cell)
                || !on_home_land(sim, view.base_center, cell))
            && !view.own.iter().any(|u| {
                available(u) && can_step(sim, profiles, u.type_id, cell)
                    && u.passengers == 0
                    && !state.trips.iter().any(|t| t.transport == u.id)
                    && reach_of(sim, profiles, u).is_some_and(|r| reaches(sim, r, cell, 0))
            })
            && view.own.iter().any(|u| {
                profiles
                    .get(u.type_id)
                    .is_some_and(|p| p.naval_factory && p.factory.is_some())
                    && [
                        MovementZone::Amphibious,
                        MovementZone::AmphibiousCrusher,
                        MovementZone::AmphibiousDestroyer,
                    ]
                    .into_iter()
                    .any(|z| reach_at(sim, z, cell).is_some_and(|r| reaches(sim, r, u.cell, 6)))
            })
            && !(view.frame >= 5400
                && view.own.iter().any(|u| {
                    u.kind == Kind::Naval && !u.docked && !u.in_team
                        && can_step(sim, profiles, u.type_id, cell)
                        && matches!(u.mission,None|Some(MissionType::Guard|MissionType::Stop|MissionType::AreaGuard))
                        && distance_sq(u.cell,cell)<=16*16
                        && reach_of(sim, profiles, u).is_some_and(|r| reaches(sim, r, cell, 0))
                }))
    })
}

pub(super) fn dispatch_collectors<'a>(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    candidates: impl Iterator<Item = &'a Own>,
    cells: &[Cell],
    local_only: bool,
) -> Vec<u64> {
    if cells.is_empty() {
        return vec![];
    }
    let locations: Vec<_> = cells
        .iter()
        .map(|&cell| {
            (
                cell,
                needs_water_access(sim, cell),
                on_home_land(sim, view.base_center, cell),
            )
        })
        .collect();
    // The watch masks sentries as Other to keep them out of army orders.
    // Permit a short, safe detour. Keep the sentry on the same pickup
    // until it arrives, then the watch can send it back to its post.
    let mut sentries = Vec::new();
    if let Some(watch) = orders.watch {
        for (&id, &post) in watch.watchers.iter().zip(&watch.posts) {
            let Some(u) = view.unit(id) else { continue };
            if u.kind != Kind::Other
                || sim.entities().attack_target_of(id).is_some()
                || !cells.iter().any(|&c| near_post(u.cell, post, c) && (
                    matches!(u.mission, Some(MissionType::AreaGuard | MissionType::Guard))
                    || (u.mission == Some(MissionType::Move) && state.orders.get(&id)
                        .is_some_and(|o| o.kind == MOVE && o.target == cell_key(c)))))
                || view.contacts().any(|e| distance_sq(post, e.cell) <= 12 * 12
                    && profiles.get(e.type_id).is_some_and(|p| p.spy))
            {
                continue;
            }
            if let Some(p) = profiles.get(u.type_id) {
                sentries.push((Own { kind: p.kind, ..u.clone() }, post));
            }
        }
    }
    let mut runs = Vec::new();
    for (u, post) in candidates.map(|u| (u, None))
        .chain(sentries.iter().map(|(u, c)| (u, Some(*c))))
    {
        if sim.entities().get(u.id).is_some_and(|actor| actor.is_warping_in()) {
            continue;
        }
        let Some(p) = profiles.get(u.type_id) else {
            continue;
        };
        if u.in_team
            || u.deployed
            || u.docked
            || u.airborne
            || u.passengers != 0
            || u.deploy_transitioning
            || u.hp <= p.hp / 2
            || p.speed <= 0
            || p.repairs
            || p.spy
            || p.c4
            || orders.held(u.id)
            || state.boarding.contains_key(&u.id)
            || state.boarding.values().any(|&(carrier, _)| carrier == u.id)
            || state.raiders.contains_key(&u.id)
            || state.trips.iter().any(|t| t.passengers.contains(&u.id))
            || state.scout == Some(u.id)
            || state.hunt.iter().any(|h| h.units.contains(&u.id))
            || state.drops.iter().any(|d| d.passengers.contains(&u.id))
            || state.wave.contains(&u.id)
            || state.relief.contains(&u.id)
            // A second front keeps its group together from the moment it forms.
            || fronts::committed(state, u.id)
            || state.far_flank.iter().any(|wing| wing.units.contains(&u.id))
            || state.trips.iter().any(|trip| trip.transport == u.id)
            || !matches!(
                u.kind,
                Kind::Vehicle | Kind::Infantry | Kind::Transport | Kind::Naval | Kind::Harvester
            )
        {
            continue;
        }
        let Some(reach) = reach_of(sim, profiles, u) else {
            continue;
        };
        // Area guard can acquire an in-range ship without an Attack
        // order. A harmless target still needs to be finished.
        if u.kind == Kind::Naval && (state.orders.get(&u.id).is_some_and(|o| o.kind == ENTER)
            || view.contacts().any(|e| {
                profiles.get(e.type_id).is_some_and(|enemy| {
                    let range = if enemy.flies { p.air_range } else { p.ground_range };
                    distance_sq(u.cell, e.cell) <= (range.clamp(0, 64) + 2).pow(2)
                        && p.rate_vs(enemy) > 0 && !e.invulnerable
                })
            }))
        {
            continue;
        }
        for &(cell, water, home) in &locations {
            let continuing = state
                .orders
                .get(&u.id)
                .is_some_and(|last| last.kind == MOVE && last.target == cell_key(cell));
            let d = distance_sq(u.cell, cell);
            if post.is_some_and(|at| !near_post(u.cell, at, cell)) {
                continue;
            }
            // A ship outside its weapon range can be sailing under an
            // Attack order. Never interrupt a shot, rescue or repair trip.
            let sailing = water && u.kind == Kind::Naval && d <= 10 * 10
                && (continuing || matches!(u.mission, Some(MissionType::Attack | MissionType::AttackMove | MissionType::Move))
                    && state.orders.get(&u.id).is_some_and(|o| matches!(o.kind,ATTACK | ATTACK_MOVE | MOVE)));
            let watcher = post.is_some();
            // The caller only offers empty miners. One idle on a depleted
            // patch can make a longer safe trip without delaying a load.
            let miner = u.kind == Kind::Harvester;
            let spare_miner = miner && !water && d <= 10 * 10 && (continuing
                || matches!(u.mission, Some(MissionType::Guard | MissionType::AreaGuard | MissionType::Stop)));
            let nearby = d <= 6 * 6 || sailing || watcher || spare_miner;
            let post = state.guard.contains(&u.id)
                || state.pickets.iter().any(|&(id, _)| id == u.id);
            if (post || miner) && !watcher && !spare_miner && d > 16 {
                continue;
            }
            let dedicated = amphibious_runner(p) || p.teleport_move || p.gunner || p.parasite
                || (u.kind==Kind::Infantry && p.detect_disguise && p.hits_ground)
                || u.kind==Kind::Transport;
            if state.mode==Mode::Retreat && !watcher && !(p.teleport_move || amphibious_runner(p) || u.kind==Kind::Transport) && (d>4 || !matches!(u.mission,
                Some(MissionType::Guard|MissionType::AreaGuard|MissionType::Stop))) {continue;}
            if local_only && !nearby && !continuing && !dedicated {
                continue;
            }
            let routine = (d <= 2 && !state.orders.get(&u.id).is_some_and(|o|
                matches!(o.kind, ENTER | WITHDRAW | ATTACK | INTERCEPT)))
                || state
                .orders
                .get(&u.id)
                .is_none_or(|last| last.kind == ATTACK_MOVE || (last.kind==MOVE && d<=16));
            if !matches!(
                u.mission,
                None | Some(
                    MissionType::Guard
                        | MissionType::AreaGuard
                        | MissionType::Sleep
                        | MissionType::None
                        | MissionType::Stop
                )
            ) && !sailing && !(miner && u.mission == Some(MissionType::Harvest))
                && !((continuing || (!post && !miner && nearby && routine))
                    && matches!(u.mission,Some(MissionType::Move|MissionType::AttackMove)))
            {
                continue;
            }
            // A long approach can finish on the overlay without triggering
            // its entry event. Let a stopped collector step off and cross
            // again. The short exit restarts the timer, so a failed
            // crossing cannot immediately send it back and forth.
            if d == 0 && (!continuing || p.teleport_move || u.kind == Kind::Infantry
                || !matches!(u.mission, Some(MissionType::Guard | MissionType::AreaGuard))
                || !state.orders.get(&u.id).is_some_and(|o| view.frame.saturating_sub(o.frame) >= 150))
            {
                continue;
            }
            if !can_step(sim, profiles, u.type_id, cell)
                || !reaches(sim, reach, cell, 0)
                || orders.blocks_ground_cell(cell, u.kind == Kind::Infantry)
            {
                continue;
            }
            if !nearby && !water && home && u.kind == Kind::Transport {
                continue;
            }
            let preferred = if amphibious_runner(p) {
                true
            } else if water && view.frame >= 5400 {
                u.kind == Kind::Naval
            } else if water || !home {
                u.kind == Kind::Transport
            } else {
                p.teleport_move || p.gunner || p.parasite
                    || (u.kind == Kind::Infantry && p.detect_disguise && p.hits_ground)
                    || (u.kind == Kind::Vehicle && p.crusher && p.hits_ground && p.ground_range <= 8)
            };
            runs.push((
                (
                    // A short detour beats dispatching a specialist across the map.
                    // If an ordinary unit can get there in a few cells,
                    // leave the post covered unless the pickup is adjacent.
                    if watcher && d > 2 { 6 * 6 + d } else if nearby { d } else { i32::MAX },
                    !continuing,
                    if amphibious_runner(p) || (p.teleport_move && !water) { 0 }
                        else if preferred { 1 } else if u.kind == Kind::Transport { 3 } else { 2 },
                    if p.teleport_move { 0 } else { d / p.speed.max(1) },
                    p.cost,
                    u.id,
                    cell,
                ),
                u,
            ));
        }
    }
    runs.sort_unstable_by_key(|r| r.0);
    let mut sent = Vec::new();
    let mut claimed = Vec::new();
    // Each refused trip scans every contact. When the best few candidates
    // can't get to a crate safely, leave it for this think.
    let mut refused: BTreeMap<Cell, u8> = BTreeMap::new();
    let mut long_trips = 0;
    for ((local_distance, _, _, _, _, _, cell), u) in runs {
        // Only long trips need a dispatch limit.
        if local_distance == i32::MAX && long_trips >= 4 {
            break;
        }
        if sent.contains(&u.id)
            || claimed.contains(&cell)
            || refused.get(&cell).is_some_and(|&n| n >= MOST_REFUSED)
        {
            continue;
        }
        let Some(own)=profiles.get(u.type_id) else {continue;};
        let margin=if local_distance<=4 {1} else {3};
        let safe=|a,b| !view.contacts().any(|e| {
            profiles.get(e.type_id).is_some_and(|p| {
                let radius=p.ground_range.clamp(0,100)+margin;
                p.rate_vs(own)>0 && (if own.teleport_move {
                    distance_sq(e.cell,b).min(distance_sq(e.cell,a))
                } else {distance_to_way_sq(e.cell,a,b)}) <= radius*radius
            })
        });
        let waypoint=if safe(u.cell,cell) {None} else {
            let far=local_distance==i32::MAX && !own.teleport_move
                && (u.kind==Kind::Transport || amphibious_runner(own));
            let via=if far && safe(cell,cell) && safe(u.cell,u.cell) {
                flank(u.cell,cell,|at| can_step(sim,profiles,u.type_id,at)
                    && reach_of(sim,profiles,u).is_some_and(|r| reaches(sim,r,at,0))
                    && !orders.blocks_ground_cell(at,false) && safe(u.cell,at) && safe(at,cell))
            } else {None};
            if via.is_none() {
                *refused.entry(cell).or_default() += 1;
                continue;
            }
            via
        };
        if u.kind == Kind::Harvester && u.mission == Some(MissionType::Harvest) {
            // A resumed Harvest means the previous detour was interrupted.
            state.orders.remove(&u.id);
        }
        // The engine can finish a move next to a crate. On a coast
        // the straight exit can be water. Try a forward diagonal too.
        // Keep the live overlay as the objective during the crossing.
        let adjacent = distance_sq(u.cell, cell) <= 2;
        let underway = u.mission == Some(MissionType::Move) && state.orders.get(&u.id)
            .is_some_and(|o| o.kind == MOVE && o.target == cell_key(cell))
            && sim.entities().get(u.id).is_some_and(|e| e.navigation.nav_com().is_some());
        if !(underway && (adjacent || waypoint.is_some())) {
            let retry = state.orders.get(&u.id)
                .is_some_and(|o| o.kind == MOVE && o.target == cell_key(cell));
            // Teleporters visit only their destination, never intermediate cells.
            let blink = profiles.get(u.type_id).is_some_and(|p| p.teleport_move);
            let exit = if adjacent && !blink && u.kind != Kind::Infantry && retry {
                crossing(u.cell, cell, |c| {
                    can_step(sim, profiles, u.type_id, c)
                        && reach_of(sim, profiles, u).is_some_and(|r| reaches(sim, r, c, 0))
                        && !orders.blocks_ground_cell(c, u.kind == Kind::Infantry)
                        && !view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|p| {
                            distance_sq(c, e.cell) <= (p.ground_range.clamp(0, 100) + 1).pow(2)
                                && profiles.get(u.type_id).is_some_and(|h| p.rate_vs(h) > 0)
                        }))
                })
            } else {
                None
            };
            if u.cell == cell && exit.is_none() {
                continue;
            }
            let dest = exit.or(waypoint).unwrap_or(cell);
            orders.move_to_exact(state, u, dest);
            if let Some(o) = state.orders.get_mut(&u.id)
                && o.kind == MOVE && o.target == cell_key(dest)
            {
                o.target = cell_key(cell);
            }
        }
        orders.hold(u.id);
        sent.push(u.id);
        claimed.push(cell);
        long_trips += usize::from(local_distance == i32::MAX);
    }
    sent
}

// A factory job binds once, not to every vehicle with the same type.
pub(crate) fn staff(
    sim: &Simulation, rules: &RuleSet, view: &mut View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>,
) {
    if !sim.session().game_options().crates {
        state.collectors.clear();
        state.collector_orders.clear();
        return;
    }
    state.collector_orders.retain(|_, until| *until >= view.frame);
    for (ty, entity) in super::super::supply::orders(sim,view.owner) {
        if let Some(id) = entity && state.collector_orders.remove(&ty).is_some() {
            state.collectors.insert(id,ty);
        }
    }
    state.collectors.retain(|&id, ty| {
        sim.entities().get(id).is_some_and(|e| e.owner()==view.owner && e.type_ref()==*ty)
            && profiles.get(*ty).is_some_and(|p| {
                scout_runner(p) || amphibious_runner(p) || (p.kind == Kind::Transport && !p.flies
                    && super::super::production::crosses_water(p))
                    || sim.interner().object_type(*ty,rules).is_some_and(|t|jumper(rules,t,p))
            })
    });
    for u in &mut view.own {
        if state.collectors.contains_key(&u.id) && !u.in_team && u.passengers==0
            && !u.docked && u.hp>0 && !state.repair_queue.contains_key(&u.id)
            && profiles.get(u.type_id).is_some_and(|p| u.hp > p.hp/2)
            && orders.jobs.claim(u.id,jobs::Job::Collection)
        {
            // Hide only in the commander's local view, including from
            // ferry boarding, coastal raids and ordinary reinforcements.
            u.in_team = true;
        }
    }
}

// Use the current movement type and weapon, never the infantry name.
// Demolition and bomb specialists remain available to their own planner.
pub(crate) fn scout_runner(p: &Profile) -> bool {
    p.kind == Kind::Infantry && !p.teleport_move && p.detect_disguise && p.hits_ground
        && p.speed >= 6 && !p.flies && !p.spy && !p.c4 && !p.repairs
}

pub(crate) fn jumper(rules: &RuleSet, ty: &crate::rules::object_type::ObjectType, p: &Profile) -> bool {
    p.kind == Kind::Infantry && p.teleport_move && p.speed > 0 && !p.flies
        && !p.spy && !p.c4 && !p.repairs
        && ty.weapon_at(0).and_then(|id| rules.weapon(id))
            .and_then(|gun| rules.warhead(gun.warhead.as_deref()?)).is_some_and(|wh| wh.temporal)
}

fn arrives_before_contact(gap: i32, speed: i32, delay: u32) -> bool {
    if gap <= 0 { return false; }
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed.max(0));
    // An order can take a full think after the warp lock expires.
    i64::from(gap) * 256 > i64::from(step) * (i64::from(delay) + 30)
}

// Reserve the same two slots in stable unit order even between crate spawns.
// No overland connection is needed for a teleport. Never jump into live fire.
pub(super) fn collect_assigned(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, resting: &mut BTreeSet<u64>,
    cells: &mut Vec<Cell>,
) {
    if !sim.session().game_options().crates { return; }
    let assigned = |u: &&Own| state.collectors.contains_key(&u.id)
        && orders.collecting(u.id);
    let crew: Vec<_> = view.own.iter().filter(assigned).map(|u| Own { in_team:false, ..u.clone() }).collect();
    for u in &crew {
        if u.kind != Kind::Infantry || u.docked { continue; }
        let Some(p) = profiles.get(u.type_id).filter(|p| p.teleport_move) else {continue};
        let Some(ty) = sim.interner().object_type(u.type_id, rules).filter(|t| jumper(rules,t,p)) else {continue};
        if resting.contains(&u.id) || orders.held(u.id) || state.boarding.contains_key(&u.id)
            || state.trips.iter().any(|t| t.passengers.contains(&u.id)) { continue; }
        // Move is rejected during warp recovery. Keep the collection
        // job, but leave uncollected crates available to other runners.
        if sim.entities().get(u.id).is_some_and(|actor| actor.is_warping_in()) {
            resting.insert(u.id);
            orders.hold(u.id);
            continue;
        }
        let safe = |at, delay| !view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|gun|
            gun.rate_vs(p) > 0 && !arrives_before_contact(
                isqrt(distance_sq(e.cell,at)) - gun.ground_range.max(0) - 1, gun.speed, delay)));
        let clear = |at| can_step(sim, profiles, u.type_id, at) && !needs_water_access(sim, at)
            && !orders.blocks_ground_cell(at, true);
        let escape = |at: Cell| [6i16,12,20].into_iter().find_map(|r| {
            [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)].into_iter()
                .filter_map(|(dx,dy)| Some((at.0.checked_add_signed(dx)?,at.1.checked_add_signed(dy)?)))
                .filter(|&c| clear(c) && safe(c,crate::sim::commander_bridge::warp_frames(ty,rules,isqrt(distance_sq(c,at))+1)))
                .min_by_key(|&c| distance_sq(c,view.base_center))
        });
        let goal = cells.iter().copied().filter(|&at| {
            if !clear(at) || u.cell==at { return false; }
            let delay = crate::sim::commander_bridge::warp_frames(ty,rules,isqrt(distance_sq(at,u.cell))+1);
            safe(at,delay) && escape(at).is_some()
        }).min_by_key(|&at| (state.orders.get(&u.id).is_none_or(|o| o.kind!=MOVE || o.target!=cell_key(at)),
            distance_sq(at,u.cell),at));
        let travel = goal.or_else(|| (!safe(u.cell,60)).then(||escape(u.cell)).flatten());
        if let Some(at) = travel {
            orders.during(Duty::Objective, |o| o.move_to_exact(state,u,at));
            if state.orders.get(&u.id).is_some_and(|o| o.kind==MOVE && o.target==cell_key(at)) {
                cells.retain(|&c| c!=at);
            }
        }
        resting.insert(u.id);
        orders.hold(u.id);
    }
    let mobile: Vec<_> = crew.iter().filter(|u| profiles.get(u.type_id).is_some_and(|p| !p.teleport_move)
        && !resting.contains(&u.id) && !orders.held(u.id)).collect();
    // A bystander already next to a crate can take it immediately.
    let distant: Vec<_> = cells.iter().copied().filter(|&cell| !view.own.iter().any(|u|
        !u.in_team && !u.airborne && !u.docked && distance_sq(cell,u.cell)<=4
            && can_step(sim,profiles,u.type_id,cell) && !orders.held(u.id))).collect();
    let sent = orders.during(Duty::Objective, |o| dispatch_collectors(
        sim, view, profiles, state, o, mobile.iter().copied(), &distant,false));
    let mut posts = Vec::new();
    for u in mobile {
        if sent.contains(&u.id) {
            cells.retain(|&c| state.orders.get(&u.id).is_none_or(|o| o.target!=cell_key(c)));
        } else if let Some(p) = profiles.get(u.type_id) {
            // Pick separated, reachable safe stations around friendly
            // production sites, without oscillating as other units move.
            let safe = |at| !view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|gun|
                gun.rate_vs(p)>0 && distance_to_way_sq(e.cell,u.cell,at) <= (gun.ground_range.clamp(0,100)+4).pow(2)));
            let post = view.own.iter().filter(|b| b.kind.building() && profiles.get(b.type_id)
                .is_some_and(|q| q.factory.is_some() || q.refinery))
                .flat_map(|b| [(12,0),(-12,0),(0,12),(0,-12)].into_iter().filter_map(move |(dx,dy)|
                    Some((b.cell.0.checked_add_signed(dx)?,b.cell.1.checked_add_signed(dy)?))))
                .filter(|&at| can_step(sim,profiles,u.type_id,at) && !orders.blocks_ground_cell(at,false)
                    && reach_of(sim,profiles,u).is_some_and(|r|reaches(sim,r,at,0)) && safe(at))
                .max_by_key(|&at| (posts.iter().map(|&c|distance_sq(c,at)).min().unwrap_or(0),
                    distance_sq(at,view.base_center),at));
            if let Some(at)=post {
                posts.push(at);
                if distance_sq(u.cell,at)>9 {
                    orders.during(Duty::Objective, |o| o.move_to_exact(state,u,at));
                }
            }
        }
        resting.insert(u.id);
        orders.hold(u.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn teleport_exposure_includes_the_exit_order() {
    assert!(!arrives_before_contact(0,0,0));
    assert!(arrives_before_contact(6,0,200));
    assert!(arrives_before_contact(8,6,1));
    assert!(!arrives_before_contact(8,6,300));
}

// Only remote land pickups justify training specialists. Keep at most
// two on the roster and count pending production before requesting more.
pub(crate) fn remote_land(sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, blink: bool) -> usize {
    recruitment_targets(sim, rules).into_iter().filter(|&cell| {
        distance_sq(cell, view.base_center) > 16 * 16
            && admits_collector(sim, cell) && !needs_water_access(sim, cell)
            && (blink || on_home_land(sim, view.base_center, cell))
            && !view.own.iter().any(|u| distance_sq(cell, u.cell) <= 16)
            && !view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|p|
                p.hits_ground && distance_sq(cell, e.cell) <= (p.ground_range.clamp(0,100)+4).pow(2)))
    }).take(2).count()
}

fn crossing(from: Cell, cell: Cell, legal: impl Fn(Cell) -> bool) -> Option<Cell> {
    let dx = i32::from(cell.0) - i32::from(from.0);
    let dy = i32::from(cell.1) - i32::from(from.1);
    let mut best = None;
    for x in -1..=1 {
        for y in -1..=1 {
            // At a corner the only traversable line can be along the
            // bank. Step sideways only if that line has an open exit.
            let dot = dx * x + dy * y;
            if dot <= 0 && ((x == 0 && y == 0) || (x == -dx && y == -dy)) { continue; }
            let (Ok(a), Ok(b)) = (u16::try_from(i32::from(cell.0) + x),
                u16::try_from(i32::from(cell.1) + y)) else { continue };
            if dot <= 0 {
                let (Ok(cx), Ok(cy)) = (u16::try_from(i32::from(cell.0) - x),
                    u16::try_from(i32::from(cell.1) - y)) else { continue };
                if !legal((cx, cy)) || distance_sq(from, (a,b)) < 2 { continue; }
            }
            let key = (dot <= 0, (x - dx).abs() + (y - dy).abs(), (a, b));
            if best.is_none_or(|old| key < old) && legal((a, b)) {
                best = Some(key);
            }
        }
    }
    best.map(|(_, _, c)| c)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn adjacent_crate_crossing_respects_map_edges_and_blocked_exits() {
    assert_eq!(crossing((93,131),(92,130), |_| true), Some((91,129)));
    assert_eq!(crossing((1,1),(0,1), |_| true), Some((0,0)));
    assert_eq!(crossing((10,9),(10,10), |c| c != (10,11)), Some((9,11)));
    assert_eq!(crossing((10,9),(10,10), |c| c.1 <= 10), Some((9,10)));
    assert_eq!(crossing((9,9),(10,10), |c| c.0 + c.1 <= 20), Some((9,11)));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_collector_needs_its_own_water_crossing_capability() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        64,
        (24..40).flat_map(|x| (0..64).map(move |y| (x, y))),
    );
    let ps = Profiles::new(sim.interner(), rules);
    let get = |s: &str| ps.get(sim.interner().get(s).unwrap()).unwrap();
    assert!(amphibious_runner(get("ROBO")));
    use super::tests::{engineer_at, huts_view};
    let unit = Own {
        kind: Kind::Vehicle,
        type_id: sim.interner().get("ROBO").unwrap(),
        hp: 180,
        mission: Some(MissionType::Guard),
        ..engineer_at(555, (22, 30))
    };
    let mut view = huts_view(100, vec![unit.clone()], vec![]);
    view.base_center = (18, 30);
    for at in [(32, 30), (44, 30)] {
        let mut orders = Orders::new(view.owner, 100, 100);
        let sent = dispatch_collectors(
            &sim,
            &view,
            &ps,
            &mut ArmyState::default(),
            &mut orders,
            [&unit].into_iter(),
            &[at],
            true,
        );
        assert_eq!(sent, [555], "missing crossing to {at:?}");
    }
    let mut state = ArmyState::default();
    let at = unit.cell;
    let mut stopped = |frame, state: &mut ArmyState| {
        view.frame = frame;
        let mut orders = Orders::new(view.owner, u64::from(frame), frame);
        dispatch_collectors(&sim, &view, &ps, state, &mut orders, [&unit].into_iter(), &[at], true);
        orders.into_groups()
    };
    assert!(stopped(200, &mut state).is_empty());
    state.orders.insert(unit.id, LastOrder { kind: MOVE, target: cell_key(at), frame: 1 });
    let sent = stopped(201, &mut state);
    assert!(matches!(sent[0][0].payload, Command::Move { target_rx, target_ry, .. }
        if distance_sq(at, (target_rx, target_ry)) == 2));
    assert!(stopped(231, &mut state).is_empty());
    let mut other = get("MTNK").clone();
    assert!(!amphibious_runner(&other));
    other.zone = get("ROBO").zone;
    assert!(amphibious_runner(&other));
    other.speed = 0;
    assert!(!amphibious_runner(&other));
}

// Move around a guarded approach to an otherwise open crate. Check
// both legs and require progress so a detour cannot circle the same gun.
fn flank(from: Cell, goal: Cell, valid: impl Fn(Cell) -> bool) -> Option<Cell> {
    let dx = i32::from(goal.0) - i32::from(from.0);
    let dy = i32::from(goal.1) - i32::from(from.1);
    let span = dx.abs().max(dy.abs());
    if span < 8 {
        return None;
    }
    let mut best = None;
    for step in [1, 2, 3] {
        for offset in [6, -6, 12, -12, 20, -20] {
            let x = i32::from(from.0) + step * dx / 4 + dy * offset / span;
            let y = i32::from(from.1) + step * dy / 4 - dx * offset / span;
            let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                continue;
            };
            let at = (x, y);
            let remaining = distance_sq(at, goal);
            if remaining >= distance_sq(from, goal) {
                continue;
            }
            let key = (isqrt(distance_sq(from, at)) + isqrt(remaining), at);
            if best.is_none_or(|old| key < old) && valid(at) {
                best = Some(key);
            }
        }
    }
    best.map(|(_, c)| c)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn collectors_detour_around_fire_but_never_into_a_guarded_crate() {
    let a = (20, 20);
    let b = (50, 20);
    let pick = |gun| {
        flank(a, b, |via| {
            distance_to_way_sq(gun, a, via) > 64 && distance_to_way_sq(gun, via, b) > 64
        })
    };
    assert!(pick((35, 20)).is_some());
    assert!(pick(b).is_none());
    assert!(flank(a, (21, 20), |_| true).is_none());
}
