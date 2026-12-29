//! A Yuri slave refinery's harvest cycle through the production frame
//! (`advance_tick`) on the oracle replay's scene
//! (`slave_manager_oracle_tests::row_scene`): the manager leaving state 0,
//! DeploySlaves, the slaves walking to ore, digging one level per
//! `HarvestRate`, carrying the load home, paying it and going back out. The
//! per-step behaviour is pinned row by row against gamemd in
//! `slave_manager_oracle_tests`; these pin how the steps compose over frames.

use super::harvest_field_oracle_tests::registry;
use super::slave_manager_oracle_tests::{SlaveScene, row_scene, row_scene_edited};
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::{FootPathQueue, NavTargetRef};
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::mission::MissionType;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::slave_manager::{ManagerState, SlaveState};
use crate::sim::world::SimSoundEvent;
use crate::sim::world::command_schedule::queue_command;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::rally_cell_input::factory_rally_cell_input;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::world_commands::can_issue_local_command;
use crate::sim::world::world_commands::takes_rally_point;
use crate::util::direction::DIRECTION_DELTAS;

fn frame(s: &mut SlaveScene) {
    let grid = path_grid_snapshot(&s.scene.sim.map.path_grid);
    let commands = take_due_commands(&s.scene.sim.session, &mut s.scene.sim.pending_commands);
    s.scene.sim.advance_tick(
        &commands,
        Some(&s.scene.rules),
        grid.as_deref(),
        Some(registry()),
        67,
    );
}

/// A built refinery (manager state 0) holding `count` slaves inside, with a
/// density-5 ore patch east of it and no growth.
fn refinery_with_slaves(count: usize) -> SlaveScene {
    let slaves: Vec<_> = (0..count)
        .map(|_| serde_json::json!({"state": 0, "cell": [13, 13], "limbo": true}))
        .collect();
    let mut s = row_scene(&serde_json::json!({
        "name": "cycle",
        "manager_state": 0,
        "nodes": slaves,
        "ore": [
            [17, 13, 0, 0, 5], [18, 13, 0, 0, 5], [17, 14, 0, 0, 5],
            [18, 14, 0, 0, 5], [17, 12, 0, 0, 5], [18, 12, 0, 0, 5],
        ],
    }));
    s.scene.sim.ore_growth_config = OreGrowthConfig::disabled();
    s
}

fn node_states(s: &SlaveScene) -> Vec<SlaveState> {
    s.scene
        .sim
        .substrate.slave_managers.get(s.master)
        .unwrap()
        .nodes()
        .iter()
        .map(|node| node.state())
        .collect()
}

fn manager_state(s: &SlaveScene) -> ManagerState {
    s.scene
        .sim
        .substrate.slave_managers.get(s.master)
        .unwrap()
        .state()
}

/// Event IDLE's Unit gate (`0x004C7655..0x004C765F`) stands before the slave
/// reset (`0x004C769C..0x004C76AC`): Stop on a selected slave refinery
/// leaves its manager and its working slaves alone.
#[test]
fn stop_on_a_slave_refinery_leaves_its_slaves_working() {
    let mut s = refinery_with_slaves(3);
    for _ in 0..21 {
        frame(&mut s);
    }
    let nodes = node_states(&s);
    assert_eq!(nodes, vec![SlaveState::Scanning; 3]);
    let stop = Command::Stop {
        entity_id: s.master,
    };
    assert!(
        s.scene
            .sim
            .apply_command("Americans", &stop, Some(&s.scene.rules))
    );
    assert_eq!(manager_state(&s), ManagerState::Working);
    assert_eq!(node_states(&s), nodes);
}

fn manager_state_of(s: &SlaveScene, holder: u64) -> ManagerState {
    s.scene
        .sim
        .substrate.slave_managers.get(holder)
        .unwrap()
        .state()
}

/// Hits on `target` from `attacker` through the receiver until it dies
/// (`MaxDamage` caps each one).
fn kill(s: &mut SlaveScene, target: u64, attacker: Option<u64>) {
    let warhead = s.scene.sim.interner.intern("KILLWH");
    let house = attacker
        .and_then(|id| s.scene.sim.substrate.entities.get(id))
        .map(|entity| entity.owner());
    for _ in 0..10 {
        if !s
            .scene
            .sim
            .substrate
            .entities
            .health(target)
            .is_some_and(|health| health.current() > 0)
        {
            return;
        }
        let hit = EntityDamageEvent::direct_receiver(
            target,
            100_000,
            0,
            attacker.unwrap_or(RAD_NO_ATTACKER),
            house,
            warhead,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        s.scene.sim.commit_noncombat_aoe_hits(
            &s.scene.rules,
            Some(registry()),
            &[hit],
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    panic!("{target} survived ten hits");
}

/// The death arm frees the refinery's slaves (`0x006B0AE0`): the two outside
/// pass to the killer's house, reset to Guard and cheer, and `SlavesFreeSound`
/// plays at the first; the one reloading inside dies with the refinery. An
/// order the new owner gives meanwhile walks the slave off at once, and its
/// mission commences at the first cell the slave reaches or when the cheer
/// has played, whichever comes first.
#[test]
fn a_destroyed_refinery_frees_its_slaves_to_the_killer() {
    freed_slaves_obey_the_killer(true, (18, 17));
}

/// A step due south is done before the cheer is, whichever routing plans it:
/// reaching that cell commences the queued Move while the slave still cheers.
#[test]
fn a_freed_slave_reaching_a_cell_commences_its_move_while_cheering() {
    for corridor in [true, false] {
        let walk = freed_slaves_obey_the_killer(corridor, (16, 17));
        assert!(
            walk.reached_a_cell,
            "corridor {corridor}: route {:?}",
            walk.route.directions()
        );
    }
}

/// Original routing (`AStarCorridor=no`) walks the same order as the original
/// game does, its diagonal steps first: all eight steps cost alike but for a
/// tie-break of thousandths, so the search goes by the straight-line distance
/// left, and a diagonal step leaves less of it than a step south. That step
/// outlasts the cheer, so the Move waits for the cheer's end.
#[test]
fn a_freed_slave_on_the_original_route_commences_its_move_after_the_cheer() {
    let walk = freed_slaves_obey_the_killer(false, (18, 17));
    assert_eq!(
        walk.route.directions(),
        [3, 3, 4],
        "south-east twice, then south"
    );
    assert_eq!(walk.route.cursor(), 0, "the first step outlasts the cheer");
}

/// What the ordered slave's walk showed while the cheer played.
struct CheerWalk {
    /// Its route as the cheer ended, one direction per step.
    route: FootPathQueue,
    /// Whether it had reached a cell on a frame it still cheered.
    reached_a_cell: bool,
}

/// Frees the scene's slaves, orders the one at (16,14) to `target` and plays
/// the cheer out, under the default planner (`corridor`) or original routing.
fn freed_slaves_obey_the_killer(corridor: bool, target: (u16, u16)) -> CheerWalk {
    let mut s = row_scene(&serde_json::json!({
        "name": "free",
        "nodes": [
            {"state": 3, "cell": [17, 12], "mission": "harvest"},
            {"state": 1, "cell": [16, 14]},
            {"state": 5, "cell": [13, 13], "limbo": true, "timer": [-5, 25]},
        ],
        "ore": [[17, 12, 0, 0, 5]],
    }));
    s.scene.rules.general.astar_corridor = corridor;
    s.scene.rules.general.slaves_free_sound = Some("SlavesFreed".to_string());
    // The killer's house has only a tank when it receives the slaves. Keep
    // that house in play through their cheer and the queued Move.
    s.scene.sim.session.game_options_mut_for_test().short_game = false;
    let russians = s.scene.sim.interner.intern("Russians");
    s.scene
        .sim
        .houses
        .register(crate::sim::house_state::HouseState::new(
            russians, 1, None, true, 0, 10,
        ));
    let killer = s
        .scene
        .sim
        .spawn_object("MTNK", "Russians", 10, 20, 0, &s.scene.rules)
        .expect("killer");
    s.scene.sim.sound_events.clear_for_test();
    let ordered = s.slaves[&1];
    let move_order = Command::Move {
        entity_id: ordered,
        target_rx: target.0,
        target_ry: target.1,
    };
    assert!(!can_issue_local_command(
        s.scene.sim.playfield_bounds(),
        s.scene.sim.playfield_size_height(),
        &s.scene.sim.substrate.occupancy,
        &s.scene.sim.substrate.entities,
        &s.scene.sim.bombs,
        &s.scene.sim.interner,
        &s.scene.sim.session,
        &s.scene.sim.houses,
        s.scene.sim.map.resolved_terrain.as_ref(),
        s.scene.sim.map.overlay_grid.as_ref(),
        &move_order,
        &s.scene.rules
    ));
    let master = s.master;
    kill(&mut s, master, Some(killer));
    assert!(can_issue_local_command(
        s.scene.sim.playfield_bounds(),
        s.scene.sim.playfield_size_height(),
        &s.scene.sim.substrate.occupancy,
        &s.scene.sim.substrate.entities,
        &s.scene.sim.bombs,
        &s.scene.sim.interner,
        &s.scene.sim.session,
        &s.scene.sim.houses,
        s.scene.sim.map.resolved_terrain.as_ref(),
        s.scene.sim.map.overlay_grid.as_ref(),
        &move_order,
        &s.scene.rules
    ));

    let sim = &s.scene.sim;
    assert!(
        sim.substrate.slave_managers.get(s.master)
            .is_none()
    );
    for index in [0, 1] {
        let (slave, slave_hot) = sim.substrate.entities.get_with_hot(s.slaves[&index]).unwrap();
        assert_eq!(slave.owner(), russians, "slave {index} joins the killer");
        assert_eq!(slave.seldom.slave.owner(), None);
        assert_eq!(
            slave_hot.mission().current().known(),
            Some(MissionType::Guard)
        );
        assert_eq!(
            slave.mission_leaf.as_infantry().unwrap().doing(),
            32,
            "it cheers"
        );
    }
    assert!(
        !sim.substrate
            .entities
            .status(s.slaves[&2])
            .unwrap()
            .is_object_alive(),
        "the slave inside dies with it"
    );
    // The first freed is the last node's live slave: node 1.
    let freed = sim.substrate.entities.get(s.slaves[&1]).unwrap();
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::VocAt { sound_id, rx, ry, .. }
            if sound_id.name_in(&s.scene.rules) == "SlavesFreed" && (*rx, *ry) == (freed.position.rx(), freed.position.ry())
    )));

    // The Cheer cannot be interrupted: a Move order given during it walks the
    // slave off at once, but its mission waits in the queue. Two things end
    // the wait. Reaching a cell commences whatever is queued, cheering or
    // not. And the Cheer's end forces Ready on a standing slave or Walk on a
    // moving one, either of which lets the queued Move commence. Which comes
    // first is the route's doing: a step due south is done before the cheer
    // is, a diagonal one outlasts it.
    let tick = s.scene.sim.session.tick();
    queue_command(
        &s.scene.sim.session,
        &mut s.scene.sim.pending_commands,
        &s.scene.sim.local_commands,
        &s.scene.sim.dispatch_reserved_slots,
        &mut s.scene.sim.frame_command_admissions,
        s.scene.sim.replaying_recorded_commands,
        CommandEnvelope::new(russians, tick + 1, move_order),
    );
    let doing = |s: &SlaveScene, id: u64| {
        s.scene
            .sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .mission_leaf
            .as_infantry()
            .unwrap()
            .doing()
    };
    let mission = |s: &SlaveScene, id: u64| {
        s.scene
            .sim
            .substrate
            .entities
            .mission(id)
            .unwrap()
            .current()
            .known()
    };
    // A walk uses up one word of its route for each cell it reaches.
    let route = |s: &SlaveScene| {
        s.scene
            .sim
            .substrate
            .entities
            .get(ordered)
            .unwrap()
            .navigation
            .path_replay()
            .clone()
    };
    let cell = |s: &SlaveScene| {
        let position = &s
            .scene
            .sim
            .substrate
            .entities
            .get(ordered)
            .unwrap()
            .position;
        (i32::from(position.rx()), i32::from(position.ry()))
    };
    let start = cell(&s);
    let mut cheered = 0;
    let mut reached_a_cell = false;
    while doing(&s, s.slaves[&0]) == 32 {
        assert!(cheered < 60, "the cheer ends");
        assert_eq!(
            doing(&s, ordered),
            32,
            "the ordered slave cheers on: frame {cheered}"
        );
        if !reached_a_cell && route(&s).cursor() > 0 {
            reached_a_cell = true;
            let (dx, dy) = DIRECTION_DELTAS[usize::from(route(&s).directions()[0])];
            assert_eq!(
                cell(&s),
                (start.0 + dx, start.1 + dy),
                "it stands where its first step leads: frame {cheered}"
            );
        }
        assert_eq!(
            mission(&s, ordered),
            Some(if reached_a_cell {
                MissionType::Move
            } else {
                MissionType::Guard
            }),
            "the Move waits for the first cell or the cheer's end: frame {cheered}"
        );
        frame(&mut s);
        cheered += 1;
    }
    let walk = CheerWalk {
        route: route(&s),
        reached_a_cell,
    };
    assert!(cheered >= 20, "the cheer plays its 8 frames: {cheered}");
    assert_eq!(
        doing(&s, s.slaves[&0]),
        0,
        "a standing slave returns to Ready"
    );
    // Native520D38/520D71..79 forces Walk3 after a moving Cheer completes;
    // original jumpjet_infantry_actions row522 pins that common default arm.
    // This cycle exercises the production SLAV consumer, not native FreeSlaves.
    assert_eq!(doing(&s, ordered), 3, "a moving slave resumes Walk");
    for _ in 0..3 {
        frame(&mut s);
    }
    assert_eq!(
        mission(&s, ordered),
        Some(MissionType::Move),
        "the queued Move commences"
    );
    walk
}

