//! Emergency orders take precedence over routine movement, including
//! harvesting and the last-stand planner. The engine receives ordinary clicks.
use super::*;
use crate::map::entities::EntityCategory;
use crate::sim::command::CommandEnvelope;
use crate::sim::commander_bridge::{ImpactProfile, IncomingImpact, incoming_impacts};
use crate::sim::production::can_sell_building;

mod fallout;
use fallout::Field;

pub(super) const EVACUATE: u8 = 36;

/// The emergency pass still has the last word if the impact is pending.
pub(super) fn recent_escape(order: Option<&LastOrder>, frame: u32) -> bool {
    order.is_some_and(|o| o.kind == EVACUATE && frame.saturating_sub(o.frame) <= 90)
}

/// Room for the largest foundations, measured from their own cell.
const MOST_FOUNDATION: i32 = 12;
type Cell = (u16, u16);

// Allow time for the order and the start of movement. Only spend
// a firing opportunity if the mover can clear the damaging radius.
fn time_to_dodge(profile: ImpactProfile, speed: i32, radius: i32, distance: i32) -> bool {
    let (frames, snap) = match profile {
        ImpactProfile::Falling { frames } | ImpactProfile::Rocket { frames } => (frames, 0),
        ImpactProfile::Shell { frames, snap } => (frames, snap),
        ImpactProfile::Nuclear => return true,
    };
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed);
    let gap = ((radius - distance).max(0) * 256 + 128).max(snap.saturating_add(1));
    frames.saturating_sub(2).saturating_mul(step) >= gap
}

/// Whether a hit is worth leaving a fight for: at least an eighth of the
/// health that is left. Chip damage must not stop an attack.
fn worth_dodging(damage: i32, hp: i32) -> bool {
    damage > 0 && damage.saturating_mul(8) >= hp
}

/// Whether a dodge under way is finished whatever the time left. Shells are
/// left out: a unit on the move ignores them, so one that still weighs a
/// shell has already stopped and would have to start again.
fn finishes_dodge(leaving: bool, profile: ImpactProfile) -> bool {
    leaving && !matches!(profile, ImpactProfile::Shell { .. })
}

fn outside(cell: Cell, blasts: &[IncomingImpact<'_>]) -> bool {
    blasts
        .iter()
        .all(|b| distance_sq(cell, b.cell) > (b.radius + 1).pow(2))
}

fn escape(from: Cell, bound: i32, valid: impl Fn(Cell) -> bool) -> Option<Cell> {
    let mut best = None;
    for r in 1..=bound {
        if best.is_some_and(|(d, _)| r * r > d) {
            break;
        }
        for x in -r..=r {
            for y in [-r, r] {
                for (dx, dy) in [(x, y), (y, x)] {
                    let (Some(a), Some(b)) = (
                        from.0.checked_add_signed(dx as i16),
                        from.1.checked_add_signed(dy as i16),
                    ) else {
                        continue;
                    };
                    let cell = (a, b);
                    let key = (dx * dx + dy * dy, cell);
                    if best.is_none_or(|old| key < old) && valid(cell) {
                        best = Some(key);
                    }
                }
            }
        }
    }
    best.map(|(_, c)| c)
}

#[derive(Default)]
pub(crate) struct Response<'a> {
    field: Option<Field<'a>>,
    assigned: BTreeSet<u64>,
    trips: Vec<(u64, LastOrder)>,
    emergency: Vec<CommandEnvelope>,
}

