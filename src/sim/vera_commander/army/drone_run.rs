//! Plan a single approach behind an armed miner. Hand off to Attack
//! before reaching the turn so the engine can chase the moving target.
use super::*;
use crate::rules::terrain_rules::LandType;
use crate::sim::combat::combat_weapon::ParasiteVictimFacts;
use vera20k_util::util::direction::delta_from_facing;

type Cell = (u16, u16);

pub(super) fn valid_parasite_victim(sim: &Simulation, rules: &RuleSet, victim: &Seen) -> bool {
    let Some((unit, core)) = sim.entities().get_with_core(victim.id) else {
        return false;
    };
    !victim.invulnerable
        && sim
            .interner()
            .object_type(unit.type_ref(), rules)
            .is_some_and(|ty| {
                ParasiteVictimFacts::of(
                    unit,
                    core.status(),
                    core.health(),
                    ty,
                    sim.resolved_terrain(),
                    sim.entities().parasite(victim.id).eater(),
                )
                .admits(false)
            })
}

pub(super) fn armed_miner(victim: &Profile, drone: &Profile) -> bool {
    victim.kind == Kind::Harvester && victim.rate_vs(drone) > 0 && drone.parasite && !drone.naval
}

fn behind(at: Cell, goal: Cell, (dx, dy): (i32, i32)) -> bool {
    let x = i32::from(at.0) - i32::from(goal.0);
    let y = i32::from(at.1) - i32::from(goal.1);
    let dot = x * dx + y * dy;
    dot < 0 && 2 * dot * dot >= (dx * dx + dy * dy) * (x * x + y * y)
}

fn victim_facing(sim: &Simulation, victim: &Seen) -> Option<(i32, i32)> {
    sim.entities()
        .body_facing_byte(victim.id, sim.session().binary_frame())
        .map(delta_from_facing)
}

// Cover the next strategic survey plus a small turn allowance. A fast
// drone can travel past a fixed three-cell handoff between surveys.
pub(super) fn lead(speed: i32) -> i32 {
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed);
    (2 + (step * 30 + 255) / 256).clamp(3, 6)
}

pub(super) fn committed(
    sim: &Simulation,
    state: &ArmyState,
    u: &Own,
    v: &Seen,
    armed: bool,
) -> bool {
    let d = distance_sq(u.cell, v.cell);
    if d <= 3 * 3 {
        return true;
    }
    if state.prey.get(&u.id) == Some(&v.id)
        && d <= (DRONE_JUMP_CELLS + if armed { 6 } else { 3 }).pow(2)
        && state
            .orders
            .get(&u.id)
            .is_some_and(|o| o.kind == ATTACK && o.target == v.id)
    {
        return true;
    }
    armed
        && d <= DRONE_JUMP_CELLS.pow(2)
        && (d <= 5 * 5 || victim_facing(sim, v).is_some_and(|dir| behind(u.cell, v.cell, dir)))
}

fn rear(
    from: Cell,
    goal: Cell,
    dir: (i32, i32),
    radius: i32,
    old: Option<Cell>,
    passable: impl Fn(Cell) -> bool,
    ore: impl Fn(Cell) -> bool,
) -> Option<Cell> {
    // Evaluate the final stretch too. The miner's own cell can contain ore.
    let mut best = None;
    for (x, y) in [
        (10, 0),
        (9, 4),
        (7, 7),
        (4, 9),
        (0, 10),
        (-4, 9),
        (-7, 7),
        (-9, 4),
        (-10, 0),
        (-9, -4),
        (-7, -7),
        (-4, -9),
        (0, -10),
        (4, -9),
        (7, -7),
        (9, -4),
    ] {
        for r in [radius, radius + 2] {
            let point =
                |c: u16, k: i32| u16::try_from(i32::from(c) + (k * r + 5 * k.signum()) / 10).ok();
            let (Some(x), Some(y)) = (point(goal.0, x), point(goal.1, y)) else {
                continue;
            };
            let at = (x, y);
            if !behind(at, goal, dir) || !passable(at) || ore(at) {
                continue;
            }
            let len = isqrt(distance_sq(at, goal));
            let mut slow = 0;
            let mut blocked = false;
            for n in 1..len {
                let c = toward(at, goal, n);
                if !passable(c) {
                    blocked = true;
                    break;
                }
                slow += i32::from(ore(c));
            }
            if blocked {
                continue;
            }
            let change = old.map_or(0, |last| isqrt(distance_sq(at, last)).min(8));
            let key = (slow, isqrt(distance_sq(from, at)) + len + change, at);
            if best.is_none_or(|b| key < b) {
                best = Some(key);
            }
        }
    }
    best.map(|k| k.2)
}