/// Deploying a Slave Miner (`UnitClass::Deploy`, `deploy_mcv`) and undeploying
/// its refinery (`undeploy_building` to its conversion in
/// `visit_building_down`) each hand the manager over (SetOwner `0x006AF580`):
/// the slaves keep their nodes and follow it, and the manager the new
/// object's constructor built frees its own fresh slaves (UnInit in limbo).
/// Each constructor draws its TechnoClass word and one per slave it builds.
#[test]
fn deploy_and_undeploy_hand_the_slave_manager_over() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::rng::SimRng;
    use crate::sim::world::Simulation;
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[InfantryTypes]\n1=SLAV\n[VehicleTypes]\n1=SMIN\n[BuildingTypes]\n1=YAREFN\n\
         [SLAV]\nStrength=125\nSpeed=3\nSlaved=yes\nStorage=4\nHarvestRate=150\n\
         [SMIN]\nStrength=2000\nSpeed=3\nEnslaves=SLAV\nSlavesNumber=5\nDeploysInto=YAREFN\n\
         ResourceGatherer=yes\nResourceDestination=yes\n\
         [YAREFN]\nStrength=2000\nEnslaves=SLAV\nSlavesNumber=5\nUndeploysInto=SMIN\n\
         DeployFacing=0\n[Clear]\nBuildable=yes\n",
        ),
        &IniFile::from_str("[YAREFN]\nFoundation=3x3\n"),
    )
    .expect("slave miner rules");
    // A Buildup SHP, without which the refinery cannot undeploy
    // (`Sell_Back @ 0x00447110`).
    let mut rules = rules;
    rules.set_buildup_control_for_test("YAREFN", [0, 17, 3]);
    let seed = 0x51A7_E001;
    let mut sim = Simulation::with_seed(seed);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let mut expected = SimRng::new(seed);
    let constructed = |sim: &Simulation, expected: &mut SimRng| {
        for _ in 0..6 {
            let _ = expected.next_u32();
        }
        assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    };
    let pool = |sim: &Simulation, master: u64| -> Vec<u64> {
        sim.substrate.slave_managers.get(master)
            .unwrap()
            .slaves()
            .collect()
    };
    let alive = |sim: &Simulation, id: u64| {
        sim.substrate
            .entities
            .status(id)
            .unwrap()
            .is_object_alive()
    };
    let smin = sim
        .spawn_object_at_height("SMIN", "YuriCountry", 10, 10, 0, 0, &rules)
        .expect("spawn SMIN");
    constructed(&sim, &mut expected);
    let slaves = pool(&sim, smin);
    assert_eq!(slaves, vec![2, 3, 4, 5, 6]);

    assert!(
        sim.deploy_mcv(
            smin,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ),
        "deploy to YAREFN"
    );
    let yarefn = sim
        .substrate
        .entities
        .values()
        .find(|entity| sim.interner.resolve(entity.type_ref()) == "YAREFN")
        .expect("deployed YAREFN")
        .stable_id();
    constructed(&sim, &mut expected);
    assert_eq!(pool(&sim, yarefn), slaves);
    // 0x006B0D10: the idle manager moves to 4 on the way.
    let state = sim
        .substrate.slave_managers.get(yarefn)
        .unwrap()
        .state();
    assert_eq!(state, ManagerState::Deployed);
    assert!(
        sim.substrate.slave_managers.get(smin)
            .is_none()
    );
    assert!(
        (8..=12).all(|fresh| !alive(&sim, fresh)),
        "the refinery's fresh slaves freed"
    );
    for &slave in &slaves {
        assert_eq!(
            sim.substrate
                .entities
                .get(slave)
                .unwrap()
                .seldom
                .slave
                .owner(),
            Some(yarefn)
        );
    }

    // Built up (`building_up` done), as `undeploy_building` requires, and
    // elite: the unit takes the refinery's VeterancyClass (`0x0044A058`).
    sim.substrate
        .entities
        .finish_building_construction_for_test(yarefn);
    sim.substrate
        .entities
        .get_mut(yarefn)
        .unwrap()
        .veterancy
        .set_elite();
    assert!(
        sim.undeploy_building(
            yarefn,
            false,
            &rules,
            Some(registry()),
            &mut crate::sim::world::FrameEffects::default()
        ),
        "undeploy to SMIN"
    );
    let (refinery_entity, mission) = sim.substrate.entities.get_mut_with_mission(yarefn).unwrap();
    refinery_entity.finish_pack_up_for_test(mission);
    sim.visit_building_down(
        yarefn,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        std::mem::take(&mut sim.mission_spawned_entities),
        "converted"
    );
    constructed(&sim, &mut expected);
    let back = 13;
    assert_eq!(
        sim.interner
            .resolve(sim.substrate.entities.get(back).unwrap().type_ref()),
        "SMIN"
    );
    let unit = sim.substrate.entities.get(back).unwrap();
    let elite = sim.substrate.entities.get(yarefn).unwrap().veterancy.raw();
    assert_eq!((unit.veterancy.raw(), unit.veterancy.rank()), (elite, 200));
    // The rank cache (`+0x13C`) is not copied: the constructor's -1.
    assert_eq!(unit.veterancy.rank_cache(), -1);
    assert_eq!(pool(&sim, back), slaves);
    assert!(
        (14..=18).all(|fresh| !alive(&sim, fresh)),
        "the Slave Miner's fresh slaves freed"
    );
    for slave in slaves {
        assert_eq!(
            sim.substrate
                .entities
                .get(slave)
                .unwrap()
                .seldom
                .slave
                .owner(),
            Some(back)
        );
    }
}