pub(crate) fn prepare<'a>(
    sim: &'a Simulation,
    rules: &'a RuleSet,
    profiles: &Profiles,
    view: &View,
    state: &ArmyState,
    production: bool,
) -> Response<'a> {
    let mut blasts = incoming_impacts(sim, rules);
    blasts.retain(|b| b.threatens(sim, view.owner));
    // A unit that has begun to leave a blast finishes it, however little
    // time or damage is left. Turning back halfway is the worst choice.
    let leaving = |id| state.orders.get(&id)
        .is_some_and(|o| o.kind == EVACUATE && view.frame.saturating_sub(o.frame) <= 90);
    // Forget what even the fastest mover could not leave from the edge of
    // the blast: most shells land before anyone gets going.
    if !view.own.iter().any(|u| leaving(u.id)) {
        let fastest = view.own.iter().filter(|u| !u.kind.building())
            .filter_map(|u| profiles.get(u.type_id))
            .filter(|p| !p.flies).map(|p| p.speed).max().unwrap_or(0);
        blasts.retain(|b| time_to_dodge(b.profile, fastest, b.radius, b.radius));
    }
    let mut field = Field::new(sim, rules);
    if blasts.is_empty() && field.is_none() {
        return Response::default();
    }
    // Room to get around the edge of a building or another overlapping site.
    let bound = blasts
        .iter()
        .map(|b| b.radius)
        .chain(sim.radiation().sites().map(|s| s.spread().clamp(0, 64)))
        .max()
        .unwrap_or(0)
        .saturating_add(9);
    let avoid = StructureAvoidance::new(sim, rules, view, profiles);
    let mut trips = Vec::new();
    let mut assigned = BTreeSet::new();
    let mut used = BTreeSet::new();
    let mut emergency = Vec::new();
    for u in &view.own {
        if u.invulnerable || u.hp <= 0 || u.docked || u.airborne || u.in_team {
            continue;
        }
        let building = u.kind.building();
        let infantry = u.category == EntityCategory::Infantry;
        // The live radiation receiver handles vehicles as well as infantry.
        // Only buildings stop needing evacuation checks after impact.
        let mobile = infantry || u.category == EntityCategory::Unit;
        if !mobile && (!building || blasts.is_empty()) {
            continue;
        }
        // A worker attached to its miner cannot receive player orders.
        if infantry
            && sim
                .entities()
                .get(u.id)
                .is_some_and(|e| e.seldom.slave.owner().is_some())
        {
            continue;
        }
        let on_path = field.as_mut().filter(|_| mobile).and_then(|field| {
            let p = profiles
                .get(u.type_id)
                .filter(|p| p.speed > 0 && !p.flies)?;
            field.watch(u, p);
            field.navigation(u.id)
        });
        let hot = |c| mobile && field.as_ref().is_some_and(|f| f.hot(u.id, c));
        let exposed = hot(u.cell);
        let trip = state.orders.get(&u.id).filter(|o| {
            o.kind == EVACUATE
                && view.frame.saturating_sub(o.frame) <= 90
                && outside(decode_cell_key(o.target), &blasts)
                && !hot(decode_cell_key(o.target))
                && (exposed || blasts.iter().any(|b|
                    matches!(b.profile, ImpactProfile::Nuclear)
                        && distance_sq(u.cell, b.cell) <= (b.radius + 3).pow(2)))
        });
        if let Some(o) = trip
            && ((!exposed && outside(u.cell, &blasts))
                || (u.mission == Some(MissionType::Move)
                    && (!exposed || on_path == Some(decode_cell_key(o.target)))))
        {
            used.insert(decode_cell_key(o.target));
            assigned.insert(u.id);
            trips.push((
                u.id,
                LastOrder {
                    frame: view.frame,
                    ..*o
                },
            ));
            continue;
        }
        // Movement can stop one cell short. Finish the escape even if
        // the tank has already crossed the damage threshold on its way out.
        let mut incoming_damage = 0i32;
        let danger = exposed
            || trip.is_some()
            || blasts.iter().any(|b| {
                // A building's cell is a corner of it: leave room for the
                // largest foundation before walking the blast cell by cell.
                let margin = if building { MOST_FOUNDATION } else { 1 };
                if distance_sq(u.cell, b.cell) > (b.radius + margin).pow(2) {
                    return false;
                }
                if building {
                    // Count overlapping terminal strikes together, never
                    // launch orders, distant salvos or intercepted rounds.
                    if production && b.descending && !bridges::deck_at(sim, b.cell)
                        && let Some(damage) = b.forecast(sim, rules, u.id)
                    {
                        incoming_damage = incoming_damage.saturating_add(damage.max(0));
                    }
                    return incoming_damage >= u.hp;
                }
                if !matches!(b.profile, ImpactProfile::Nuclear) {
                    if matches!(b.profile, ImpactProfile::Shell { .. })
                        && (u.deployed || u.mission == Some(MissionType::Move))
                    {
                        return false;
                    }
                    let going = finishes_dodge(leaving(u.id), b.profile);
                    if !going && !profiles.get(u.type_id).is_some_and(|p|
                        time_to_dodge(b.profile, p.speed, b.radius, distance_sq(u.cell, b.cell).isqrt()))
                    {
                        return false;
                    }
                    let damage = b.forecast(sim, rules, u.id).unwrap_or(0).max(0);
                    // Small hits can be lethal together.
                    incoming_damage = incoming_damage.saturating_add(damage);
                    let fighting = u.mission == Some(MissionType::Attack) || out_with_attack(state, u.id);
                    // A field guard must pack up before the missile arrives.
                    // Other deployed infantry still weigh the incoming damage.
                    let field_guard = infantry && u.deployed
                        && matches!(b.profile, ImpactProfile::Rocket { .. })
                        && super::fields::site(sim, rules, profiles, u.type_id, Some(u.id)).is_some();
                    return if going || !fighting || field_guard {
                        damage > 0
                    } else {
                        worth_dodging(incoming_damage, u.hp)
                    };
                }
                // Underwater armor can hide the threat in the damage
                // forecast. Leave the impact area even at full health.
                infantry
                    || profiles.get(u.type_id).is_some_and(|p| p.naval)
                    || b.forecast(sim, rules, u.id)
                        .is_some_and(|d| d >= u.hp - u.hp / 3)
            });
        let payload = if !danger {
            // Cancel an existing unsafe march even when no other tactic
            // issues orders this turn. The field can appear mid-journey.
            if !on_path
                .is_some_and(|to| field.as_ref().is_some_and(|f| f.crosses(u.id, u.cell, to)))
            {
                continue;
            }
            Command::Stop { entity_id: u.id }
        } else if building {
            if !can_sell_building(sim, rules, u.id) {
                continue;
            }
            Command::SellBuilding { entity_id: u.id }
        } else {
            // A normal move starts undeployment and retains the destination.
            // A separate deploy click can leave a survivor guarding the field.
            if infantry && u.deploy_transitioning {
                assigned.insert(u.id);
                continue;
            }
            let Some(p) = profiles.get(u.type_id) else {
                continue;
            };
            if p.speed <= 0 || p.flies {
                continue;
            }
            let Some(zone) = reach_of(sim, profiles, u) else {
                continue;
            };
            let legal = |c| {
                outside(c, &blasts)
                    && reaches(sim, zone, c, 0)
                    && !avoid.cell_blocks_ground_move(c, infantry)
                    && !hot(c)
            };
            // The old trip alone cannot manufacture danger. Once a
            // real threat is confirmed, keep an already-safe live move
            // without issuing it again or switching to a nearer tile.
            if u.mission == Some(MissionType::Move)
                && let Some(o) = state.orders.get(&u.id).filter(|o| o.kind == EVACUATE)
                && let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) =
                    sim.entities().get(u.id).and_then(|e| e.navigation.nav_com())
                && (rx, ry) == decode_cell_key(o.target) && legal((rx, ry))
            {
                used.insert((rx, ry));
                assigned.insert(u.id);
                trips.push((u.id, LastOrder { frame: view.frame, ..*o }));
                continue;
            }
            let Some(at) = escape(u.cell, bound, |c| !used.contains(&c) && legal(c))
                .or_else(|| escape(u.cell, bound, legal))
            else {
                continue;
            };
            used.insert(at);
            trips.push((
                u.id,
                LastOrder {
                    kind: EVACUATE,
                    target: cell_key(at),
                    frame: view.frame,
                },
            ));
            Command::Move {
                entity_id: u.id,
                target_rx: at.0,
                target_ry: at.1,
            }
        };
        assigned.insert(u.id);
        emergency.push(CommandEnvelope::new(
            view.owner,
            sim.session().tick(),
            payload,
        ));
    }
    Response {
        field,
        assigned,
        trips,
        emergency,
    }
}

