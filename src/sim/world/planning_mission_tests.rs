//! Resolved special clicks through retained plans and the real mission owners.
use super::*;
use crate::sim::command::Command;
use crate::sim::world::command_schedule::issue_local_command;
use crate::sim::world::command_schedule::pending_command_snapshot;
use crate::sim::world::command_schedule::queue_commands;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::network_commands::network_command_queues;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_frame_upkeep::hash_state_every;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::world_commands::decode_native_command_record;
use crate::sim::world::world_commands::encode_megamission_record;

fn scene() -> Option<(Simulation, crate::rules::ruleset::RuleSet, InternedId)> {
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?;
    Some(planning_arena(retail.rules))
}

fn planning_arena(rules: crate::rules::ruleset::RuleSet) -> (Simulation, crate::rules::ruleset::RuleSet, InternedId) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 638120, 64);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    sim.input_delay_ticks = 0;
    sim.session.game_options_mut_for_test().short_game = false;
    sim.session.game_options_mut_for_test().multi_engineer = false;
    let owner = sim.interner.get("Americans").unwrap();
    sim.houses
        .insert_for_test(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    (sim, rules, owner)
}

#[test]
fn retail_parked_jumpjet_planning_blocks_scanning_until_player_load_drops_the_queue() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::MissionType;
    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let kind = rules.object("JUMPJET").unwrap();
    assert!(kind.balloon_hover && kind.can_passive_acquire && !kind.opportunity_fire);
    let actor = sim
        .spawn_object("JUMPJET", "Americans", 12, 12, 0, &rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: actor,
            target_rx: 15,
            target_ry: 12
        },
        Some(&rules)
    ));
    let mut parked = false;
    for _ in 0..600 {
        step(&mut sim, &rules);
        let (entity, entity_hot) = sim.entities().get_with_hot(actor).unwrap();
        if (entity.position.rx(), entity.position.ry()) == (15, 12)
            && entity.navigation.nav_com() == Some(NavTargetRef::cell(15, 12))
            && entity_hot.mission().current().known() == Some(MissionType::Move)
        {
            parked = true;
            break;
        }
    }
    assert!(
        parked,
        "ordinary Move must reach the parked BalloonHover history"
    );
    planned(
        &mut sim,
        &rules,
        owner,
        Command::Move {
            entity_id: actor,
            target_rx: 18,
            target_ry: 12,
        },
    );
    assert_eq!(sim.planning.paths[&actor].nodes.len(), 1);
    let (entity, entity_hot) = sim.entities().get_with_hot(actor).unwrap();
    assert_eq!(
        entity.navigation.nav_com(),
        Some(NavTargetRef::cell(15, 12))
    );
    assert_eq!(entity_hot.mission().current().known(), Some(MissionType::Move));
    let now = sim.session.binary_frame();
    let scan = sim
        .substrate
        .entities
        .passive_scan_mut_for_test(actor)
        .unwrap();
    scan.arm_timer(now, 0);
    scan.set_last_target_scan_frame_for_test(now.wrapping_sub(1));
    let before = *scan;
    step(&mut sim, &rules);
    assert_eq!(
        sim.entities().passive_scan(actor).unwrap(),
        before,
        "production mission dispatch must retain the suppression count"
    );
    // The full frame also has legitimate mission RNG. Isolate the passive
    // gate's own no-draw contract only after the production visit above.
    let rng = sim.scenario_rng.native_state_hex();
    super::super::techno_ai::passive_target_acquire(
        &mut sim,
        actor,
        &rules,
        &mut Default::default(),
    );
    assert_eq!(sim.entities().passive_scan(actor).unwrap(), before);
    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
    let bytes = crate::sim::snapshot::GameSnapshot::save_validated(&sim, 0, 0, "planning", 0);
    let mut restored =
        crate::sim::snapshot::GameSnapshot::load_validated(&bytes, 0, 0, sim.session.map_name())
            .unwrap()
            .sim;
    assert!(
        restored
            .planning
            .paths
            .get(&actor)
            .is_none_or(|path| path.nodes.is_empty())
    );
    let now = restored.session.binary_frame();
    let rng = restored.scenario_rng.native_state_hex();
    super::super::techno_ai::passive_target_acquire(
        &mut restored,
        actor,
        &rules,
        &mut Default::default(),
    );
    let scan = restored.entities().passive_scan(actor).unwrap();
    assert_eq!(scan.last_scan_frame(), now);
    assert_ne!(scan.timer(), before.timer());
    assert_ne!(restored.scenario_rng.native_state_hex(), rng);
}

fn planned(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: InternedId,
    command: Command,
) {
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &command,
        None,
    )
    .expect("resolved click is representable");
    let command = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        sim.session.tick(),
    )
    .unwrap();
    assert!(
        sim.apply_command("Americans", &command.payload, Some(rules)),
        "append {command:?}"
    );
}

