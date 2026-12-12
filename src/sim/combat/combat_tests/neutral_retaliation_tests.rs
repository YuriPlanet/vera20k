use super::*;
use crate::map::rmg::{emit, phases::urban_areas::UrbanObject};
use crate::rules::retail_ini_fixture::{
    retail_battle_rules, retail_battle_rules_for_map_with_patch,
};
use crate::sim::command::Command;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::{FrameEffects, SimFrameOutput, Simulation, TickLane};

fn skirmish(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 5621);
    let player = sim.intern("Americans");
    let neutral = sim.intern("Neutral");
    let mut civilians = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    civilians.resolve_multiplay_passive(rules, Some("Neutral"));
    assert!(civilians.multiplay_passive());
    sim.register_house(civilians);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    *sim.fog_mut_for_test() = FogState::new(32, 32);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.batch_path_searches();
    sim.batch_target_scans();
    sim.sleep_idle_objects_in_match();
    // Keep both players in the match while their units fight.
    sim.spawn_object("GAPOWR", "Americans", 8, 8, 0, rules)
        .unwrap();
    sim.spawn_object("NAPOWR", "Russians", 26, 26, 0, rules)
        .unwrap();
    sim.fog_mut_for_test().reveal_all_for_owner(player);
    sim
}

fn step(sim: &mut Simulation, rules: &RuleSet) -> SimFrameOutput {
    let frame = sim
        .advance_app_frame(
            &[],
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert!(frame.tick.frame_committed);
    frame
}

fn health(sim: &Simulation, id: u64) -> i32 {
    sim.entities()
        .get(id)
        .map_or(0, |unit| unit.health.current())
}

#[test]
fn a_neutral_map_guard_draws_return_fire_on_guard_and_attack_move() {
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let rules = &battle.rules;
    let destination = (16, 29);
    for order in [
        MissionType::Guard,
        MissionType::AttackMove,
        MissionType::Move,
    ] {
        let mut sim = skirmish(rules);
        let defender = sim
            .spawn_object("MTNK", "Americans", 16, 16, 0, rules)
            .unwrap();
        let mut map = emit::empty_map_file(&Default::default(), 32, 32);
        emit::populate_urban(
            &mut map,
            &[UrbanObject {
                name: "HTNK".into(),
                category: EntityCategory::Unit,
                cell: (19, 16),
                facing: 128,
                derelict: false,
            }],
        );
        // A wounded Rhino lets the Grizzly finish the engagement and resume its order.
        map.entities[0].health = 64;
        assert_eq!(sim.spawn_from_map(&map.entities, Some(rules)), 1);
        let neutral = sim.intern("Neutral");
        let guard = sim
            .entities()
            .values()
            .find(|unit| unit.owner() == neutral)
            .unwrap()
            .stable_id();
        set_mission(
            sim.substrate.entities.get_mut(guard).unwrap(),
            MissionType::Sleep,
            MissionId::NONE,
        );
        let start = health(&sim, guard);
        for _ in 0..120 {
            assert!(
                !step(&mut sim, rules)
                    .fire_events
                    .iter()
                    .any(|shot| shot.attacker_id == defender)
            );
        }
        assert_eq!(health(&sim, guard), start, "peaceful neutral within range");
        let route = match order {
            MissionType::AttackMove => Some(Command::AttackMove {
                entity_id: defender,
                target: None,
                destination: Some(TargetKind::Cell(destination.0, destination.1)),
            }),
            MissionType::Move => Some(Command::Move {
                entity_id: defender,
                target_rx: destination.0,
                target_ry: destination.1,
            }),
            _ => None,
        };
        if let Some(route) = route {
            assert!(sim.apply_command("Americans", &route, Some(rules)));
        }
        let defender_start = health(&sim, defender);
        let neutral_order = if order == MissionType::Guard {
            // Guard the post. The Rhino must select the player's tank itself.
            Command::Guard {
                entity_id: guard,
                target: Some(TargetKind::Cell(19, 16)),
            }
        } else {
            // Time the hit to the moving tank before it reaches its destination.
            Command::Attack {
                attacker_id: guard,
                target_id: defender,
            }
        };
        assert!(sim.apply_command("Neutral", &neutral_order, Some(rules)));
        let mut fired_back = false;
        let mut arrived = false;
        for _ in 0..600 {
            let frame = step(&mut sim, rules);
            if frame.fire_events.iter().any(|shot| {
                shot.attacker_id == defender && shot.target == TargetKind::Entity(guard)
            }) {
                assert!(
                    health(&sim, defender) < defender_start,
                    "a neutral must hit first"
                );
                fired_back = true;
            }
            arrived = sim
                .entities()
                .get(defender)
                .is_some_and(|unit| (unit.position.rx(), unit.position.ry()) == destination);
            if arrived || (order == MissionType::Guard && fired_back && health(&sim, guard) < start)
            {
                break;
            }
        }
        assert!(
            health(&sim, defender) < defender_start,
            "the Rhino must land a shot on {order:?}"
        );
        assert_eq!(fired_back, order != MissionType::Move, "{order:?}");
        assert_eq!(
            health(&sim, guard) < start,
            fired_back,
            "return damage on {order:?}"
        );
        if order != MissionType::Guard {
            assert!(arrived, "the Grizzly must finish its {order:?} order");
        }
    }
}

#[test]
fn infantry_returns_fire_on_a_slave_freed_to_neutral() {
    // One slave keeps the return shot and its damage attributable to the same attacker.
    let patch = IniFile::from_str("[YAREFN]\nSlavesNumber=1\n");
    let Some(battle) = retail_battle_rules_for_map_with_patch("Hills.mmx", &patch) else {
        return;
    };
    let rules = &battle.rules;
    let mut sim = skirmish(rules);
    let miner = sim
        .spawn_object("YAREFN", "Russians", 16, 16, 0, rules)
        .unwrap();
    sim.deploy_slaves(
        miner,
        rules,
        Some(rules.overlay_registry()),
        &mut FrameEffects::default(),
    );
    let slave = sim
        .entities()
        .values_with_status()
        .find(|(unit, status)| unit.seldom.slave.owner() == Some(miner) && !status.in_limbo())
        .expect("a slave outside its miner")
        .0
        .stable_id();
    // Superweapon damage carries a house but has no attacking unit for the slave to join.
    let blast = EntityDamageEvent::direct_receiver(
        miner,
        100_000,
        0,
        RAD_NO_ATTACKER,
        sim.session().current_house(),
        sim.intern("NUKE"),
        ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(
        rules,
        Some(rules.overlay_registry()),
        &[blast],
        &mut FrameEffects::default(),
    );
    let freed = sim.entities().get(slave).unwrap();
    assert_eq!(sim.interner().resolve(freed.owner()), "Neutral");
    assert_eq!(freed.seldom.slave.owner(), None);
    let (x, y) = (freed.position.rx(), freed.position.ry());
    let defender = [(x + 1, y), (x, y + 1), (x - 1, y), (x, y - 1)]
        .into_iter()
        .find_map(|(x, y)| sim.spawn_object("E2", "Americans", x, y, 0, rules))
        .expect("a Conscript within shovel range");
    let slave_start = health(&sim, slave);
    let defender_start = health(&sim, defender);
    let mut fired_back = false;
    for _ in 0..240 {
        let frame = step(&mut sim, rules);
        if frame
            .fire_events
            .iter()
            .any(|shot| shot.attacker_id == defender && shot.target == TargetKind::Entity(slave))
        {
            assert!(
                health(&sim, defender) < defender_start,
                "the freed slave must hit before the Conscript fires"
            );
            fired_back = true;
        }
        if fired_back && health(&sim, slave) < slave_start {
            break;
        }
    }
    assert!(
        health(&sim, defender) < defender_start,
        "the freed slave must land a shovel hit"
    );
    assert!(
        fired_back && health(&sim, slave) < slave_start,
        "the Conscript must damage the freed slave"
    );
}