impl Response<'_> {
    pub(crate) fn apply(self, state: &mut ArmyState, groups: &mut Vec<Vec<CommandEnvelope>>) {
        let Self {
            field,
            assigned,
            trips,
            emergency,
        } = self;
        for e in &emergency {
            if let Command::Stop { entity_id } = e.payload {
                state.orders.remove(&entity_id);
            }
        }
        state.orders.extend(trips);
        if assigned.is_empty() && field.is_none() {
            return;
        }
        for group in groups.iter_mut() {
            group.retain(|e| {
                let Some(id) = e.payload.ordered_object() else {
                    return true;
                };
                if assigned.contains(&id) {
                    return false;
                }
                if field.as_ref().is_some_and(|f| f.blocks(id, &e.payload)) {
                    // Do not leave a vetoed order in the deduplication cache.
                    state.orders.remove(&id);
                    return false;
                }
                true
            });
        }
        groups.retain(|g| !g.is_empty());
        if !emergency.is_empty() {
            groups.push(emergency);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn only_launched_missiles_preempt_orders_and_only_lethal_payloads_sell() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::projectile::{ProjectilePayload, ProjectileTarget};
    let mut rules=RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=LIGHT\n1=HEAVY\n2=DIVER\n[Water]\nFloat=100%\n[DIVER]\nNaval=yes\nUnderwater=yes\nMovementZone=Water\nSpeedType=Float\nStrength=1400\nSpeed=6\n[InfantryTypes]\n0=WALK\n[BuildingTypes]\n0=SITE\n1=FORT\n\
        [LIGHT]\nSpeed=6\nStrength=300\nPrimary=NukePayload\n[HEAVY]\nSpeed=4\nStrength=1200\n\
        [WALK]\nSpeed=4\nStrength=900\n[SITE]\nStrength=100\nCost=500\n[FORT]\nStrength=1500\nCost=700\n\
        [Warheads]\n0=BURST\n1=LIFT\n[LIFT]\nNukeMaker=yes\n\
        [BURST]\nCellSpread=5\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
        [NukePayload]\nDamage=500\nRange=5\nROF=30\nProjectile=Shell\nWarhead=BURST\n[Shell]\nAG=yes\n")).unwrap();
    for name in ["SITE", "FORT"] {
        rules.set_buildup_control_for_test(name, [0, 8, 1]);
    }
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let mut x = 19;
    let [light, heavy, walk, site, fort] = ["LIGHT", "HEAVY", "WALK", "SITE", "FORT"].map({
        |name| {
            x += 1;
            sim.spawn_object(name, "Russians", x, 22, 0, &rules)
                .unwrap()
        }
    });
    crate::sim::arena_fixture::flood(&mut sim, &rules, 64,
        (25..45).flat_map(|x| (12..36).map(move |y| (x,y))));
    let diver = sim.spawn_object("DIVER", "Russians", 26, 22, 0, &rules).unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let mut state = ArmyState::default();
    let mut groups = vec![vec![CommandEnvelope::new(
        owner,
        0,
        Command::Move {
            entity_id: light,
            target_rx: 22,
            target_ry: 22,
        },
    )]];
    for (n, wh) in ["BURST", "LIFT", "BURST"].into_iter().enumerate() {
        let mut p =
            ProjectilePayload::new(500, sim.interner_mut_for_test().intern(wh), None, false);
        if n == 2 {
            p = p.with_installed_weapon(Some(sim.interner_mut_for_test().intern("NukePayload")));
        }
        sim.projectiles_mut_for_test().construct(
            100 + n as u64,
            100 + n as i32,
            0,
            0,
            ProjectileTarget::Cell { rx: 22, ry: 22 },
            p,
        );
        sim.set_logic_order_for_test(vec![100 + n as u64]);
        if n == 2 {
            assert!(incoming_impacts(&sim, &rules).is_empty());
            sim.projectiles_mut_for_test()
                .get_mut(102)
                .unwrap()
                .set_velocity_for_test(crate::sim::projectile::ProjectileVelocity::new(0, 0, -100));
        }
        let result = prepare(&sim, &rules, &profiles, &view, &state, true);
        if n == 0 {
            assert!(result.assigned.is_empty());
            continue;
        }
        assert!(result.assigned.contains(&light) && result.assigned.contains(&walk));
        assert!(!result.assigned.contains(&heavy) && !result.assigned.contains(&fort));
        assert_eq!(result.assigned.contains(&site), n == 2);
        assert!(
            !prepare(&sim, &rules, &profiles, &view, &state, false)
                .assigned
                .contains(&site)
        );
        state.orders.clear();
        result.apply(&mut state, &mut groups);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].len(), n + 2);
        let to = decode_cell_key(state.orders[&diver].target);
        assert!(distance_sq(to, (22,22)) > 36);
        assert!(reach_at(&sim, MovementZone::Water, to).is_some());
        for id in [light, walk] {
            assert!(distance_sq(decode_cell_key(state.orders[&id].target), (22, 22)) > 36);
        }
    }

    // A single nonlethal hit does not justify a sale. Two terminal
    // hits in the same window do, until one of them is intercepted.
    let mut damaged = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    damaged.own.iter_mut().find(|u| u.id == site).unwrap().hp = 750;
    assert!(!prepare(&sim, &rules, &profiles, &damaged, &state, true).assigned.contains(&site));
    let wh = sim.interner_mut_for_test().intern("BURST");
    let weapon = sim.interner_mut_for_test().intern("NukePayload");
    sim.projectiles_mut_for_test().construct(103, 103, 0, 0,
        ProjectileTarget::Cell { rx: 22, ry: 22 },
        ProjectilePayload::new(500, wh, None, false).with_installed_weapon(Some(weapon)));
    sim.projectiles_mut_for_test().get_mut(103).unwrap()
        .set_velocity_for_test(crate::sim::projectile::ProjectileVelocity::new(0, 0, -100));
    sim.set_logic_order_for_test(vec![102, 103]);
    assert!(prepare(&sim, &rules, &profiles, &damaged, &state, true).assigned.contains(&site));
    sim.set_logic_order_for_test(vec![102]);
    assert!(!prepare(&sim, &rules, &profiles, &damaged, &state, true).assigned.contains(&site));

    let saved = state.orders[&light];
    view.own.iter_mut().find(|u| u.id == light).unwrap().hp = 5000;
    let retry = prepare(&sim, &rules, &profiles, &view, &state, true);
    assert!(
        retry
            .emergency
            .iter()
            .any(|e| e.payload.ordered_object() == Some(light))
    );

    view.own.iter_mut().find(|u| u.id == light).unwrap().cell = decode_cell_key(saved.target);
    let held = prepare(&sim, &rules, &profiles, &view, &state, true);
    assert!(held.assigned.contains(&light));
    assert!(
        held.emergency
            .iter()
            .all(|e| e.payload.ordered_object() != Some(light))
    );
    sim.set_logic_order_for_test(Vec::new());
    assert!(
        prepare(&sim, &rules, &profiles, &view, &state, true)
            .assigned
            .is_empty()
    );
}