fn commit(sim: &mut Simulation, rules: &crate::rules::ruleset::RuleSet, owner: InternedId) {
    let record = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    let command = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        sim.session.tick(),
    )
    .unwrap();
    assert!(sim.apply_command("Americans", &command.payload, Some(rules)));
}

fn step(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
) -> super::super::SimFrameOutput {
    let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
    sim.advance_app_frame(
        &commands,
        rules,
        33,
        super::super::TickLane::Ordinary,
        &mut Default::default(),
    )
    .unwrap()
}

fn connect_node(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: InternedId,
    actor: u64,
    node: u64,
) {
    let record = planning_connect_record_to_node(
        sim.entities(),
        &sim.session,
        &sim.houses,
        &sim.planning,
        owner,
        actor,
        node,
    )
    .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::PlanningRecord { record },
        Some(rules)
    ));
}

#[test]
fn stationary_patrol_acquires_a_mind_control_target() {
    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let yuri = sim
        .spawn_object("YURIPR", "Americans", 12, 12, 0, &rules)
        .unwrap();
    planned(
        &mut sim,
        &rules,
        owner,
        Command::Move {
            entity_id: yuri,
            target_rx: 12,
            target_ry: 12,
        },
    );
    let node = sim.planning.paths[&yuri].nodes[0];
    connect_node(&mut sim, &rules, owner, yuri, node);
    commit(&mut sim, &rules, owner);
    for _ in 0..12 {
        step(&mut sim, &rules);
    }
    let target = sim
        .spawn_object("HTNK", "Russians", 15, 12, 0, &rules)
        .unwrap();
    crate::sim::arena_fixture::discover(&mut sim, target);
    for _ in 0..120 {
        step(&mut sim, &rules);
        if sim
            .entities()
            .get(target)
            .unwrap()
            .seldom
            .mind_control
            .controller()
            == Some(yuri)
        {
            assert_eq!(sim.planning.paths[&yuri].loop_start, Some(0));
            return;
        }
    }
    panic!(
        "stationary patrol did not acquire a target: {:?} {:?}",
        sim.entities().mission(yuri),
        sim.planning.paths.get(&yuri)
    );
}

#[test]
fn stationary_aegis_patrol_keeps_firing_at_aircraft() {
    let Some((_, rules, _)) = scene() else { return };
    let mut shots = [Vec::new(), Vec::new()];
    for (mode, frames) in shots.iter_mut().enumerate() {
        let mut sim = crate::sim::arena_fixture::rival_water_arena(&rules, 1284, 64);
        sim.fog = crate::sim::vision::FogState::new(64, 64);
        let owner = sim.interner.get("Americans").unwrap();
        sim.session.set_current_house_for_test(Some(owner));
        let ship = sim
            .spawn_object("AEGIS", "Americans", 24, 24, 0, &rules)
            .unwrap();
        if mode == 1 {
            planned(
                &mut sim,
                &rules,
                owner,
                Command::Move {
                    entity_id: ship,
                    target_rx: 24,
                    target_ry: 24,
                },
            );
            let node = sim.planning.paths[&ship].nodes[0];
            connect_node(&mut sim, &rules, owner, ship, node);
            commit(&mut sim, &rules, owner);
        }
        for _ in 0..12 {
            step(&mut sim, &rules);
        }
        let zep = sim
            .spawn_object_at_height("ZEP", "Russians", 30, 24, 0, 6, &rules)
            .unwrap();
        crate::sim::arena_fixture::discover(&mut sim, zep);
        for frame in 0..90 {
            let output = step(&mut sim, &rules);
            if output
                .fire_events
                .iter()
                .any(|event| event.attacker_id == ship)
            {
                frames.push(frame);
            }
        }
    }
    assert!(
        !shots[0].is_empty() && shots[1].len() > shots[0].len(),
        "guard, patrol: {shots:?}"
    );
}