/// Retail `rulesmd.ini` and `artmd.ini` through the production reader
/// (skipped without them): what the relocation reads. `SlaveMinerShortScan`,
/// `SlaveMinerLongScan` and `SlaveMinerScanCorrection` (ReadRange leptons,
/// retail 8, 48 and 3 cells); YAREFN packs up into SMIN, plays
/// `SlaveMinerUndeploy` as it starts, and is 2x2 (no FindDeployCell step).
#[test]
fn retail_rules_feed_the_slave_refinery_relocation() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let general = &rules.general;
    assert_eq!(
        (
            general.slave_miner_short_scan,
            general.slave_miner_long_scan,
            general.slave_miner_scan_correction
        ),
        (8 * 256, 48 * 256, 3 * 256)
    );
    let refinery = rules.object("YAREFN").expect("YAREFN");
    assert_eq!(refinery.undeploys_into.as_deref(), Some("SMIN"));
    assert_eq!(refinery.deploy_sound.as_deref(), Some("SlaveMinerUndeploy"));
    assert_eq!(refinery.foundation.dimensions(), (2, 2));
    let miner = rules.object("SMIN").expect("SMIN");
    assert_eq!(miner.deploys_into.as_deref(), Some("YAREFN"));
}

/// `BuildingClass::Mission_Selling`'s conversion constructs the unit, lists the
/// building's attackers (`0x00449F23..0x00449FDC`), and Limbos the building,
/// whose Detach_All clears their targets (an attacker with more than 10
/// frames left on its passive scan re-arms it with a Scenario draw); after
/// the unit's Unlimbo the listed attackers target it
/// (`0x0044A146..0x0044A167`), so an attacker keeps shooting at the Slave
/// Miner. Draws: the Slave Miner's constructor words, then the re-arm.
#[test]
fn an_attacker_of_a_packing_refinery_takes_the_slave_miner() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::combat::TargetKind;
    use crate::sim::rng::SimRng;
    use crate::sim::world::Simulation;
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[InfantryTypes]\n1=SLAV\n[VehicleTypes]\n1=SMIN\n2=TANK\n[BuildingTypes]\n1=YAREFN\n\
         [SLAV]\nStrength=125\nSpeed=3\nSlaved=yes\nStorage=4\n\
         [SMIN]\nStrength=2000\nSpeed=3\nEnslaves=SLAV\nSlavesNumber=1\nDeploysInto=YAREFN\n\
         [TANK]\nStrength=300\nSpeed=5\n\
         [YAREFN]\nStrength=2000\nEnslaves=SLAV\nSlavesNumber=1\nUndeploysInto=SMIN\n",
        ),
        &IniFile::from_str("[YAREFN]\nFoundation=2x2\n"),
    )
    .expect("rules");
    let mut rules = rules;
    rules.set_buildup_control_for_test("YAREFN", [0, 17, 3]);
    let seed = 0x0A77_AC4E;
    let mut sim = Simulation::with_seed(seed);
    let refinery = sim
        .spawn_object_at_height("YAREFN", "YuriCountry", 10, 10, 0, 0, &rules)
        .expect("YAREFN");
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 16, 10, 0, 0, &rules)
        .expect("TANK");
    let frame = sim.session.binary_frame();
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(refinery)));
    let scan = sim
        .substrate
        .entities
        .passive_scan_mut_for_test(tank)
        .unwrap();
    scan.timer_mut_for_test().arm(frame, 100);
    let scan_timer = scan.timer();
    sim.substrate
        .entities
        .finish_building_construction_for_test(refinery);
    let mut expected = SimRng::new(seed);
    while expected.logical_state() != sim.scenario_rng.logical_state() {
        let _ = expected.next_u32();
    }

    assert!(sim.undeploy_building(
        refinery,
        false,
        &rules,
        Some(registry()),
        &mut crate::sim::world::FrameEffects::default()
    ));
    let (refinery_entity, mission) = sim
        .substrate
        .entities
        .get_mut_with_mission(refinery)
        .unwrap();
    refinery_entity.finish_pack_up_for_test(mission);
    sim.visit_building_down(
        refinery,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        std::mem::take(&mut sim.mission_spawned_entities),
        "converted"
    );
    let miner = sim
        .substrate
        .entities
        .values_with_status()
        .find(|(entity, status)| {
            status.is_object_alive() && sim.interner.resolve(entity.type_ref()) == "SMIN"
        })
        .expect("the Slave Miner")
        .0
        .stable_id();
    assert_eq!(
        sim.substrate.entities.attack_target_of(tank),
        Some(TargetKind::Entity(miner))
    );
    // The Slave Miner's TechnoClass word and its one slave's, then the
    // passive-scan re-arm at the building's Limbo.
    for _ in 0..2 {
        let _ = expected.next_u32();
    }
    let delay = expected.next_range_u32_inclusive(4, 8);
    let mut rearmed = scan_timer;
    rearmed.arm(frame, delay);
    assert_eq!(
        sim.substrate.entities.passive_scan(tank).unwrap().timer(),
        rearmed
    );
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
}