#[cfg(all(test, tests_sim_commander))]
mod tests;

#[test]
fn only_hostile_airborne_rockets_clear_the_target_before_the_dive() {
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::rocket_movement::move_to;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let tank = sim.spawn_object("HTNK", "Russians", 46, 46, 0, rules).unwrap();
    let missile = sim.spawn_object("CMISL", "Americans", 32, 46, 0, rules).unwrap();
    let owner = sim.interner().get("Russians").unwrap();
    let shooter = sim.interner().get("Americans").unwrap();
    sim.set_logic_order_for_test(vec![tank, missile]);
    let profiles = Profiles::new(sim.interner(), rules);
    let view = View::read(&sim, rules, &profiles, owner, false, false).unwrap();
    let check = |sim: &Simulation| {
        let state = ArmyState::default();
        prepare(sim, rules, &profiles, &view, &state, true).assigned.contains(&tank)
    };
    assert!(!check(&sim));
    let r = sim.entities_mut_for_test().get_mut(missile).unwrap()
        .locomotor.as_mut().unwrap().rocket_runtime_mut().unwrap();
    move_to(r, rules.rocket_block("CMISL").0, DriveCoord {
        x: 46 * 256 + 128, y: 46 * 256 + 128, z: 0,
    }, 0);
    r.set_mission_state_for_test(4); // cruising
    let impacts = incoming_impacts(&sim, rules);
    assert_eq!(impacts.len(), 1);
    assert!(!impacts[0].descending);
    assert!(!impacts[0].threatens(&sim, shooter));
    assert!(check(&sim));
    let mut moving = View::read(&sim, rules, &profiles, owner, false, false).unwrap();
    moving.own.iter_mut().find(|u| u.id == tank).unwrap().mission = Some(MissionType::Move);
    let mut pending = ArmyState::default();
    pending.orders.insert(tank, LastOrder {
        kind: EVACUATE, target: cell_key((39, 46)), frame: moving.frame,
    });
    sim.entities_mut_for_test().get_mut(tank).unwrap().navigation.set_nav_com_for_test(
        Some(crate::sim::components::NavTargetRef::Cell { rx: 39, ry: 46 }));
    let response = prepare(&sim, rules, &profiles, &moving, &pending, true);
    assert!(response.assigned.contains(&tank) && response.emergency.is_empty());
    assert_eq!(response.trips[0].1.target, cell_key((39, 46)));
    sim.set_logic_order_for_test(vec![tank]);
    assert!(!check(&sim));
    assert!(!prepare(&sim, rules, &profiles, &moving, &pending, true).assigned.contains(&tank));
}