#[test]
fn passenger_keeps_a_shared_plan_through_boarding_and_plants_c4_after_unload() {
    use crate::sim::{combat::TargetKind, mission::MissionType};
    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let tanya = sim
        .spawn_object("TANY", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let bus = sim
        .spawn_object("FV", "Americans", 16, 12, 0, &rules)
        .unwrap();
    let helper = sim
        .spawn_object("TANY", "Americans", 10, 15, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object("GAPOWR", "Russians", 25, 12, 0, &rules)
        .unwrap();
    let enter = Command::clicked_mission(tanya, MissionType::Enter, TargetKind::Entity(bus));
    assert!(sim.apply_command("Americans", &enter, Some(&rules)));
    planned(
        &mut sim,
        &rules,
        owner,
        Command::Move {
            entity_id: tanya,
            target_rx: 22,
            target_ry: 12,
        },
    );
    let node = sim.planning.paths[&tanya].nodes[0];
    for _ in 0..300 {
        step(&mut sim, &rules);
        if sim.entities().in_limbo(tanya) {
            break;
        }
    }
    assert!(sim.entities().in_limbo(tanya));
    // The exterior node must still be clickable while its owner is aboard.
    let coord = sim.planning_draw_graph(owner, None, None).nodes[0].coord;
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    assert_eq!(
        sim.planning_hover_node(owner, &[helper], [x as i32, y as i32]),
        Some(node)
    );
    connect_node(&mut sim, &rules, owner, helper, node);
    planned(
        &mut sim,
        &rules,
        owner,
        Command::PlantC4 {
            attacker_id: helper,
            target_building_id: target,
        },
    );
    assert_eq!(
        sim.planning.paths[&tanya].nodes,
        sim.planning.paths[&helper].nodes
    );
    commit(&mut sim, &rules, owner);
    assert!(sim.apply_command(
        "Americans",
        &Command::Stop { entity_id: helper },
        Some(&rules)
    ));
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: bus,
            target_rx: 22,
            target_ry: 12
        },
        Some(&rules)
    ));
    for _ in 0..300 {
        step(&mut sim, &rules);
        if sim.entities().get(bus).unwrap().position.rx() == 22 {
            break;
        }
    }
    assert_eq!(sim.entities().get(bus).unwrap().position.rx(), 22);
    assert_eq!(
        sim.planning.paths[&tanya].nodes.len(),
        2,
        "a passenger waits in cargo"
    );
    assert!(sim.apply_command(
        "Americans",
        &Command::UnloadPassengers { transport_id: bus },
        Some(&rules)
    ));
    for _ in 0..700 {
        step(&mut sim, &rules);
        if sim
            .entities()
            .get(target)
            .unwrap()
            .building
            .pending_c4_detonation
            .pending()
            .is_some()
        {
            assert!(!sim.entities().in_limbo(tanya));
            return;
        }
    }
    panic!(
        "passenger did not resume: {:?} {:?}",
        sim.entities().mission(tanya),
        sim.planning.paths.get(&tanya)
    );
}

#[test]
fn planning_enter_notifies_on_success_and_refuses_a_later_move() {
    use crate::sim::world::LifecycleOutput::PlanningAppendRefused;
    use crate::sim::{combat::TargetKind, mission::MissionType};
    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let ifv = sim
        .spawn_object("FV", "Americans", 16, 12, 0, &rules)
        .unwrap();
    let move_to = |target_rx| Command::Move {
        entity_id: engineer,
        target_rx,
        target_ry: 12,
    };
    planned(&mut sim, &rules, owner, move_to(14));
    sim.lifecycle_outputs.clear_for_test();
    planned(
        &mut sim,
        &rules,
        owner,
        Command::clicked_mission(engineer, MissionType::Enter, TargetKind::Entity(ifv)),
    );
    assert!(sim.lifecycle_outputs.as_slice().contains(
        &crate::sim::world::LifecycleOutput::PlanningFramePassQueued {
            owner,
            message: PlanningAppendMessage::PostTerminatingCommand,
        }
    ));
    assert!(
        !sim.lifecycle_outputs
            .as_slice()
            .iter()
            .any(|output| matches!(output, PlanningAppendRefused { .. }))
    );
    sim.lifecycle_outputs.clear_for_test();
    let record = sim
        .encode_planning_order_record(owner, &move_to(18), None)
        .unwrap();
    sim.apply_command(
        "Americans",
        &Command::PlanningRecord { record },
        Some(&rules),
    );
    assert!(
        sim.lifecycle_outputs
            .as_slice()
            .contains(&PlanningAppendRefused {
                owner,
                message: PlanningAppendMessage::PostTerminatingCommand,
            })
    );
    assert_eq!(sim.planning.paths[&engineer].nodes.len(), 2);
}

#[test]
fn single_enter_loop_reboards_after_the_carrier_unloads() {
    for passenger_type in ["ENGINEER", "E1"] {
        check_ifv_reboarding(passenger_type);
    }
}