#[test]
fn a_player_cell_order_relocates_a_refinery_with_its_existing_slave_manager() {
    for ore in [false, true] {
        let mut s = row_scene(&serde_json::json!({
            "name": "player_relocate", "human": true, "manager_state": 5,
            "nodes": [{"state": 3, "cell": [17, 13], "mission": "harvest"}],
            // Keep the old site productive: native Working's separate auto
            // relocation can overwrite an archive when the old field is empty.
            "ore": if ore { serde_json::json!([[17,13,0,0,5],[24,13,0,0,5]]) }
                else { serde_json::json!([[17,13,0,0,5]]) },
        }));
        s.scene.sim.ore_growth_config = OreGrowthConfig::disabled();
        s.scene.sim.input_delay_ticks = 0;
        s.scene
            .rules
            .set_buildup_control_for_test("YAREFN", [0, 17, 3]);
        let old = s.master;
        let slave = s.slaves[&0];
        let owner = s.scene.sim.entities().get(old).unwrap().owner();
        assert!(takes_rally_point(
            &s.scene.sim.substrate.entities,
            &s.scene.sim.substrate.spawn_managers,
            &s.scene.sim.interner,
            &s.scene.sim.session,
            &s.scene.sim.houses,
            old,
            "Americans",
            &s.scene.rules
        ));
        let goal = factory_rally_cell_input(
            s.scene.sim.playfield_bounds(),
            s.scene.sim.playfield_size_height(),
            &s.scene.sim.substrate.raw_cell_occupation,
            &s.scene.sim.substrate.entities,
            &s.scene.sim.substrate.voxel_anims,
            &s.scene.sim.interner,
            &s.scene.sim.terrain_objects,
            &s.scene.sim.session,
            &s.scene.sim.houses,
            s.scene.sim.map.zone_grid.as_ref(),
            s.scene.sim.map.resolved_terrain.as_ref(),
            s.scene.sim.map.overlay_grid.as_ref(),
            old,
            (24, 13),
            &s.scene.rules,
        )
        .unwrap()
        .unwrap();
        assert_eq!(goal, (24, 13));
        let execute = s.scene.sim.session.tick() + 1;
        for command in [
            Command::SetRally {
                rx: goal.0,
                ry: goal.1,
                producer_ids: vec![old],
            },
            Command::SellBuilding { entity_id: old },
        ] {
            queue_command(
                &s.scene.sim.session,
                &mut s.scene.sim.pending_commands,
                &s.scene.sim.local_commands,
                &s.scene.sim.dispatch_reserved_slots,
                &mut s.scene.sim.frame_command_admissions,
                s.scene.sim.replaying_recorded_commands,
                CommandEnvelope::new(owner, execute, command),
            );
        }
        frame(&mut s);
        let (actor, actor_hot) = s.scene.sim.entities().get_with_hot(old).unwrap();
        assert!(
            actor.building_down(actor_hot.mission()),
            "player SELL must start immediately"
        );
        if !ore {
            assert_eq!(
                actor.archive_target(),
                Some(crate::sim::combat::TargetKind::Cell(goal.0, goal.1))
            );
        }
        let mut converted = None;
        for _ in 0..800 {
            frame(&mut s);
            if let Some((unit, _)) = s
                .scene
                .sim
                .entities()
                .values_with_status()
                .find(|(entity, status)| {
                    status.is_object_alive()
                        && s
                            .scene
                            .sim
                            .substrate
                            .slave_managers
                            .get(entity.stable_id())
                            .is_some()
                        && entity.category().is_unit()
                })
            {
                converted = Some(unit.stable_id());
                break;
            }
        }
        let converted = converted.expect("SELL must convert through the production frame");
        let sim = &s.scene.sim;
        assert!(!sim.entities().is_object_alive(old));
        let (unit, unit_hot) = sim.entities().get_with_hot(converted).unwrap();
        let destination = unit
            .navigation
            .nav_com()
            .expect("converted unit keeps the archived goal");
        assert_eq!(
            unit_hot.mission().effective().known(),
            Some(MissionType::Move)
        );
        if !ore {
            assert_eq!(destination, NavTargetRef::cell(goal.0, goal.1));
        } else {
            assert_ne!(
                destination,
                NavTargetRef::cell(goal.0, goal.1),
                "FindDeployCell avoids the ore overlay for the new foundation"
            );
            assert!(
                matches!(
                    s.scene
                        .sim
                        .substrate
                        .slave_managers
                        .get(unit.stable_id())
                        .unwrap()
                        .state(),
                    ManagerState::PackingUp | ManagerState::Scanning
                ),
                "the converted Unit may already run the native PackingUp -> Scanning visit"
            );
        }
        assert_eq!(
            s.scene
                .sim
                .substrate
                .slave_managers
                .get(unit.stable_id())
                .unwrap()
                .slaves()
                .collect::<Vec<_>>(),
            [slave]
        );
        assert_eq!(
            sim.entities().get(slave).unwrap().seldom.slave.owner(),
            Some(converted)
        );
    }
}

/// FootClass::Mission_AreaGuard starts an idle Slave Miner's hunt
/// (`0x004D6D69..0x004D6D73`, StartHunt `0x006B0CC0`) on every visit the
/// Unit kick (`0x00744100`) does not take, so a fresh Area Guard (the G key,
/// or an AI team's script 11) sends the miner out at once. The kick alone
/// waits `SlaveMinerKickFrameDelay` (150) after the mission began and, for a
/// human, needs ore within `SlaveMinerShortScan` (8 cells); this ore is 10
/// cells away, inside `SlaveMinerLongScan`.
#[test]
fn area_guard_starts_an_idle_slave_miners_hunt_at_once() {
    for human in [true, false] {
        let mut s = row_scene(&serde_json::json!({
            "name": "area_guard_hunt",
            "owner": "unit",
            "owner_mission": "area_guard",
            "human": human,
            "manager_state": 0,
            "manager_frame_ago": 0,
            "ore": [[25, 15, 0, 0, 5], [25, 16, 0, 0, 5]],
        }));
        assert_eq!(manager_state_of(&s, s.master), ManagerState::Ready);
        let mut states = vec![ManagerState::Ready];
        for _ in 0..30 {
            frame(&mut s);
            let state = manager_state_of(&s, s.master);
            if states.last() != Some(&state) {
                states.push(state);
            }
        }
        // StartHunt (state 1), then state 1 finds the field and drives.
        assert_eq!(
            states,
            [
                ManagerState::Ready,
                ManagerState::Scanning,
                ManagerState::Travelling
            ],
            "human {human}"
        );
        let miner = s.scene.sim.substrate.entities.get(s.master).unwrap();
        assert!(miner.navigation.nav_com().is_some(), "human {human}");
    }
}

/// Phobos P124 (`TemporalClass_Release_SlaveTargetFix`, `0x0071ADE4`):
/// gamemd can crash when a Temporal weapon goes for a `Slaved=yes`
/// infantryman, through a chain release whose link has no target left.
/// VERA's ClearLinkedList skips that link's target and walks on. A Chrono
/// Legionnaire warps a working slave out; in one game it erases it, in the
/// other its master is destroyed mid-warp by the Legionnaire's own house, so
/// the slave being warped passes to that house and is let go. Both play on
/// without a dangling link or a half-warped slave. This shows the game;
/// neither game reaches the target-less link itself, which
/// `temporal::tests::a_chain_release_walks_past_links_whose_target_is_gone`
/// drives.
#[test]
fn a_temporal_attack_on_a_slave_erases_it_or_lets_it_go_when_freed() {
    for free_mid_warp in [false, true] {
        let mut s = row_scene_edited(
            &serde_json::json!({
                "name": "temporal",
                "manager_state": 0,
                "nodes": [
                    {"state": 0, "cell": [13, 13], "limbo": true},
                    {"state": 0, "cell": [13, 13], "limbo": true},
                ],
                "ore": [
                    [17, 13, 0, 0, 5], [18, 13, 0, 0, 5], [17, 14, 0, 0, 5],
                    [18, 14, 0, 0, 5], [17, 12, 0, 0, 5], [18, 12, 0, 0, 5],
                ],
            }),
            |text, _| {
                *text = text.replacen(
                    "[InfantryTypes]\n0=SLAV\n",
                    "[InfantryTypes]\n0=SLAV\n1=CLEG\n",
                    1,
                );
                *text = text.replacen(
                    "[Warheads]\n0=KILLWH\n",
                    "[Warheads]\n0=KILLWH\n1=ChronoBeam\n",
                    1,
                );
                text.push_str(
                    "[CLEG]\nStrength=125\nSpeed=4\nSight=6\n\
                     Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\nPrimary=NeutronRifle\n\
                     [NeutronRifle]\nDamage=40\nROF=120\nRange=5\n\
                     Projectile=InvisibleMedium\nWarhead=ChronoBeam\n\
                     [InvisibleMedium]\nInviso=yes\n\
                     [ChronoBeam]\nTemporal=yes\n\
                     Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,0%\n",
                );
            },
        );
        s.scene.sim.ore_growth_config = OreGrowthConfig::disabled();
        s.scene.sim.session.game_options_mut_for_test().short_game = false;
        let russians = s.scene.sim.interner.intern("Russians");
        s.scene
            .sim
            .houses
            .register(crate::sim::house_state::HouseState::new(
                russians, 1, None, true, 0, 10,
            ));
        for _ in 0..21 {
            frame(&mut s);
        }
        assert_eq!(node_states(&s), vec![SlaveState::Scanning; 2]);
        let slave = s.slaves[&0];
        let at = {
            let (entity, status) = s.scene.sim.substrate.entities.get_with_status(slave).unwrap();
            assert!(!status.in_limbo(), "the slave is out working");
            (entity.position.rx(), entity.position.ry())
        };
        let cleg = (2..6)
            .find_map(|dy| {
                s.scene
                    .sim
                    .spawn_object("CLEG", "Russians", at.0, at.1 + dy, 0, &s.scene.rules)
            })
            .expect("a Legionnaire near the slave");
        let rules = s.scene.rules.clone();
        assert!(s.scene.sim.apply_command(
            "Russians",
            &Command::Attack {
                attacker_id: cleg,
                target_id: slave,
            },
            Some(&rules),
        ));
        let warped = |s: &SlaveScene| {
            s.scene
                .sim
                .substrate
                .entities
                .get(slave)
                .is_some_and(|entity| entity.temporal().chain_head() == Some(cleg))
        };
        let mut warping = false;
        for _ in 0..120 {
            frame(&mut s);
            if warped(&s) {
                warping = true;
                break;
            }
        }
        assert!(warping, "the Legionnaire warps the slave");
        if free_mid_warp {
            let killer = s
                .scene
                .sim
                .spawn_object("MTNK", "Russians", 10, 20, 0, &rules)
                .expect("killer");
            let master = s.master;
            kill(&mut s, master, Some(killer));
            let entity = s.scene.sim.substrate.entities.get(slave).unwrap();
            assert_eq!(entity.owner(), russians, "the slave joins the killer");
            assert_eq!(entity.seldom.slave.owner(), None);
        }
        for _ in 0..600 {
            frame(&mut s);
        }
        let sim = &s.scene.sim;
        let target = sim.substrate.entities.get_with_status(slave);
        let erased = target.is_none_or(|(_, status)| !status.is_object_alive());
        if free_mid_warp {
            // Now the Legionnaire's own house's, the slave is let go, not
            // erased, and holds no warp.
            let (entity, status) = target.expect("the freed slave");
            assert!(!erased, "the freed slave lives");
            assert_eq!(entity.temporal().chain_head(), None);
            assert!(!status.is_warped_out());
        } else {
            assert!(erased, "the warp erases the slave");
            // The manager no longer counts it as one of its slaves.
            assert!(
                !sim.substrate.slave_managers.get(s.master)
                    .unwrap()
                    .slaves()
                    .any(|id| id == slave)
            );
        }
        let (attacker, attacker_status) = sim.substrate.entities.get_with_status(cleg).unwrap();
        assert!(attacker_status.is_object_alive());
        assert!(
            attacker.temporal().references().next().is_none(),
            "free_mid_warp={free_mid_warp}: no link outlives the warp"
        );
    }
}