#[test]
fn an_attacker_ignores_scratches_but_a_dodge_once_begun_is_finished() {
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::rocket_movement::move_to;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let tank = sim.spawn_object("HTNK", "Russians", 46, 46, 0, rules).unwrap();
    let missiles = [44, 48].map(|y| sim.spawn_object("CMISL", "Americans", 32, y, 0, rules).unwrap());
    let speed = |sim: &mut Simulation, id, speed: f64| sim.entities_mut_for_test().get_mut(id).unwrap()
        .locomotor.as_mut().unwrap().rocket_runtime_mut().unwrap().set_current_speed_for_test(speed);
    for id in missiles {
        let r = sim.entities_mut_for_test().get_mut(id).unwrap()
            .locomotor.as_mut().unwrap().rocket_runtime_mut().unwrap();
        move_to(r, rules.rocket_block("CMISL").0, DriveCoord {
            x: 46 * 256 + 128, y: 46 * 256 + 128, z: 0,
        }, 0);
        r.set_mission_state_for_test(4); // cruising
        speed(&mut sim, id, 20.0);
    }
    let owner = sim.interner().get("Russians").unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let mut view = View::read(&sim, rules, &profiles, owner, false, false).unwrap();
    let begun = |view: &View| {
        let mut state = ArmyState::default();
        state.orders.insert(tank, LastOrder {
            kind: EVACUATE, target: cell_key((39, 46)), frame: view.frame,
        });
        state
    };
    let dodges = |sim: &Simulation, view: &View, state: &ArmyState|
        prepare(sim, rules, &profiles, view, state, true).assigned.contains(&tank);
    let fresh = ArmyState::default();

    sim.set_logic_order_for_test(vec![tank, missiles[0]]);
    let guard = sim.spawn_object("DESO", "Russians", 46, 45, 0, rules).unwrap();
    let gi = sim.spawn_object("E1", "Russians", 46, 47, 0, rules).unwrap();
    sim.entity_mut_for_test(guard).unwrap().mission_leaf
        .set_infantry_doing_verified(crate::sim::commander_bridge::fixtures::DO_DEPLOYED).unwrap();
    sim.entity_mut_for_test(gi).unwrap().mission_leaf
        .set_infantry_doing_verified(crate::sim::commander_bridge::fixtures::DO_DEPLOYED).unwrap();
    let mut defense = View::read(&sim, rules, &profiles, owner, false, false).unwrap();
    for id in [guard, gi] {
        let posted = defense.own.iter_mut().find(|u| u.id == id).unwrap();
        assert!(posted.deployed);
        posted.mission = Some(MissionType::Attack);
        posted.hp = 10000;
    }
    let response = prepare(&sim, rules, &profiles, &defense, &fresh, true);
    assert!(response.trips.iter().any(|(id, order)| *id == guard && order.kind == EVACUATE));
    let damage = incoming_impacts(&sim, rules)[0].forecast(&sim, rules, gi).unwrap();
    assert!(damage > 0 && !worth_dodging(damage, 10000));
    assert!(!response.assigned.contains(&gi), "ordinary deployed infantry keep firing");
    defense.own.iter_mut().find(|u| u.id == gi).unwrap().hp = damage * 8;
    assert!(prepare(&sim, rules, &profiles, &defense, &fresh, true).assigned.contains(&gi));
    let hit = incoming_impacts(&sim, rules)[0].forecast(&sim, rules, tank).unwrap();
    assert!(hit > 0);
    let own = view.own.iter_mut().find(|u| u.id == tank).unwrap();
    (own.hp, own.mission) = (hit * 8 + 1, Some(MissionType::Attack));
    assert!(!dodges(&sim, &view, &fresh), "one scratch does not stop an attack");
    assert!(dodges(&sim, &view, &begun(&view)), "a dodge is not broken off");
    sim.set_logic_order_for_test(vec![tank, missiles[0], missiles[1]]);
    assert!(dodges(&sim, &view, &fresh), "two scratches count together");
    sim.set_logic_order_for_test(vec![tank, missiles[0]]);
    view.own.iter_mut().find(|u| u.id == tank).unwrap().mission = Some(MissionType::Guard);
    assert!(dodges(&sim, &view, &fresh), "an idle tank has nothing to lose");
    view.own.iter_mut().find(|u| u.id == tank).unwrap().mission = Some(MissionType::Move);
    assert!(dodges(&sim, &view, &fresh));
    let wave = ArmyState { mode: Mode::Advance, wave: vec![tank], ..Default::default() };
    assert!(!dodges(&sim, &view, &wave), "a scratch does not stop the wave on its way");

    // Fourteen cells in less than three frames: too late to start.
    speed(&mut sim, missiles[0], 2000.0);
    assert!(!dodges(&sim, &view, &fresh));
    assert!(dodges(&sim, &view, &begun(&view)));
}