fn check_ifv_reboarding(passenger_type: &str) {
    use crate::sim::{combat::TargetKind, mission::MissionType};
    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let passenger = sim
        .spawn_object(passenger_type, "Americans", 12, 12, 0, &rules)
        .unwrap();
    let bus = sim
        .spawn_object("FV", "Americans", 16, 12, 0, &rules)
        .unwrap();
    planned(
        &mut sim,
        &rules,
        owner,
        Command::clicked_mission(passenger, MissionType::Enter, TargetKind::Entity(bus)),
    );
    let node = sim.planning.paths[&passenger].nodes[0];
    connect_node(&mut sim, &rules, owner, passenger, node);
    commit(&mut sim, &rules, owner);
    for loaded in [true, false, true] {
        if !loaded {
            assert!(sim.apply_command(
                "Americans",
                &Command::UnloadPassengers { transport_id: bus },
                Some(&rules)
            ));
        }
        for _ in 0..400 {
            step(&mut sim, &rules);
            if sim.entities().in_limbo(passenger) == loaded {
                break;
            }
        }
        assert_eq!(
            sim.entities().in_limbo(passenger),
            loaded,
            "{:?} {:?}",
            sim.entities().mission(passenger),
            sim.planning.paths.get(&passenger)
        );
        assert_eq!(sim.planning.paths[&passenger].loop_start, Some(0));
    }
    // Delete the live self-loop with its actor aboard. A later unload
    // must not regenerate the Enter order or retain a dangling highlight.
    let record = sim
        .encode_plan_node_delete_record_for_node(owner, node)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::PlanningRecord { record },
        Some(&rules)
    ));
    assert!(!sim.planning_node_exists(node));
    assert!(sim.apply_command(
        "Americans",
        &Command::UnloadPassengers { transport_id: bus },
        Some(&rules)
    ));
    for _ in 0..400 {
        step(&mut sim, &rules);
    }
    assert!(!sim.entities().in_limbo(passenger));
    assert!(sim.planning_paths(owner).is_empty());
}

#[test]
fn defense_joins_attack_loop_and_skips_distant_targets_to_shoot_the_listed_tank() {
    check_defense_loop(None);
}

#[test]
fn defense_loop_survives_skipped_network_dispatch_frames() {
    for rate in [1, 5] {
        check_defense_loop(std::num::NonZeroU8::new(rate));
    }
}

fn check_defense_loop(send_rate: Option<std::num::NonZeroU8>) {
    use crate::sim::combat::TargetKind;
    use crate::sim::world::{
        FrameEffects, NetworkCommandBoundary, NetworkCommandError, NetworkCommandQueues,
        NetworkQueueContext, NetworkQueuePass, TickLane,
    };

    // Exercise the actual SkipDispatch path, including late-event retirement
    // on the next send frame. The fixture supplies no external commands.
    struct SendBoundary(u32);
    impl NetworkCommandBoundary for SendBoundary {
        fn exchange_commands(
            &mut self,
            context: NetworkQueueContext,
            _: &mut NetworkCommandQueues<'_>,
        ) -> Result<Option<NetworkQueuePass>, NetworkCommandError> {
            let pass = if context.frame == 0 || !context.frame.is_multiple_of(self.0) {
                NetworkQueuePass::SkipDispatch
            } else {
                NetworkQueuePass::Dispatch
            };
            Ok(Some(pass))
        }

        fn record_frame_checksum(&mut self, _: u32, _: u32) {}

        fn compare_frame_info(
            &self,
            _: &CommandRecord,
            _: i32,
        ) -> Result<bool, NetworkCommandError> {
            Ok(true)
        }
    }

    // Exercise the command boundary even on workers without retail assets.
    let (mut sim, rules, owner) = scene().unwrap_or_else(|| {
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n1=HTNK\n[InfantryTypes]\n0=E2\n\
             [BuildingTypes]\n0=GAPILL\n[Warheads]\n0=AP\n\
             [GAPILL]\nStrength=400\nPrimary=Gun\nSight=10\nIsBaseDefense=yes\n\
             [MTNK]\nStrength=300\nSpeed=6\nPrimary=Gun\nSight=8\n\
             [HTNK]\nStrength=500\nSpeed=6\nArmor=heavy\n\
             [E2]\nStrength=125\nSpeed=4\nArmor=none\n\
             [Gun]\nDamage=20\nROF=30\nSpeed=100\nRange=5\nProjectile=Shell\nWarhead=AP\n\
             [Shell]\nAG=yes\nInviso=yes\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        planning_arena(crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap())
    });
    let interval = send_rate.map_or(5, |rate| u32::from(rate.get()));
    let mut boundary = SendBoundary(interval);
    if let Some(rate) = send_rate {
        let rival = sim.interner.get("Russians").unwrap();
        sim.houses
            .insert_for_test(crate::sim::house_state::HouseState::new(
                rival, 0, None, true, 0, 10,
            ));
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
        sim.session.install_network_timing(10);
        sim.session.install_network_command_timing(1, rate, [0, 1]);
    }
    let turret = sim
        .spawn_object("GAPILL", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let leader = sim
        .spawn_object("MTNK", "Americans", 8, 8, 0, &rules)
        .unwrap();
    let near = sim
        .spawn_object("HTNK", "Russians", 15, 12, 0, &rules)
        .unwrap();
    let decoy = sim
        .spawn_object("E2", "Russians", 13, 12, 0, &rules)
        .unwrap();
    for target in [near, decoy] {
        crate::sim::arena_fixture::discover(&mut sim, target);
    }
    let targets = [
        sim.spawn_object("HTNK", "Russians", 26, 12, 0, &rules)
            .unwrap(),
        sim.spawn_object("HTNK", "Russians", 27, 12, 0, &rules)
            .unwrap(),
        near,
    ];
    // A one-off attack before the cycle still uses the regular send boundary.
    let approach = sim
        .spawn_object("HTNK", "Russians", 25, 12, 0, &rules)
        .unwrap();
    for target in std::iter::once(approach).chain(targets) {
        planned(
            &mut sim,
            &rules,
            owner,
            Command::Attack {
                attacker_id: leader,
                target_id: target,
            },
        );
    }
    let node = sim.planning.paths[&leader].nodes[0];
    let loop_head = sim.planning.paths[&leader].nodes[1];
    connect_node(&mut sim, &rules, owner, leader, loop_head);
    let coord = sim.planning_draw_graph(owner, None, None).nodes[0].coord;
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let point = [x as i32, y as i32];
    assert_eq!(
        sim.planning_press_refusal(&[turret], point, Some(&rules)),
        None
    );
    assert_eq!(sim.planning_hover_node(owner, &[turret], point), Some(node));
    connect_node(&mut sim, &rules, owner, turret, node);
    assert_eq!(sim.planning.paths[&turret].loop_start, Some(1));
    // Only the building can now be responsible for the order flashes.
    assert!(sim.apply_command(
        "Americans",
        &Command::Stop { entity_id: leader },
        Some(&rules)
    ));
    commit(&mut sim, &rules, owner);
    let due = sim.session.generated_event_frame() - sim.session.binary_frame();
    let mut approach_flash = None;
    let mut first_flash = [None; 3];
    for frame in 0..100 {
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                33,
                TickLane::Ordinary,
                &mut FrameEffects::empty().with_network_commands(&mut boundary),
            )
            .unwrap();
        assert!(output.tick.frame_committed && output.network_failure.is_none());
        if sim.entities().flashing(approach).unwrap().frames() > 0 {
            approach_flash.get_or_insert(frame);
        }
        for (index, target) in targets.iter().enumerate() {
            if sim.entities().flashing(*target).unwrap().frames() > 0 {
                first_flash[index].get_or_insert(frame);
            }
        }
        if let Some(shot) = output
            .fire_events
            .iter()
            .find(|shot| shot.attacker_id == turret)
        {
            assert_eq!(shot.target, TargetKind::Entity(near));
            assert_eq!(approach_flash, Some(due));
            let [first, second, third] = first_flash.map(Option::unwrap);
            // An unreachable target advances on a later send boundary, just
            // like the initial order. No loop leg can jump ahead of dispatch.
            let flashes = [due, first, second, third];
            assert!(flashes.windows(2).all(|pair| pair[0] < pair[1]), "{flashes:?}");
            assert!(flashes.iter().all(|&frame| frame.is_multiple_of(interval)), "{flashes:?}");
            return;
        }
    }
    panic!(
        "turret did not fire: {:?} {:?}",
        sim.entities().mission(turret),
        sim.planning.paths.get(&turret)
    );
}