/// Issue 1: Ore sitting directly beneath a structural high bridge (`0x100`)
/// cannot be targeted as a ground destination because `Move_To` / `Find_Path`
/// always aim for the bridge deck. Slaves must skip structural-bridge ore cells
/// during scans, cross *under* the elevated bridge to the ore beyond, harvest,
/// and return under the bridge to deposit credits.
#[test]
fn slaves_cross_under_elevated_bridge_skipping_under_bridge_ore() {
    use crate::map::bridge_facts::{
        BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION,
    };

    let mut s = row_scene(&serde_json::json!({
        "name": "under_bridge_harvest",
        "manager_state": 0,
        "nodes": [
            {"state": 0, "cell": [13, 13], "limbo": true},
            {"state": 0, "cell": [13, 13], "limbo": true},
        ],
        "ore": [
            // Ore directly under the structural bridge parapet/deck:
            [16, 13, 0, 0, 5], [16, 14, 0, 0, 5],
            [17, 13, 0, 0, 5], [17, 14, 0, 0, 5],
            // Harvestable ore beyond the elevated bridge:
            [19, 13, 0, 0, 5], [19, 14, 0, 0, 5],
        ],
    }));
    s.scene.sim.ore_growth_config = OreGrowthConfig::disabled();

    // Stamp a vertical structural high bridge across x=16..=17 (deck level 4
    // above ground level 0). x=16 has 0x100 without 0x200 (parapet/side lane,
    // just like Bridges Too Far 4's outer edge), and x=17 has 0x100|0x200|0x80.
    {
        let terrain = s.scene.sim.map.resolved_terrain.as_mut().unwrap();
        for y in 8..=20u16 {
            let side = terrain.cell_mut_for_test(16, y).unwrap();
            side.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
            let deck = terrain.cell_mut_for_test(17, y).unwrap();
            deck.bridge_facts.raw_flags =
                BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_TRANSITION | BRIDGE_FLAG_ANCHOR_SELF;
        }
        let grid = s.scene.sim.map.path_grid.as_mut().unwrap();
        let grid_mut = std::sync::Arc::make_mut(grid);
        for y in 8..=20u16 {
            grid_mut.set_cell_for_test(16, y, 0, true, false);
            grid_mut.set_cell_for_test(17, y, 0, true, true);
        }
    }

    let americans = s.scene.sim.interner.get("Americans").unwrap();
    let credits_before = s.scene.sim.houses[&americans].economy().credits();
    let mut crossed_under_bridge = false;
    let mut climbed_onto_bridge = false;

    for _ in 0..800 {
        frame(&mut s);
        let sim = &s.scene.sim;
        for &sid in s.slaves.values() {
            if let Some((slave, status)) = sim.substrate.entities.get_with_status(sid)
                && !status.in_limbo()
            {
                if slave.position.rx() >= 19 {
                    crossed_under_bridge = true;
                }
                if status.on_bridge() {
                    climbed_onto_bridge = true;
                }
            }
        }
    }

    let credits_after = s.scene.sim.houses[&americans].economy().credits();
    assert!(
        crossed_under_bridge,
        "slaves must cross under the elevated bridge to reach the ore beyond"
    );
    assert!(
        !climbed_onto_bridge,
        "slaves must walk under the bridge on ground level, not onto the bridge deck"
    );
    assert!(
        credits_after > credits_before,
        "slaves must harvest beyond the bridge and return under it to deposit (credits {credits_before} -> {credits_after})"
    );
}

/// Issue 1: A slave standing on top of an elevated bridge deck (`on_bridge ==
/// true`) above an ore cell must not start harvesting ore from four levels
/// beneath the bridge deck.
#[test]
fn slave_on_bridge_deck_does_not_harvest_ore_underneath() {
    use crate::map::bridge_facts::{
        BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION,
    };

    let mut s = row_scene(&serde_json::json!({
        "name": "slave_on_bridge_no_dig",
        "manager_state": 5,
        "nodes": [
            {"state": 2, "cell": [16, 13], "mission": "move"},
        ],
        "ore": [
            [16, 13, 0, 0, 5],
            [19, 13, 0, 0, 5],
        ],
    }));
    s.scene.sim.ore_growth_config = OreGrowthConfig::disabled();
    {
        let terrain = s.scene.sim.map.resolved_terrain.as_mut().unwrap();
        let cell = terrain.cell_mut_for_test(16, 13).unwrap();
        cell.bridge_facts.raw_flags =
            BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_TRANSITION | BRIDGE_FLAG_ANCHOR_SELF;
    }
    let slave_id = s.slaves[&0];
    if let Some((slave, status)) = s.scene.sim.substrate.entities.get_mut_with_status(slave_id) {
        status.on_bridge_mut_for_test().store(true);
        slave.position.set_z_for_test(4);
    }

    // Step through slave_manager_ai: state 2 (Moving) must NOT start harvesting
    // while `on_bridge` is true.
    for _ in 0..12 {
        frame(&mut s);
    }
    let state = node_states(&s)[0];
    assert_ne!(
        state,
        SlaveState::Harvesting,
        "a slave on top of a bridge deck must not harvest ore underneath the deck"
    );
    let ore_stage = s
        .scene
        .sim
        .map
        .overlay_grid
        .as_ref()
        .unwrap()
        .cell(16, 13)
        .overlay_data;
    assert_eq!(
        ore_stage, 5,
        "no ore bale may be extracted from beneath the bridge deck while on_bridge is true"
    );
}

/// Build a multi-level scene with an elevated plateau (`level = 4`, `x <= 15`)
/// overlooking a lower valley (`level = 0`, `x >= 16`) that shares the same
/// global `ZoneId` (with a connecting ramp along `y = 20`).
fn cliff_and_valley_scene(input: &serde_json::Value) -> SlaveScene {
    let mut s = row_scene(input);
    s.scene.sim.ore_growth_config = OreGrowthConfig::disabled();
    {
        let terrain = s.scene.sim.map.resolved_terrain.as_mut().unwrap();
        for y in 0..terrain.height() {
            for x in 0..=15u16 {
                let cell = terrain.native_cell_identity((x as i16, y as i16));
                terrain.write_native_cell_level(cell, 4);
            }
        }
        // Connect the plateau and valley with a gentle 1-level-per-cell ramp at y=20..=21.
        // A 1-level step checks the lower cell's slope, so the foot at x=19 (level 0)
        // carries a slope too.
        for y in 20..=21u16 {
            for (x, level) in [(16u16, 3u8), (17, 2), (18, 1), (19, 0)] {
                let cell = terrain.native_cell_identity((x as i16, y as i16));
                terrain.write_native_cell_level(cell, level);
                terrain.cell_mut_for_test(x, y).unwrap().slope_type = 2;
            }
        }
        let grid = s.scene.sim.map.path_grid.as_mut().unwrap();
        let grid_mut = std::sync::Arc::make_mut(grid);
        for y in 0..grid_mut.height() {
            for x in 0..=15u16 {
                grid_mut.set_cell_for_test(x, y, 4, false, false);
            }
        }
        for y in 20..=21u16 {
            for (x, level) in [(16u16, 3u8), (17, 2), (18, 1)] {
                grid_mut.set_cell_for_test(x, y, level, false, false);
            }
        }
    }
    // Keep the owner's Z consistent with the elevated plateau when standing on x <= 15.
    if let Some(owner) = s.scene.sim.substrate.entities.get_mut(s.master)
        && owner.position.rx() <= 15
    {
        owner.position.set_z_for_test(4);
    }
    s
}