#[test]
fn a_tank_that_has_stopped_does_not_run_from_a_shell_it_cannot_escape() {
    let shell = ImpactProfile::Shell { frames: 12, snap: 384 };
    assert!(!finishes_dodge(true, shell));
    assert!(finishes_dodge(true, ImpactProfile::Rocket { frames: 1 }));
    assert!(finishes_dodge(true, ImpactProfile::Falling { frames: 1 }));
    assert!(!finishes_dodge(false, ImpactProfile::Rocket { frames: 1 }));
}

#[test]
fn a_fast_scout_can_dodge_a_shell_that_a_heavy_tank_cannot() {
    let shell = ImpactProfile::Shell { frames: 9, snap: 0 };
    assert!(!time_to_dodge(shell, 6, 0, 0));
    assert!(time_to_dodge(shell, 12, 0, 0));
    assert!(!time_to_dodge(ImpactProfile::Shell { frames: 9, snap: 384 }, 12, 0, 0));
    assert!(!time_to_dodge(shell, 12, 2, 0));
    assert!(time_to_dodge(ImpactProfile::Falling { frames: 32 }, 6, 1, 0));
    assert!(!time_to_dodge(ImpactProfile::Falling { frames: 4 }, 6, 1, 0));
    assert!(time_to_dodge(ImpactProfile::Rocket { frames: 60 }, 6, 1, 0));
    assert!(!time_to_dodge(ImpactProfile::Rocket { frames: 4 }, 6, 1, 0));
}

#[test]
fn chip_damage_does_not_call_a_tank_out_of_its_attack() {
    assert!(!worth_dodging(0, 1));
    assert!(!worth_dodging(49, 400));
    assert!(worth_dodging(50, 400));
    assert!(worth_dodging(49, 100));
    assert!(worth_dodging(i32::MAX, i32::MAX));
}

#[test]
fn a_projectile_gains_and_loses_a_predictable_impact_with_its_flight_profile() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::projectile::{ProjectileCoord, ProjectilePayload, ProjectileTarget, ProjectileVelocity};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Warheads]\n0=Splash\n[Splash]\nCellSpread=1\n",
    )).unwrap();
    let mut sim = rival_arena(&rules, 3);
    let wh = sim.interner_mut_for_test().intern("Splash");
    let p = ProjectilePayload::new(75, wh, None, false);
    sim.projectiles_mut_for_test().construct(88, 88, 1, 0, ProjectileTarget::Entity(9), p);
    sim.set_logic_order_for_test(vec![88]);
    let set = |sim: &mut Simulation, arc, drop, scatter| {
        let shot = sim.projectiles_mut_for_test().get_mut(88).unwrap();
        shot.set_position_for_test(ProjectileCoord::new(800, 0, 2000));
        shot.set_velocity_for_test(ProjectileVelocity::new(-40, 0, -5));
        let c = shot.collision_mut_for_test();
        c.arcing = arc;
        c.dropping = drop;
        c.inaccurate = scatter;
    };
    set(&mut sim, false, false, false);
    assert!(incoming_impacts(&sim, &rules).is_empty());
    set(&mut sim, true, false, false);
    let impacts = incoming_impacts(&sim, &rules);
    assert!(matches!(impacts[0].profile, ImpactProfile::Shell { frames: 20, snap: 384 }));
    assert!(!impacts[0].descending);
    set(&mut sim, false, true, false);
    let impacts = incoming_impacts(&sim, &rules);
    assert!(matches!(impacts[0].profile, ImpactProfile::Falling { frames } if frames > 0));
    set(&mut sim, false, true, true);
    assert!(incoming_impacts(&sim, &rules).is_empty());
}