#[test]
fn engineer_single_repair_loop_waits_for_damage_and_is_consumed_once() {
    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let power = sim
        .spawn_object("GAPOWR", "Americans", 17, 12, 0, &rules)
        .unwrap();
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let full = sim.entities().health(power).unwrap().current();
    let damage = |sim: &mut Simulation, hp| {
        sim.substrate
            .entities
            .health_mut_for_test(power)
            .unwrap()
            .set_for_test(hp)
    };
    damage(&mut sim, full / 2);
    planned(
        &mut sim,
        &rules,
        owner,
        Command::CaptureBuilding {
            engineer_id: engineer,
            target_building_id: power,
        },
    );
    let node = sim.planning.paths[&engineer].nodes[0];
    connect_node(&mut sim, &rules, owner, engineer, node);
    damage(&mut sim, full);
    commit(&mut sim, &rules, owner);
    for _ in 0..180 {
        step(&mut sim, &rules);
    }
    assert!(sim.entities().is_object_alive(engineer));
    damage(&mut sim, full / 2);
    for _ in 0..400 {
        step(&mut sim, &rules);
        if !sim.entities().is_object_alive(engineer) {
            break;
        }
    }
    assert_eq!(sim.entities().health(power).unwrap().current(), full);
    assert!(!sim.entities().is_object_alive(engineer));
}