/// Issue 2: When searching for a deploy site near valley ore (`level = 0`), a
/// Slave Miner must pick a cell at the ore field's elevation instead of a
/// closer 2D cell atop an elevated crossing/cliff (`level = 4`).
#[test]
fn slave_miner_deploys_at_ore_elevation_instead_of_elevated_crossing() {
    let mut s = cliff_and_valley_scene(&serde_json::json!({
        "name": "cliff_deploy_choice",
        "owner": "unit",
        "manager_state": 1,
        "nodes": [
            {"state": 0, "cell": [15, 15], "limbo": true},
        ],
        // Fill x=16..=18 around y=12..=14 with ore so no 2x2 non-overlay cell
        // fits immediately west of (17, 13) in the valley; the closest 2D clear
        // 2x2 cell is atop the cliff at x=14..=15 (level 4), while clear valley
        // ground lies at x>=19 or y<=10 / y>=15 (level 0).
        "ore": [
            [16, 12, 0, 0, 5], [17, 12, 0, 0, 5], [18, 12, 0, 0, 5],
            [16, 13, 0, 0, 5], [17, 13, 0, 0, 5], [18, 13, 0, 0, 5],
            [16, 14, 0, 0, 5], [17, 14, 0, 0, 5], [18, 14, 0, 0, 5],
        ],
    }));

    // Run ManagerState::Scanning directly via slave_manager_step and inspect
    // the deploy cell chosen by find_deploy_cell.
    s.scene
        .sim
        .slave_manager_step(
            s.master,
            &s.scene.rules,
            Some(registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();

    let owner = s.scene.sim.substrate.entities.get(s.master).unwrap();
    let Some(NavTargetRef::Cell { rx, ry }) = owner.navigation.nav_com() else {
        panic!("expected Slave Miner to receive a deploy destination");
    };
    let terrain = s.scene.sim.map.resolved_terrain.as_ref().unwrap();
    let chosen_level = terrain.cell(rx, ry).unwrap().level;
    assert_eq!(
        chosen_level, 0,
        "Slave Miner chose deploy cell ({rx},{ry}) at level {chosen_level} instead of valley level 0"
    );
    assert!(
        rx >= 16,
        "deploy cell ({rx},{ry}) must be in the valley, not on the elevated crossing"
    );
}

/// Issue 2: A deployed Slave Miner refinery perched on an elevated crossing
/// (`level = 4`) within 2D `SlaveMinerShortScan` of reachable valley ore
/// (`level = 0`) must relocate down to the valley even when `correction +
/// to_spot >= to_own`; an unreachable cliff-locked island must NOT trigger
/// relocation; a `Travelling` Slave Miner that loses its path while still on
/// the elevated plateau must re-scan instead of deploying atop the cliff; and
/// a manual `Unload` deploy order on a `Travelling` Slave Miner must not be
/// intercepted.
#[test]
fn refinery_perched_on_cliff_relocates_and_travelling_miner_does_not_deploy_on_cliff() {
    // 1. Perched refinery at (12, 12) (level 4), reachable valley ore at (17, 13)
    //    (level 0). Set scan_correction = 6 so `correction + to_spot` (6 + 1 = 7)
    //    >= `to_own` (5): only the cliff-elevation branch in
    //    `refinery_should_relocate` triggers relocation.
    let mut s = cliff_and_valley_scene(&serde_json::json!({
        "name": "perched_refinery_relocates",
        "manager_state": 5,
        "slave_ranges": [8, 14, 48, 6],
        "nodes": [
            {"state": 0, "cell": [13, 13], "limbo": true},
        ],
        "ore": [
            [17, 13, 0, 0, 5],
            [17, 14, 0, 0, 5],
        ],
    }));

    let mut packed_up_or_converted = false;
    for _ in 0..20 {
        frame(&mut s);
        if s.scene
            .sim
            .substrate
            .slave_managers
            .get(s.master)
            .is_some_and(|m| m.state() == ManagerState::PackingUp)
            || s.scene
                .sim
                .substrate
                .slave_managers
                .records()
                .any(|(id, _)| {
                    id != s.master
                        && s.scene.sim.substrate.entities.get(id).is_some_and(|e| {
                            e.category().is_unit()
                        })
                })
        {
            packed_up_or_converted = true;
            break;
        }
    }

    assert!(
        packed_up_or_converted,
        "a refinery perched on a cliff above reachable valley ore must pack up to relocate"
    );

    // 2. Travelling Slave Miner that lost its NavCom while still on the plateau
    //    (level 4) with valley ore (level 0) in long-scan range.
    let mut t = cliff_and_valley_scene(&serde_json::json!({
        "name": "travelling_cliff_guard",
        "owner": "unit",
        "manager_state": 2,
        "nodes": [
            {"state": 0, "cell": [15, 15], "limbo": true},
        ],
        "ore": [
            [17, 13, 0, 0, 5],
            [17, 14, 0, 0, 5],
        ],
    }));

    for _ in 0..11 {
        frame(&mut t);
    }

    assert_eq!(
        manager_state(&t),
        ManagerState::Scanning,
        "a Travelling Slave Miner stopped on a cliff must re-scan instead of deploying on the cliff"
    );
    let owner = t.scene.sim.substrate.entities.get(t.master).unwrap();
    assert_eq!(
        owner.category(),
        crate::map::entities::EntityCategory::Unit,
        "Slave Miner must remain mobile on the cliff instead of deploying there"
    );

    // 3. Unreachable cliff-locked valley (separate ZoneId via impassable cliff
    //    wall along x = 16) must NOT trigger cliff relocation.
    // The diagonal field is near enough for the short scan, but far enough
    // for a spot on the wrong side of the wall to win the distance test.
    for (correction, ore_y) in [(6, 13), (3, 19)] {
        let mut u = cliff_and_valley_scene(&serde_json::json!({
            "name": "unreachable_valley_no_relocate",
            "manager_state": 5,
            "slave_ranges": [8, 14, 48, correction],
            "nodes": [
                {"state": 0, "cell": [13, 13], "limbo": true},
            ],
            "ore": [
                [17, ore_y, 0, 0, 5],
            ],
        }));
        {
            let grid = u.scene.sim.map.path_grid.as_mut().unwrap();
            let grid_mut = std::sync::Arc::make_mut(grid);
            for y in 0..grid_mut.height() {
                grid_mut.set_blocked(16, y, true);
            }
            let rebuilt =
                crate::sim::pathfinding::zone_map::ZoneGrid::following_path_grid(grid_mut);
            assert!(
                !rebuilt.can_reach(
                    crate::rules::locomotor_type::MovementZone::Normal,
                    (12, 12),
                    crate::sim::movement::locomotor::MovementLayer::Ground,
                    (17, ore_y),
                    crate::sim::movement::locomotor::MovementLayer::Ground,
                ),
                "the wall must isolate the ore at (17,{ore_y})"
            );
            u.scene.sim.map.zone_grid = Some(rebuilt);
        }
        for _ in 0..15 {
            frame(&mut u);
        }
        assert_eq!(
            u.scene
                .sim
                .substrate
                .slave_managers
                .get(u.master)
                .map(|manager| manager.state()),
            Some(ManagerState::Working),
            "refinery packed up for unreachable ore at (17,{ore_y}) with correction {correction}"
        );
    }

    // 4. Manual deploy (`MissionType::Unload`) on a `Travelling` Slave Miner on
    //    the plateau must NOT be hijacked back to `ManagerState::Scanning`.
    let mut m = cliff_and_valley_scene(&serde_json::json!({
        "name": "manual_unload_not_intercepted",
        "owner": "unit",
        "manager_state": 2,
        "nodes": [
            {"state": 0, "cell": [15, 15], "limbo": true},
        ],
        "ore": [
            [17, 13, 0, 0, 5],
            [17, 14, 0, 0, 5],
        ],
    }));
    let now = m.scene.sim.session.binary_frame();
    m.scene
        .sim
        .substrate
        .mission_assign_exact(
            m.master,
            crate::sim::mission::MissionId::from_known(MissionType::Unload),
            now,
        )
        .unwrap();
    m.scene
        .sim
        .slave_manager_step(
            m.master,
            &m.scene.rules,
            Some(registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert_ne!(
        m.scene
            .sim
            .substrate
            .slave_managers
            .get(m.master)
            .map(crate::sim::slave_manager::SlaveManager::state),
        Some(ManagerState::Scanning),
        "a manual Unload order on a Travelling Slave Miner must not be canceled by the cliff guard"
    );
}

/// The original weighs distance alone, cliffs or not, and a recorded match
/// does so too: the deploy cell nearest the ore (`0x006B03CF`), the
/// arrived miner deploying where it stands (`0x006AFEC0`), the ore within the
/// short scan keeping the refinery (`0x006B0062`), the relocation toward ore
/// behind a wall (`0x006B01A3`) and the slave's nearest ore (`0x006AF73B`).
#[test]
fn a_recorded_slave_miner_weighs_distance_alone_across_cliffs() {
    let scene = |recorded: bool, mut input: serde_json::Value| {
        input["name"] = "recorded_cliff".into();
        let mut s = cliff_and_valley_scene(&input);
        if recorded {
            s.scene.rules.set_recording_for_test(Some(
                crate::rules::recording_rules::RecordingRules::new(
                    crate::rules::cncnet_client::CncnetClient::V9_5_3,
                ),
            ));
        }
        s
    };
    let level = |s: &SlaveScene, nav: Option<NavTargetRef>| {
        let Some(NavTargetRef::Cell { rx, ry }) = nav else {
            panic!("no destination");
        };
        s.scene
            .sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(rx, ry)
            .unwrap()
            .level
    };
    let nav = |s: &SlaveScene, id: u64| {
        s.scene
            .sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .nav_com()
    };
    for recorded in [false, true] {
        let ore: Vec<_> = (11..=17)
            .flat_map(|y| (16..=18).map(move |x| [x, y, 0, 0, 5]))
            .collect();
        let mut s = scene(
            recorded,
            serde_json::json!({
                "owner": "unit", "manager_state": 1, "ore": ore,
                "nodes": [{"state": 0, "cell": [15, 15], "limbo": true}],
            }),
        );
        s.scene
            .sim
            .slave_manager_step(
                s.master,
                &s.scene.rules,
                Some(registry()),
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let destination = nav(&s, s.master);
        assert_eq!(
            level(&s, destination),
            if recorded { 4 } else { 0 },
            "{destination:?}"
        );

        let valley = serde_json::json!([[17, 13, 0, 0, 5], [17, 14, 0, 0, 5]]);
        let mut s = scene(
            recorded,
            serde_json::json!({
                "owner": "unit", "manager_state": 2, "ore": valley,
                "nodes": [{"state": 0, "cell": [15, 15], "limbo": true}],
            }),
        );
        for _ in 0..11 {
            frame(&mut s);
        }
        // A manager that deployed belongs to the refinery now.
        let managers = &s.scene.sim.substrate.slave_managers;
        let rescans = managers
            .get(s.master)
            .is_some_and(|manager| manager.state() == ManagerState::Scanning);
        assert_eq!(rescans, !recorded);

        // The valley's ore lies within the short scan of 8, and its deploy
        // cell would be a shorter trip.
        let mut s = scene(
            recorded,
            serde_json::json!({
                "manager_state": 5, "slave_ranges": [8, 14, 48, 3], "ore": valley,
                "nodes": [{"state": 0, "cell": [13, 13], "limbo": true}],
            }),
        );
        let master = s.master;
        let kept = (0..20).all(|_| {
            frame(&mut s);
            let managers = &s.scene.sim.substrate.slave_managers;
            managers
                .get(master)
                .is_some_and(|manager| manager.state() == ManagerState::Working)
        });
        assert_eq!(kept, recorded);

        // Ore beyond the short scan of 8, behind a wall along x = 16.
        let mut s = scene(
            recorded,
            serde_json::json!({
                "manager_state": 5, "slave_ranges": [8, 8, 48, 3], "ore": [[17, 24, 0, 0, 5]],
                "nodes": [{"state": 0, "cell": [13, 13], "limbo": true}],
            }),
        );
        let grid = std::sync::Arc::make_mut(s.scene.sim.map.path_grid.as_mut().unwrap());
        for y in 0..grid.height() {
            grid.set_blocked(16, y, true);
        }
        let zones = crate::sim::pathfinding::zone_map::ZoneGrid::following_path_grid(grid);
        s.scene.sim.map.zone_grid = Some(zones);
        let master = s.master;
        let left = (0..20).any(|_| {
            frame(&mut s);
            let managers = &s.scene.sim.substrate.slave_managers;
            managers
                .get(master)
                .is_none_or(|manager| manager.state() != ManagerState::Working)
        });
        assert_eq!(left, recorded);

        let mut s = scene(
            recorded,
            serde_json::json!({
                "manager_state": 5, "nodes": [{"state": 1, "cell": [14, 13]}],
                "ore": [[16, 13, 0, 0, 5], [11, 13, 0, 0, 5]],
            }),
        );
        let slave = s.slaves[&0];
        let chosen = (0..12).find_map(|_| {
            frame(&mut s);
            nav(&s, slave)
        });
        let nearest = if recorded { 16 } else { 11 };
        assert_eq!(chosen, Some(NavTargetRef::cell(nearest, 13)));
    }
}

/// Issue 2: On a map with cliffs, a scanning slave on the plateau (`level = 4`)
/// must prefer reachable ore on its own elevation over closer 2D ore down in a
/// cliff-separated valley (`level = 0`).
#[test]
fn slave_scanning_prefers_same_elevation_ore_over_closer_cliff_ore() {
    let mut s = cliff_and_valley_scene(&serde_json::json!({
        "name": "slave_same_elevation_pref",
        "manager_state": 5,
        "nodes": [
            {"state": 1, "cell": [14, 13]},
        ],
        // Valley ore at (16, 13) is only 2 cells away in 2D (level 0), while
        // plateau ore at (11, 13) is 3 cells away on the slave's own level 4.
        "ore": [
            [16, 13, 0, 0, 5],
            [11, 13, 0, 0, 5],
        ],
    }));
    let slave_id = s.slaves[&0];
    if let Some(slave) = s.scene.sim.substrate.entities.get_mut(slave_id) {
        slave.position.set_z_for_test(4);
    }

    let mut chosen = None;
    for _ in 0..12 {
        frame(&mut s);
        if let Some(nav) = s
            .scene
            .sim
            .substrate
            .entities
            .get(slave_id)
            .and_then(|e| e.navigation.nav_com())
        {
            chosen = Some(nav);
            break;
        }
    }

    assert_eq!(
        chosen,
        Some(NavTargetRef::cell(11, 13)),
        "scanning slave on the plateau must target same-elevation ore (11,13) over closer valley ore (16,13)"
    );
}

/// A refinery, or a Slave Miner for `owner` "unit", with two slaves outside
/// and one inside, in a match that also has Russians and a Civilian-side
/// Neutral house, with or without Fix Original Gameplay Bugs.
fn slaves_to_credit(fixed: bool, owner: &str) -> (SlaveScene, [crate::sim::intern::InternedId; 2]) {
    let mut s = row_scene_edited(
        &serde_json::json!({
            "name": "credit",
            "owner": owner,
            "nodes": [
                {"state": 1, "cell": [17, 12]},
                {"state": 1, "cell": [16, 14]},
                {"state": 0, "cell": [13, 13], "limbo": true},
            ],
        }),
        |text, _| {
            text.push_str(
                "[Countries]\n0=Americans\n1=Russians\n2=Neutral\n\
                 [Sides]\nAllied=Americans\nSoviet=Russians\nCivilian=Neutral\n\
                 [Americans]\nSide=Allied\n[Russians]\nSide=Soviet\n[Neutral]\nSide=Civilian\n",
            );
        },
    );
    s.scene.rules.general.fix_original_bugs = fixed;
    s.scene.sim.session.game_options_mut_for_test().short_game = false;
    let houses = [("Russians", 1), ("Neutral", 2)].map(|(name, side)| {
        let house = s.scene.sim.interner.intern(name);
        s.scene
            .sim
            .houses
            .register(crate::sim::house_state::HouseState::new(
                house, side, None, true, 0, 10,
            ));
        house
    });
    (s, houses)
}

/// The frame's deferred destructors, with the scene's own rules.
fn release_dead(s: &mut SlaveScene) {
    s.scene.sim.process_pending_delete_with(
        &s.scene.rules,
        &mut crate::sim::world::FrameEffects::default(),
        1,
        true,
    );
}

fn slave_owners(s: &SlaveScene) -> Vec<crate::sim::intern::InternedId> {
    [0, 1]
        .map(|index| {
            let slave = s
                .scene
                .sim
                .substrate
                .entities
                .get(s.slaves[&index])
                .unwrap();
            assert_eq!(slave.seldom.slave.owner(), None, "slave {index} is free");
            slave.owner()
        })
        .to_vec()
}

/// A Lightning Storm's bolts name the storm's house and no attacker
/// (`0x0053A5BD..0x0053A5D0`). Natively the death arm drops that house
/// (`0x0070205C`) and the slaves of the refinery it destroys turn neutral;
/// with the fix they join the storm's owner.
#[test]
fn a_lightning_storm_frees_a_refinerys_slaves_to_its_owner_with_the_fix() {
    use crate::sim::superweapon::lightning_storm::{LightningStorm, ground_strike};
    for fixed in [false, true] {
        let (mut s, [russians, neutral]) = slaves_to_credit(fixed, "refinery");
        s.scene.rules.general.lightning_damage = 100_000;
        s.scene.rules.general.lightning_warhead = "KILLWH".into();
        s.scene.sim.lightning_storm = LightningStorm::raging_for_test(russians, (12, 12));
        for _ in 0..10 {
            if s.scene.sim.substrate.slave_managers.get(s.master).is_none() {
                break;
            }
            let _ = ground_strike(
                &mut s.scene.sim,
                &s.scene.rules,
                0,
                Some(registry()),
                [12 * 256 + 128, 12 * 256 + 128, 0],
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
        let heir = if fixed { russians } else { neutral };
        assert_eq!(slave_owners(&s), [heir; 2], "fixed {fixed}");
    }
}

/// A Psychic Dominator's strike has no attacker either and names the
/// Lightning Storm's house (`0x0053B150`), so natively the slaves of the
/// refinery it destroys turn neutral whether or not a storm rages. With the
/// fix the strike names the Dominator's owner and they join it, not the owner
/// of a storm raging elsewhere.
#[test]
fn a_dominator_frees_a_refinerys_slaves_to_its_owner_with_the_fix() {
    use crate::sim::superweapon::lightning_storm::LightningStorm;
    use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
    for (fixed, storm) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut s, [russians, neutral]) = slaves_to_credit(fixed, "refinery");
        s.scene.rules.general.dominator_damage = 100_000;
        s.scene.rules.general.dominator_warhead = "KILLWH".into();
        s.scene.rules.general.dominator_capture_range = 0;
        // Off every frame the scene reaches, so the storm drops no bolt.
        s.scene.rules.general.lightning_hit_delay = 100_000;
        s.scene.rules.general.lightning_scatter_delay = 100_000;
        let americans = s.scene.sim.interner.intern("Americans");
        for _ in 0..10 {
            if s.scene.sim.substrate.slave_managers.get(s.master).is_none() {
                break;
            }
            if storm {
                s.scene.sim.lightning_storm = LightningStorm::raging_for_test(americans, (26, 26));
            }
            // Status 2 strikes in the next frame: a missing anim has finished.
            s.scene.sim.psychic_dominator =
                PsychicDominatorState::for_test(2, (12, 12), Some(russians), None);
            frame(&mut s);
        }
        assert!(s.scene.sim.substrate.slave_managers.get(s.master).is_none());
        assert_eq!(s.scene.sim.lightning_storm.first_owner().is_some(), storm);
        let heir = if fixed { russians } else { neutral };
        assert_eq!(slave_owners(&s), [heir; 2], "fixed {fixed}, storm {storm}");
    }
}

/// With an attacker its own house takes the slaves, whatever house the hit
/// names; with neither they turn neutral in the fixed game too.
#[test]
fn the_fix_credits_a_house_only_for_a_hit_without_an_attacker() {
    for fixed in [false, true] {
        for attacked in [false, true] {
            let (mut s, [russians, neutral]) = slaves_to_credit(fixed, "refinery");
            let killer = attacked.then(|| {
                s.scene
                    .sim
                    .spawn_object("MTNK", "Russians", 10, 20, 0, &s.scene.rules)
                    .expect("killer")
            });
            let master = s.master;
            kill(&mut s, master, killer);
            let heir = if attacked { russians } else { neutral };
            assert_eq!(
                slave_owners(&s),
                [heir; 2],
                "fixed {fixed}, attacked {attacked}"
            );
        }
    }
}

/// A vehicle a Magnetron drops on a cell headed by infantry removes the whole
/// cell without damage (`0x0054CD55..0x0054CD6E`), a deployed Slave Miner
/// included. With the fix the slaves outside go to whom the game credits:
/// the Magnetron, else the house recorded with the drop, else the vehicle.
/// The slave inside dies as that object's kill; a house alone gets none for
/// it, as natively.
#[test]
fn a_dropped_vehicle_frees_the_slaves_of_the_refinery_it_crushes_with_the_fix() {
    for (fixed, credit) in [
        (false, "magnetron"),
        (true, "magnetron"),
        (true, "house"),
        (true, "vehicle"),
    ] {
        let (mut s, [russians, neutral]) = slaves_to_credit(fixed, "refinery");
        let sim = &mut s.scene.sim;
        let magnetron = sim
            .spawn_object("MTNK", "Russians", 10, 20, 0, &s.scene.rules)
            .expect("magnetron");
        let vehicle_owner = if credit == "vehicle" {
            "Russians"
        } else {
            "Americans"
        };
        let vehicle = sim
            .spawn_object("MTNK", vehicle_owner, 12, 20, 0, &s.scene.rules)
            .expect("vehicle");
        let passer_by = sim
            .spawn_object("SLAV", "Americans", 14, 20, 0, &s.scene.rules)
            .expect("infantry");
        // The infantryman heads the refinery cell's list; the vehicle is in
        // the air over it.
        sim.remove_entity_occupancy(vehicle);
        sim.remove_entity_occupancy(passer_by);
        for id in [vehicle, passer_by] {
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .position
                .put_location(crate::sim::components::DriveCoord::cell(12, 12, 0));
        }
        sim.add_entity_occupancy(passer_by);
        let drop = &mut sim
            .substrate
            .entities
            .get_mut(vehicle)
            .unwrap()
            .seldom
            .drop_credit;
        match credit {
            "magnetron" => drop.set_manipulated_by_for_test(Some(magnetron)),
            "house" => drop.set_warped_by_house_for_test(Some(russians)),
            _ => {}
        }
        s.scene.sim.dropped_impact(
            vehicle,
            &s.scene.rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        release_dead(&mut s);
        assert!(s.scene.sim.substrate.slave_managers.get(s.master).is_none());
        let heir = if fixed { russians } else { neutral };
        assert_eq!(slave_owners(&s), [heir; 2], "fixed {fixed}, {credit}");
        // The infantryman, the two slaves taken over (`0x0070164D`) and the
        // one inside.
        let kills = match (fixed, credit) {
            (false, _) => 1,
            (true, "house") => 3,
            (true, _) => 4,
        };
        assert_eq!(
            s.scene.sim.houses[&russians].stats().units_killed(),
            kills,
            "fixed {fixed}, {credit}"
        );
    }
}

/// A Slave Miner a Magnetron drops is removed after its fall's two bullets
/// without further damage (`0x00746381`; this scene has no `DeathWeapon=`, so
/// they leave it standing). With the fix its slaves outside go to the
/// Magnetron's house; a drop nobody is credited with leaves them neutral.
#[test]
fn a_dropped_slave_miner_frees_its_slaves_to_the_magnetron_with_the_fix() {
    for (fixed, credited) in [(false, true), (true, true), (true, false)] {
        let (mut s, [russians, neutral]) = slaves_to_credit(fixed, "unit");
        let magnetron = s
            .scene
            .sim
            .spawn_object("MTNK", "Russians", 10, 20, 0, &s.scene.rules)
            .expect("magnetron");
        let master = s.master;
        let miner = s.scene.sim.substrate.entities.get_mut(master).unwrap();
        miner.lift_mut().set_swap_active_for_test(true);
        miner
            .seldom
            .drop_credit
            .set_manipulated_by_for_test(credited.then_some(magnetron));
        s.scene.sim.jumpjet_crash_impact(
            master,
            &s.scene.rules,
            Some(registry()),
            &mut crate::sim::world::FrameEffects::default(),
        );
        release_dead(&mut s);
        assert!(s.scene.sim.substrate.slave_managers.get(master).is_none());
        let heir = if fixed && credited { russians } else { neutral };
        assert_eq!(
            slave_owners(&s),
            [heir; 2],
            "fixed {fixed}, credited {credited}"
        );
    }
}

/// The 9.5.4 CnCNet client has the same fix; the 9.5.3 client leaves the
/// original's rule. The storm goes through the death arm, the dropped Slave
/// Miner through the removal at its landing.
#[test]
fn a_recorded_match_credits_freed_slaves_as_its_client_did() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::superweapon::lightning_storm::{LightningStorm, ground_strike};
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        let (mut s, [russians, neutral]) = slaves_to_credit(false, "refinery");
        let heir = if client == Some(V9_5_4) {
            russians
        } else {
            neutral
        };
        let recording = client.map(RecordingRules::new);
        s.scene.rules.set_recording_for_test(recording);
        s.scene.rules.general.lightning_damage = 100_000;
        s.scene.rules.general.lightning_warhead = "KILLWH".into();
        s.scene.sim.lightning_storm = LightningStorm::raging_for_test(russians, (12, 12));
        for _ in 0..10 {
            if s.scene.sim.substrate.slave_managers.get(s.master).is_none() {
                break;
            }
            let _ = ground_strike(
                &mut s.scene.sim,
                &s.scene.rules,
                0,
                Some(registry()),
                [12 * 256 + 128, 12 * 256 + 128, 0],
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
        assert_eq!(slave_owners(&s), [heir; 2], "storm, {client:?}");

        let (mut s, [russians, neutral]) = slaves_to_credit(false, "unit");
        let heir = if client == Some(V9_5_4) {
            russians
        } else {
            neutral
        };
        s.scene.rules.set_recording_for_test(recording);
        let magnetron = s
            .scene
            .sim
            .spawn_object("MTNK", "Russians", 10, 20, 0, &s.scene.rules)
            .expect("magnetron");
        let miner = s.scene.sim.substrate.entities.get_mut(s.master).unwrap();
        miner.lift_mut().set_swap_active_for_test(true);
        miner
            .seldom
            .drop_credit
            .set_manipulated_by_for_test(Some(magnetron));
        s.scene.sim.jumpjet_crash_impact(
            s.master,
            &s.scene.rules,
            Some(registry()),
            &mut crate::sim::world::FrameEffects::default(),
        );
        release_dead(&mut s);
        assert_eq!(slave_owners(&s), [heir; 2], "drop, {client:?}");
    }
}