#[test]
fn a_vertical_bomb_uses_the_live_ramp_and_never_calls_for_a_sale() {
    use crate::sim::projectile::{ProjectileCoord, ProjectilePayload, ProjectileTarget, ProjectileTrajectory, ProjectileVelocity};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 3);
    let kind = rules.projectile("BlimpBombP").unwrap();
    assert!(kind.vertical && !kind.dropping && !kind.arcing);
    let weapon = rules.weapon("BlimpBomb").unwrap();
    let wh = sim.interner_mut_for_test().intern(&rules.weapon_warhead(weapon).unwrap().id);
    let payload = ProjectilePayload::new(weapon.damage, wh, None, false);
    sim.projectiles_mut_for_test().construct(88, 88, 1, 0, ProjectileTarget::Entity(9), payload);
    sim.set_logic_order_for_test(vec![88]);
    let set = |sim: &mut Simulation, height, vz| {
        let shot = sim.projectiles_mut_for_test().get_mut(88).unwrap();
        shot.set_position_for_test(ProjectileCoord::new(2048, 4096, height));
        shot.set_velocity_for_test(ProjectileVelocity::new(0, 0, vz));
        shot.set_trajectory_for_test(ProjectileTrajectory::Vertical {
            acceleration: kind.acceleration, max_speed: 60, detonation_altitude: 20000,
        });
    };
    set(&mut sim, 1200, 10);
    assert!(incoming_impacts(&sim, rules).is_empty());
    set(&mut sim, 1200, -10);
    let far = incoming_impacts(&sim, rules);
    assert_eq!(far[0].cell, (8,16));
    assert!(!far[0].descending);
    set(&mut sim, 100, -10);
    let near = incoming_impacts(&sim, rules);
    let frames = |b: &IncomingImpact<'_>| match b.profile {
        ImpactProfile::Falling { frames } => frames,
        _ => panic!("a bomb falls"),
    };
    assert!(frames(&near[0]) < frames(&far[0]));
    assert!(!near[0].descending, "a sale would not finish before the bomb lands");
}