#[test]
fn retail_plan_publication_uses_final_timing_and_yields_to_an_existing_player_move() {
    use crate::sim::command::{CommandEnvelope, TimingRecord};
    use crate::sim::components::NavTargetRef;
    use crate::sim::scenario_session::ScenarioGameMode;
    use std::num::NonZeroU8;

    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let rival = sim.interner.get("Russians").unwrap();
    sim.houses
        .insert_for_test(crate::sim::house_state::HouseState::new(
            rival, 0, None, true, 0, 10,
        ));
    sim.session.set_game_mode(ScenarioGameMode::Wol);
    sim.session.install_network_timing(40);
    sim.session
        .install_network_command_timing(1, NonZeroU8::new(10).unwrap(), [0, 1]);
    sim.session.set_binary_frame_for_test(300);
    let actor = sim
        .spawn_object("E1", "Americans", 12, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("E1", "Russians", 28, 28, 0, &rules)
        .unwrap();
    for target_rx in [13, 14] {
        planned(
            &mut sim,
            &rules,
            owner,
            Command::Move {
                entity_id: actor,
                target_rx,
                target_ry: 12,
            },
        );
    }
    let mut player_move = encode_megamission_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Move {
            entity_id: actor,
            target_rx: 18,
            target_ry: 12,
        },
    )
    .unwrap();
    player_move.set_frame_stamp(305);
    let player_frame = player_move.frame_stamp();
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    // This supported timing shrink clears the retime window. Publication
    // must observe the new rate, rather than hoping a later scan repairs it.
    let timing = TimingRecord {
        house_id: 1,
        frame: 300,
        max_ahead: 15,
        frames_per_second: 30,
        frame_send_rate: NonZeroU8::new(5).unwrap(),
    }
    .encode()
    .unwrap();
    queue_commands(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        sim.replaying_recorded_commands,
        [player_move, commit, timing].map(|record| CommandEnvelope::synchronized(record, 0)),
    );
    let advance = |sim: &mut Simulation| {
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                33,
                super::super::TickLane::Ordinary,
                &mut Default::default(),
            )
            .unwrap();
        assert!(output.network_failure.is_none() && output.tick.frame_committed);
        output
    };
    advance(&mut sim);
    let queued = pending_command_snapshot(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.pending_commands,
        &sim.local_commands,
    );
    assert_eq!(queued.len(), 2);
    assert!(
        matches!(&queued[0].payload, Command::PlanningRecord { record }
        if record.payload()[22] == 2 && record.frame_stamp() == player_frame)
    );
    assert!(matches!(
        queued[1].payload,
        Command::Move { target_rx: 18, .. }
    ));
    for _ in 0..5 {
        advance(&mut sim);
    }
    assert_eq!(
        sim.entities().get(actor).unwrap().navigation.nav_com(),
        Some(NavTargetRef::cell(18, 12)),
        "the existing player order executes after the generated plan order"
    );
    assert!(
        planning_paths(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner
        )
        .is_empty()
    );
}

#[test]
fn retail_rate_one_plans_replay_with_the_same_publication_order_and_state() {
    use crate::sim::command::CommandEnvelope;
    use crate::sim::replay::{ReplayHeader, ReplayLog, ReplayRunner};
    use crate::sim::runtime::{SimResources, SimRuntime};
    use crate::sim::scenario_session::ScenarioGameMode;

    let setup = || {
        let (mut sim, rules, owner) = scene()?;
        let rival = sim.interner.get("Russians").unwrap();
        sim.houses
            .insert_for_test(crate::sim::house_state::HouseState::new(
                rival, 0, None, true, 0, 10,
            ));
        sim.session.set_game_mode(ScenarioGameMode::Wol);
        sim.session.install_network_timing(10);
        sim.session
            .install_network_command_timing(1, std::num::NonZeroU8::new(5).unwrap(), [0, 1]);
        network_command_queues(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            sim.replaying_recorded_commands,
        )
        .configure_sequenced_clock(30);
        hash_state_every(&mut sim.state_hash_interval, std::num::NonZeroU64::MIN);
        for y in [12, 13] {
            let actor = sim
                .spawn_object("E1", "Americans", 12, y, 0, &rules)
                .unwrap();
            planned(
                &mut sim,
                &rules,
                owner,
                Command::Move {
                    entity_id: actor,
                    target_rx: 14,
                    target_ry: y,
                },
            );
        }
        sim.spawn_object("E1", "Russians", 28, 28, 0, &rules)
            .unwrap();
        let mut resources = SimResources::empty();
        resources.rules = rules;
        Some((
            SimRuntime {
                simulation: sim,
                resources: std::sync::Arc::new(resources),
            },
            owner,
        ))
    };
    let Some((mut live, owner)) = setup() else {
        return;
    };
    let (mut replay, _) = setup().unwrap();
    // Version3 logged internal flag2 copies without publication phases.
    // A production playback must reject that protocol before regenerating.
    let legacy = ReplayLog::new(ReplayHeader {
        version: 3,
        tick_hz: 30,
        seed: replay.simulation.session.seed(),
        map_name: replay.simulation.session.map_name().to_owned(),
        rules_hash: 0,
        pixel_conversion_bounds: replay.simulation.session.pixel_conversion_bounds(),
    });
    assert!(
        ReplayRunner::run_runtime(&mut replay, &legacy, 33)
            .unwrap_err()
            .to_string()
            .contains("unsupported replay version")
    );
    assert_eq!(live.simulation.state_hash(), replay.simulation.state_hash());
    let commit =
        encode_plan_commit_record(&live.simulation.session, &live.simulation.houses, owner)
            .unwrap();
    assert!(issue_local_command(
        &live.simulation.substrate.entities,
        &live.simulation.session,
        &live.simulation.houses,
        &mut live.simulation.pending_commands,
        &mut live.simulation.local_commands,
        &live.simulation.dispatch_reserved_slots,
        &mut live.simulation.frame_command_admissions,
        live.simulation.replaying_recorded_commands,
        CommandEnvelope::synchronized(commit, 0)
    ));
    for frame in 0..13 {
        let mut output = live
            .advance_frame(
                &[],
                33,
                super::super::TickLane::Ordinary,
                &mut Default::default(),
            )
            .unwrap();
        assert!(output.tick.frame_committed && output.network_failure.is_none());
        let recorded = output.take_admitted_commands();
        assert!(!recorded.iter().any(|command| matches!(&command.payload,
            Command::SynchronizedRecord { record } | Command::PlanningRecord { record }
            if record.opcode() == 4 && record.payload()[22] == 2)));
        let commands = replay.simulation.take_due_replay_commands(recorded);
        let replayed = replay
            .advance_frame(
                &commands,
                33,
                super::super::TickLane::Ordinary,
                &mut Default::default(),
            )
            .unwrap();
        assert!(replayed.tick.frame_committed && replayed.network_failure.is_none());
        // The gameplay hash does not include DoList, so compare its full
        // retained order, processed bits and retiming state explicitly too.
        assert_eq!(
            live.simulation.pending_commands, replay.simulation.pending_commands,
            "publication queue at frame {frame}"
        );
        assert_eq!(
            live.simulation.state_hash(),
            replay.simulation.state_hash(),
            "replay state at frame {frame}"
        );
        if frame == 0 {
            let queued = pending_command_snapshot(
                &live.simulation.substrate.entities,
                &live.simulation.session,
                &live.simulation.houses,
                &live.simulation.pending_commands,
                &live.simulation.local_commands,
            );
            assert_eq!(queued.len(), 2);
            assert!(
                queued.iter().all(|command| matches!(&command.payload,
                Command::PlanningRecord { record }
                if record.frame_stamp() == live.simulation.session.binary_frame() as i32)),
                "the admitted rate1 clock keeps next-frame plan execution"
            );
        }
    }
}