pub(super) fn rear_approach(
    sim: &Simulation,
    state: &ArmyState,
    u: &Own,
    v: &Seen,
    p: &Profile,
    reach: Option<Reach>,
) -> Option<Cell> {
    let reach = reach?;
    let terrain = sim.resolved_terrain()?;
    let radius = (p.ground_range + 2).clamp(6, 10);
    let old = state
        .orders
        .get(&u.id)
        .filter(|o| o.kind == MOVE && state.prey.get(&u.id) == Some(&v.id))
        .map(|o| decode_cell_key(o.target));
    rear(
        u.cell,
        v.cell,
        victim_facing(sim, v)?,
        radius,
        old,
        |at| reach_at(sim, reach.zone(), at) == Some(reach),
        |at| {
            terrain
                .cell(at.0, at.1)
                .is_none_or(|c| c.land_type == LandType::Tiberium.as_index())
        },
    )
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;
    #[test]
    fn choose_an_open_rear_lane_instead_of_crossing_ore() {
        let goal = (24, 24);
        assert!(lead(10).pow(2) >= distance_sq((68, 48), (67, 51)));
        assert!(lead(10).pow(2) >= distance_sq((103, 82), (104, 84)));
        assert!(lead(10) > lead(1));
        for dir in [(1, 0), (0, -1), (-1, -1), (1, 1)] {
            let at = rear((8, 24), goal, dir, 7, None, |_| true, |_| false).unwrap();
            assert!(behind(at, goal, dir));
        }
        let ore = |c: Cell| c.0 < 23 && c.0 > 16 && c.1 == 24;
        let at = rear((6, 24), goal, (1, 0), 7, Some((17, 24)), |_| true, ore).unwrap();
        assert!(at.0 < 24 && at.1 != 24 && !ore(at));
        assert_eq!(
            rear((6, 24), goal, (1, 0), 7, None, |_| false, |_| false),
            None
        );
        assert_eq!(
            rear((6, 24), goal, (1, 0), 7, None, |_| true, |_| true),
            None
        );
    }
    #[test]
    fn an_armed_miner_gets_a_rear_approach_and_one_continuous_attack() {
        use super::super::tests::{engineer_at, huts_view};
        use crate::map::entities::EntityCategory;
        use crate::sim::combat::Health;
        use crate::sim::game_entity::GameEntity;
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let ps = Profiles::new(sim.interner(), rules);
        let key = |n| sim.interner().get(n).unwrap();
        let owner = key("Americans");
        let id = key("DRON");
        let target = key("HARV");
        let own = ps.get(id).unwrap();
        let miner = ps.get(target).unwrap();
        let mut other = rules.object("HARV").unwrap().clone();
        other.id = "ARMORED_COLLECTOR".into();
        assert!(armed_miner(&Profile::of(&other, rules), own));
        assert!(!armed_miner(ps.get(key("CMIN")).unwrap(), own));
        let mut unarmed = miner.clone();
        unarmed.vs_ground.fill(0);
        unarmed.vs_plain.fill(0);
        unarmed.crusher = false;
        assert!(!armed_miner(&unarmed, own));

        let prey = Seen {
            id: 9998,
            type_id: target,
            kind: Kind::Harvester,
            owner,
            hp: miner.hp,
            cell: (48, 46),
            invulnerable: false,
            on_bridge: false,
            cargo: vec![],
        };
        let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
            prey.id,
            48,
            46,
            0,
            64,
            owner,
            Health::new(prey.hp),
            target,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.entities_mut_for_test().insert_pair((entity, hot));
        assert!(valid_parasite_victim(&sim, rules, &prey));
        let u = Own {
            type_id: id,
            kind: Kind::Vehicle,
            hp: own.hp,
            ..engineer_at(9999, (21, 33))
        };
        let mut v = huts_view(1000, vec![u], vec![]);
        v.map_size = (96, 96);
        v.seen = vec![prey.clone()];
        let mut memory = Memory::default();
        v.remember(&mut memory);
        let grid = Dangers::new(&v, &memory, &ps, &[]);
        let tuning = BrainTuning {
            next_gen: true,
            group_forces: true,
            ..Default::default()
        };
        let mut state = ArmyState::default();
        let step = |view: &View, state: &mut ArmyState| {
            let mut orders = Orders::new(view.owner, 0, view.frame);
            hunt_with_drones(
                &sim,
                rules,
                view,
                &memory,
                &ps,
                &tuning,
                Some(&grid),
                state,
                &mut orders,
                &[&view.own[0]],
                &mut Vec::new(),
            );
            orders.groups().len()
        };
        assert_eq!(step(&v, &mut state), 1);
        assert_eq!(state.prey[&9999], prey.id);
        assert_eq!(state.orders[&9999].kind, MOVE);
        let at = decode_cell_key(state.orders[&9999].target);
        assert!(behind(at, prey.cell, (1, 0)), "{at:?}");
        // The drone has not reached its waypoint when the attack starts.
        v.own[0].cell = (at.0 - 3, at.1 - 1);
        v.own[0].mission = Some(MissionType::Move);
        v.frame += 30;
        assert_eq!(step(&v, &mut state), 1);
        assert_eq!(state.orders[&9999].kind, ATTACK);
        assert_eq!(state.orders[&9999].target, prey.id);
        v.own[0].mission = Some(MissionType::Attack);
        v.frame += 30;
        assert_eq!(step(&v, &mut state), 0);
        v.seen[0].invulnerable = true;
        v.frame += 30;
        assert_eq!(step(&v, &mut state), 0);
        assert!(state.prey.is_empty());
    }
    #[test]
    fn a_running_drone_infects_a_guarding_miner_in_the_arena() {
        use super::super::tests::{engineer_at, huts_view};
        use crate::sim::arena_fixture::{discover, rival_arena_with_size};
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let r = &retail.rules;
        let mut sim = rival_arena_with_size(r, 7, 96);
        sim.intern_rule_type_ids(r);
        sim.resolve_type_handles(r);
        sim.set_input_delay_ticks(0);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        let a = sim.spawn_object("DRON", "Russians", 25, 49, 0, r).unwrap();
        let b = sim.spawn_object("HARV", "Americans", 48, 36, 0, r).unwrap();
        discover(&mut sim, a);
        discover(&mut sim, b);
        let ps = Profiles::new(sim.interner(), r);
        let key = |n| sim.interner().get(n).unwrap();
        let mut v = huts_view(
            1000,
            vec![Own {
                type_id: key("DRON"),
                kind: Kind::Vehicle,
                hp: 100,
                ..engineer_at(a, (25, 49))
            }],
            vec![],
        );
        v.owner = key("Russians");
        v.map_size = (96, 96);
        v.seen = vec![Seen {
            id: b,
            type_id: key("HARV"),
            kind: Kind::Harvester,
            owner: key("Americans"),
            hp: 1000,
            cell: (48, 36),
            invulnerable: false,
            on_bridge: false,
            cargo: vec![],
        }];
        let mut memory = Memory::default();
        let mut state = ArmyState::default();
        let tuning = BrainTuning {
            next_gen: true,
            group_forces: true,
            ..Default::default()
        };
        let mut actions = Vec::new();
        for tick in 0..1000 {
            let Some(victim) = sim.entities().get(b) else {
                break;
            };
            if sim.entities().parasite(b).eater() == Some(a) {
                assert!(
                    actions
                        .iter()
                        .any(|(_, _, _, c)| matches!(c, Command::Attack { .. }))
                );
                return;
            }
            if tick % 30 == 0 {
                let Some(drone) = sim.entities().get(a) else {
                    break;
                };
                let from = (drone.position.rx(), drone.position.ry());
                v.own[0].cell = from;
                v.own[0].hp = sim.entities().health(a).unwrap().current();
                v.own[0].mission = sim.entities().mission(a).and_then(|m| m.current().known());
                v.seen[0].cell = (victim.position.rx(), victim.position.ry());
                v.frame = 1000 + tick;
                v.remember(&mut memory);
                let grid = Dangers::new(&v, &memory, &ps, &[]);
                let mut orders = Orders::new(v.owner, 0, v.frame);
                hunt_with_drones(
                    &sim,
                    r,
                    &v,
                    &memory,
                    &ps,
                    &tuning,
                    Some(&grid),
                    &mut state,
                    &mut orders,
                    &[&v.own[0]],
                    &mut Vec::new(),
                );
                for cmd in orders.groups().iter().flatten() {
                    actions.push((tick, from, v.seen[0].cell, cmd.payload.clone()));
                    assert!(sim.apply_command("Russians", &cmd.payload, Some(r)));
                }
            }
            sim.advance_tick(&[], Some(r), None, None, 33);
        }
        panic!("Approach did not connect {actions:?}");
    }
}