// An enemy sphere can use the same 3x3 as its source or as a crush
// destination. Keep mining on a separate ore cell. Do not break
// a sortie, a pickup, a repair or our own superweapon staging.
pub(super) fn spread(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    resting: &mut BTreeSet<u64>,
) {
    if !view
        .enemies
        .iter()
        .any(|&e| superweapons::imminent_sphere(sim, rules, e))
    {
        return;
    }
    use super::super::harvester_route::{can_space, live_ore};
    use crate::sim::components::NavTargetRef;
    const SPACE_ORE: u8 = 52;
    let mut mass = std::collections::BTreeMap::new();
    let mut arrivals = std::collections::BTreeMap::new();
    let mut candidates = vec![];
    for u in &view.own {
        if !matches!(u.kind, Kind::Vehicle | Kind::Naval | Kind::Harvester)
            || u.docked
            || u.airborne
            || u.invulnerable
            || u.in_team
            || u.hp <= 0
        {
            continue;
        }
        let Some(p) = profiles.get(u.type_id) else {
            continue;
        };
        if p.flies
            || p.speed <= 0
            || p.organic
            || (rules.ares_form()
                && sim
                    .interner()
                    .object_type(u.type_id, rules)
                    .is_none_or(|ty| !ty.ares_chronoshift().allow || !ty.warpable))
        {
            continue;
        }
        let value = i64::from(p.cost.max(0));
        change_mass(&mut mass, u.cell, value, 1);
        // A miner already driving to another patch is leaving one
        // cluster and may create another. Count it once in each view.
        let nav = sim.entities().get(u.id).and_then(|e| e.navigation.nav_com());
        let destination = match nav {
            Some(NavTargetRef::Cell { rx, ry }) if u.kind == Kind::Harvester
                && (u.mission == Some(MissionType::Harvest)
                    || state.orders.get(&u.id).is_some_and(|o| o.kind == SPACE_ORE && o.target == cell_key((rx, ry)))) => (rx, ry),
            _ => u.cell,
        };
        change_mass(&mut arrivals, destination, value, 1);
        if !orders.held(u.id)
            && !resting.contains(&u.id)
            && !u.deployed
            && !u.deploy_transitioning
            && !state.wave.contains(&u.id)
            && !state
                .orders
                .get(&u.id)
                .is_some_and(|o| superweapons::staging(o, view.frame))
            && !state.boarding.contains_key(&u.id)
            && !state.crew_wait.contains_key(&u.id)
            && !state.raiders.contains_key(&u.id)
            && !state.trips.iter().any(|t| t.passengers.contains(&u.id))
            && u.passengers == 0
            && u.cargo.is_empty()
            && (if u.kind == Kind::Harvester {
                // A harvest order can converge on the same tile as several
                // other miners. Keep an accepted diversion while it is safe.
                can_space(sim, rules, u) && !state.orders.get(&u.id).is_some_and(|o|
                    o.kind == SPACE_ORE && o.target == cell_key(destination)
                        && view.frame.saturating_sub(o.frame) < 60)
            } else {
                matches!(u.mission, Some(MissionType::Guard | MissionType::AreaGuard | MissionType::Sleep))
            })
            && sim.entities().attack_target_of(u.id).is_none()
            && (nav.is_none() || (u.kind == Kind::Harvester && matches!(nav, Some(NavTargetRef::Cell { .. }))))
        {
            candidates.push((u, p, value, destination));
        }
    }
    // Move idle combat vehicles first so a mixed group can keep mining.
    // Divert incoming traffic before disturbing a truck already loading.
    candidates.sort_by_key(|&(u, _, v, to)| (u.kind == Kind::Harvester, to == u.cell, std::cmp::Reverse(v), u.id));
    let mut reserved = BTreeSet::new();
    for (u, p, value, destination) in candidates {
        if !tempting(&arrivals, destination, 0, 0) {
            continue;
        }
        let Some(zone) = reach_of(sim, profiles, u) else {
            continue;
        };
        change_mass(&mut mass, u.cell, -value, -1);
        change_mass(&mut arrivals, destination, -value, -1);
        let miner = u.kind == Kind::Harvester;
        let clear = |c| {
            !reserved.contains(&c)
                && !tempting(&arrivals, c, value, 1)
                && !tempting(&mass, c, value, 1)
                && reaches(sim, zone, c, 0)
                && !orders.blocks_ground_cell(c, false)
                && !view.own.iter().any(|v| v.cell == c)
                && !view.contacts().any(|e| {
                    profiles.get(e.type_id).is_some_and(|g| {
                        g.rate_vs(p) > 0
                            && distance_sq(e.cell, c) <= (g.ground_range.clamp(0, 64) + 2).pow(2)
                    })
                })
        };
        let ore = miner.then(|| escape(u.cell, 14, |c| live_ore(sim, rules, c) && clear(c))).flatten();
        // The last ore can fit entirely inside one strike. Step off
        // the patch briefly rather than losing every truck. Normal routing
        // resumes idle miners when the warning clears.
        let next = ore.or_else(|| {
            escape(u.cell, if miner { 8 } else { 4 }, clear)
        }).filter(|&at| {
            !miner || orders.issue(state, &[u], SPACE_ORE, cell_key(at), None, |id| {
                if ore.is_some() {
                    Command::clicked_mission(id, MissionType::Harvest,
                        crate::sim::combat::TargetKind::Cell(at.0, at.1))
                } else {
                    Command::Move { entity_id: id, target_rx: at.0, target_ry: at.1 }
                }
            })
        });
        if let Some(at) = next {
            if !miner { orders.move_to_exact(state, u, at); }
            orders.hold(u.id);
            resting.insert(u.id);
            reserved.insert(at);
        }
        change_mass(&mut mass, next.unwrap_or(u.cell), value, 1);
        change_mass(&mut arrivals, next.unwrap_or(destination), value, 1);
    }
}

fn centers(at: Cell) -> impl Iterator<Item = Cell> {
    (at.0.saturating_sub(1)..=at.0.saturating_add(1))
        .flat_map(move |x| (at.1.saturating_sub(1)..=at.1.saturating_add(1)).map(move |y| (x, y)))
}
fn change_mass(map: &mut std::collections::BTreeMap<Cell, (i64, i32)>, at: Cell, value: i64, n: i32) {
    for center in centers(at) {
        let x = map.entry(center).or_default();
        x.0 += value;
        x.1 += n;
    }
}
fn tempting(map: &std::collections::BTreeMap<Cell, (i64, i32)>, at: Cell, value: i64, n: i32) -> bool {
    centers(at).any(|c| {
        map.get(&c)
            .is_some_and(|&(cost, count)| count + n >= 2 && cost + value >= superweapons::MIN_CLUSTER_VALUE)
    })
}
#[cfg(all(test, tests_sim_commander))]
#[test]
fn chrono_dispersion_counts_offset_squares_and_avoids_a_second_cluster() {
    let mut m = std::collections::BTreeMap::new();
    change_mass(&mut m, (0, 0), 2000, 1);
    assert!(!tempting(&m, (0, 0), 0, 0));
    change_mass(&mut m, (2, 2), 800, 1);
    assert!(tempting(&m, (0, 0), 0, 0));
    change_mass(&mut m, (2, 2), -800, -1);
    change_mass(&mut m, (5, 5), 2000, 1);
    assert!(tempting(&m, (3, 4), 800, 1));
    assert!(!tempting(&m, (3, 1), 800, 1));
}