#[test]
fn targetless_mobile_self_click_does_not_create_a_planning_node() {
    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let actor = sim
        .spawn_object("AMCV", "Americans", 12, 12, 0, &rules)
        .unwrap();
    // Event633BC0 returns (-1,-1,-1) for three NULL tokens; PlanMgr638158
    // rejects that coordinate. A self-click is not the deploy key's Event9.
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::DeployMcv { entity_id: actor },
        None,
    )
    .unwrap();
    let command = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        0,
    )
    .unwrap();
    assert!(!sim.apply_command("Americans", &command.payload, Some(&rules)));
    assert!(sim.planning.paths.is_empty());
    assert!(sim.entities().get(actor).is_some());
}

#[test]
fn retail_planned_capture_consumes_engineer_and_clears_its_path() {
    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let target = sim
        .spawn_object("GAPOWR", "Russians", 17, 12, 0, &rules)
        .unwrap();
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 12, 12, 0, &rules)
        .unwrap();
    planned(
        &mut sim,
        &rules,
        owner,
        Command::CaptureBuilding {
            engineer_id: engineer,
            target_building_id: target,
        },
    );
    commit(&mut sim, &rules, owner);
    for _ in 0..700 {
        step(&mut sim, &rules);
        if sim
            .entities()
            .get(target)
            .is_some_and(|entity| entity.owner() == owner)
        {
            break;
        }
    }
    assert_eq!(sim.entities().get(target).unwrap().owner(), owner);
    assert!(!sim.entities().is_object_alive(engineer));
    assert!(!sim.planning.paths.contains_key(&engineer));
}

#[test]
fn planned_special_order_keeps_shared_nodes_after_stop_and_expired_target() {
    let Some((mut sim, rules, owner)) = scene() else {
        return;
    };
    let target = sim
        .spawn_object("GAPOWR", "Russians", 17, 12, 0, &rules)
        .unwrap();
    let actors: Vec<_> = [10, 11]
        .map(|x| {
            sim.spawn_object("TANY", "Americans", x, 12, 0, &rules)
                .unwrap()
        })
        .into();
    for &actor in &actors {
        planned(
            &mut sim,
            &rules,
            owner,
            Command::PlantC4 {
                attacker_id: actor,
                target_building_id: target,
            },
        );
    }
    assert_eq!(sim.planning.nodes.len(), 1);
    assert!(sim.apply_command(
        "Americans",
        &Command::Stop {
            entity_id: actors[0]
        },
        Some(&rules)
    ));
    assert!(!sim.planning.paths.contains_key(&actors[0]));
    assert_eq!(sim.planning.paths[&actors[1]].nodes.len(), 1);
    // Removing a clicked target invalidates only its target node, through
    // the existing expiry owner; it must not leave a dangling saved plan.
    sim.uninit_with_rules(target, &rules);
    validate_planning_references(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.planning,
    )
    .unwrap();
    commit(&mut sim, &rules, owner);
    for _ in 0..4 {
        step(&mut sim, &rules);
    }
    validate_planning_references(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.planning,
    )
    .unwrap();
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_planned_and_ordinary_harvest_extracts_ore_after_walking() {
    for planning in [false, true] {
        for dock_owner in [None, Some("Americans"), Some("Russians")] {
            let Some((mut sim, rules, owner)) = scene() else {
                return;
            };
            let retail =
                crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
                    .unwrap();
            let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
                &retail.processed_rules,
                Some(&retail.fixed_art),
            );
            let ore = overlays.id_for_name("TIB01").unwrap();
            let mut grid = crate::sim::overlay_grid::OverlayGrid::new(64, 64);
            grid.place_overlay(17, 12, ore, 11);
            grid.recalculate_runtime_cell(
                sim.map.resolved_terrain.as_mut().unwrap(),
                &overlays,
                (17, 12),
            );
            sim.map.overlay_grid = Some(grid);
            assert!(rebuild_dynamic_navigation(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &sim.interner,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &mut sim.map.structure_navigation_cells,
                sim.map.resolved_terrain.as_ref(),
                sim.map.bridge_state.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &rules
            ));
            // Native Harvest73E67F..73E6C2 requires an owned instance of a
            // type in Dock=. An enemy refinery must not satisfy that gate.
            // Ares 3.0 1004D6C0 (hook 0x73E66D) skips that loop, so HARV
            // (Dock= set) harvests with or without a refinery there.
            if let Some(dock_owner) = dock_owner {
                sim.spawn_object("NAREFN", dock_owner, 40, 40, 0, &rules)
                    .unwrap();
            }
            let actor = sim
                .spawn_object("HARV", "Americans", 12, 12, 0, &rules)
                .unwrap();
            // Unlimbo starts a miner on Harvest. Native PlanMgr638C70 does not
            // interrupt that mission at commit; begin this route from idle Guard,
            // as for the depot/refinery scenario above.
            assert!(sim.apply_command(
                "Americans",
                &Command::Stop { entity_id: actor },
                Some(&rules)
            ));
            for _ in 0..3 {
                step(&mut sim, &rules);
            }
            assert_eq!(
                sim.entities()
                    .mission(actor)
                    .unwrap()
                    .effective()
                    .known(),
                Some(crate::sim::mission::MissionType::Guard)
            );
            let order = Command::clicked_mission(
                actor,
                crate::sim::mission::MissionType::Harvest,
                crate::sim::combat::TargetKind::Cell(17, 12),
            );
            assert_eq!(
                sim.map
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .cell(17, 12)
                    .unwrap()
                    .land_type,
                crate::sim::pathfinding::passability::LandType::Tiberium.as_index()
            );
            if planning {
                planned(&mut sim, &rules, owner, order);
                commit(&mut sim, &rules, owner);
            } else {
                assert!(sim.apply_command("Americans", &order, Some(&rules)));
            }
            let mut harvest_dispatched = false;
            let mut guard_after_harvest = false;
            for _ in 0..1000 {
                harvest_dispatched |= sim
                    .entities()
                    .mission(actor)
                    .unwrap()
                    .effective()
                    .known()
                    == Some(crate::sim::mission::MissionType::Harvest);
                step(&mut sim, &rules);
                let mission = sim.entities().mission(actor).unwrap();
                guard_after_harvest |= harvest_dispatched
                    && (mission.current().known() == Some(crate::sim::mission::MissionType::Guard)
                        || mission.queued().known()
                            == Some(crate::sim::mission::MissionType::Guard));
                if !sim.miner(actor).unwrap().cargo().is_empty() {
                    break;
                }
            }
            let (actor, actor_hot) = sim.entities().get_with_hot(actor).unwrap();
            assert!(
                harvest_dispatched,
                "Harvest must reach the mission owner, planning={planning}"
            );
            let harvests = dock_owner == Some("Americans") || rules.ares();
            assert_eq!(
                !sim.miner_of(actor).unwrap().cargo().is_empty(),
                harvests,
                "planning={planning}, dock_owner={dock_owner:?}, mission={:?}",
                actor_hot.mission()
            );
            if harvests {
                assert_eq!((actor.position.rx(), actor.position.ry()), (17, 12));
            } else {
                // An armed miner may subsequently acquire the other house's
                // units. Check the Harvest exit, not its later Guard AI.
                assert!(guard_after_harvest);
            }
        }
    }
}
