//! Planning Mode house orders (appendix 8.3 commands 28..30): the issue-time
//! check, the records each order becomes and how events read them.

use super::*;
use crate::sim::ext_modules::cell_ref;
use crate::sim::world::intern_rule_type_ids;

fn rules() -> RuleSet {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=4\n{drive}\
         [AircraftTypes]\n0=ORCA\n\
         [ORCA]\nStrength=150\nSpeed=14\n"
    ));
    RuleSet::from_ini(&ini).expect("test rules")
}

/// The arena (`Russians`, a computer house, at index 0) with two Russian
/// tanks and a Russian aircraft.
fn arena(rules: &RuleSet) -> (Simulation, [u64; 3]) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x28);
    intern_rule_type_ids(sim.interner_mut_for_test(), rules);
    sim.resolve_type_handles(rules);
    let mut spawn = |kind: &str, x: u16, y: u16| {
        sim.spawn_object(kind, "Russians", x, y, 0, rules)
            .unwrap_or_else(|| panic!("{kind} at ({x}, {y})"))
    };
    let units = [
        spawn("MTNK", 4, 4),
        spawn("MTNK", 6, 4),
        spawn("ORCA", 8, 8),
    ];
    sim.resolve_type_handles(rules);
    (sim, units)
}

fn order(kind: i32, target: i64, value: i64, units: &[u64]) -> Order {
    Order {
        kind,
        target,
        value,
        units: units.iter().map(|&unit| unit as i64).collect(),
    }
}

/// `order`'s check of one order: the command it becomes, or the status.
fn checked(sim: &Simulation, rules: &RuleSet, order: &Order) -> Result<OrderCommand, Status> {
    check_order(sim.session(), rules, order)
        .expect("a valid argument")
        .map(|checked| checked.command)
}

#[test]
fn plan_orders_check_like_the_command_each_waypoint_gives() {
    let rules = rules();
    let (sim, [tank, other, _]) = arena(&rules);
    let cell = cell_ref(10, 12);
    let waypoint = OrderCommand::PlanWaypoint;
    let cases = [
        // A waypoint takes the command in `value`, with its target kind.
        (
            order(28, cell, 0, &[tank]),
            Ok(waypoint(WaypointCommand::Move(10, 12))),
        ),
        (
            order(28, cell, 4, &[tank]),
            Ok(waypoint(WaypointCommand::AttackMove(10, 12))),
        ),
        (
            order(28, cell, 5, &[tank]),
            Ok(waypoint(WaypointCommand::GuardArea(10, 12))),
        ),
        (
            order(28, other as i64, 5, &[tank]),
            Ok(waypoint(WaypointCommand::GuardObject(other))),
        ),
        (
            order(28, other as i64, 3, &[tank]),
            Ok(waypoint(WaypointCommand::Attack(other))),
        ),
        (
            order(28, other as i64, 25, &[tank]),
            Ok(waypoint(WaypointCommand::Enter(other))),
        ),
        (
            order(28, cell, 26, &[tank]),
            Ok(waypoint(WaypointCommand::Harvest(10, 12))),
        ),
        // Commands a waypoint does not give, or with no place for it.
        (order(28, cell, 2, &[tank]), Err(Status::Refused)),
        (order(28, cell, 9, &[tank]), Err(Status::Refused)),
        (order(28, cell, 28, &[tank]), Err(Status::Refused)),
        (order(28, cell, -1, &[tank]), Err(Status::Refused)),
        (order(28, cell, 1 << 40, &[tank]), Err(Status::Refused)),
        (order(28, 0, 5, &[tank]), Err(Status::Refused)),
        // The given command's own table row: Attack takes an object, Move
        // a cell, and both units.
        (order(28, cell, 3, &[tank]), Err(Status::Refused)),
        (order(28, other as i64, 0, &[tank]), Err(Status::Refused)),
        (order(28, cell, 0, &[]), Err(Status::Refused)),
        // Coordinates past the native cell-token bound refuse at issue time.
        (
            order(28, cell_ref(1000, 12), 0, &[tank]),
            Err(Status::Refused),
        ),
        (
            order(29, cell_ref(1000, 12), 0, &[tank]),
            Err(Status::Refused),
        ),
        // A connect names a planned waypoint's place, for units.
        (
            order(29, cell, 0, &[tank]),
            Ok(OrderCommand::PlanConnectCell(10, 12)),
        ),
        (
            order(29, other as i64, 0, &[tank]),
            Ok(OrderCommand::PlanConnectObject(other)),
        ),
        (order(29, 0, 0, &[tank]), Err(Status::Refused)),
        (order(29, cell, 0, &[]), Err(Status::Refused)),
        // A commit is the house's, with nothing else.
        (order(30, 0, 0, &[]), Ok(OrderCommand::PlanCommit)),
        (order(30, 0, 0, &[tank]), Err(Status::Refused)),
        (order(30, cell, 0, &[]), Err(Status::Refused)),
    ];
    for (given, expected) in cases {
        assert_eq!(checked(&sim, &rules, &given), expected, "{given:?}");
    }
    // A client module's player plans in Planning Mode itself.
    for kind in 28..=30 {
        let units: &[u64] = if kind == 30 { &[] } else { &[tank] };
        let status = check_client_order(
            sim.entities(),
            sim.session(),
            sim.houses(),
            &rules,
            super::super::house_ref(0),
            &order(kind, if kind == 30 { 0 } else { cell }, 0, units),
        )
        .expect("a valid argument");
        assert_eq!(status.map(|c| c.command), Err(Status::Unsupported));
    }
}

#[test]
fn plan_orders_become_the_players_planning_records() {
    let rules = rules();
    let (sim, [tank, other, _]) = arena(&rules);
    let owner = sim.houses().order()[0];
    let frame = sim.session().binary_frame() as i32;
    assert_eq!(
        house_planning_source(sim.session(), sim.houses(), owner),
        Some(0)
    );
    // Each edit's record, as the events read it: (number, actors, other, cell).
    let read = |command: &OrderCommand| {
        let edits = plan_edits(
            sim.entities(),
            sim.interner(),
            &rules,
            command,
            &[tank, other],
        )
        .expect("a Planning Mode order")
        .expect("its types exist");
        edits
            .iter()
            .map(|edit| {
                let record = encode_house_planning_record(
                    sim.entities(),
                    sim.session(),
                    sim.houses(),
                    owner,
                    edit,
                )
                .expect("the house's record");
                assert_eq!((record.house_id(), record.frame_stamp()), (0, frame));
                let request = command_request(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.interner(),
                    sim.session(),
                    sim.houses(),
                    sim.resolved_terrain(),
                    &rules,
                    &Command::PlanningRecord { record },
                )
                .expect("an 8.3 command");
                (request.number, request.actors, request.other, request.cell)
            })
            .collect::<Vec<_>>()
    };
    let waypoint = OrderCommand::PlanWaypoint(WaypointCommand::Move(10, 12));
    assert_eq!(
        read(&waypoint),
        [
            (28, vec![tank], 0, Some((10, 12))),
            (28, vec![other], 0, Some((10, 12))),
        ],
        "one append per unit, the waypoint its NavComAux"
    );
    let attack = OrderCommand::PlanWaypoint(WaypointCommand::Attack(other));
    assert_eq!(read(&attack)[0], (28, vec![tank], other, None));
    assert_eq!(
        read(&OrderCommand::PlanConnectCell(10, 12)),
        [
            (29, vec![tank], 0, Some((10, 12))),
            (29, vec![other], 0, Some((10, 12))),
        ]
    );
    assert_eq!(
        read(&OrderCommand::PlanConnectObject(other))[1],
        (29, vec![other], other, None)
    );
    assert_eq!(
        read(&OrderCommand::PlanCommit),
        [(30, vec![], 0, None)],
        "one commit for the house"
    );
    // Other orders are not Planning Mode edits; the given command alone
    // is an ordinary one.
    assert!(
        plan_edits(
            sim.entities(),
            sim.interner(),
            &rules,
            &OrderCommand::Move(1, 1),
            &[tank]
        )
        .is_none()
    );
    assert!(order_commands(sim.entities(), sim.interner(), &rules, &waypoint, &[tank]).is_none());
    // Dispatched Capture / Sabotage MegaMission legs also map to 17 / 18 so
    // `CommandAllowed` can inspect and veto them.
    for (mission, expected_number) in [(MissionType::Capture, 17), (MissionType::Sabotage, 18)] {
        let dispatched = Command::clicked_mission(tank, mission, TargetKind::Entity(other));
        let request = command_request(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.interner(),
            sim.session(),
            sim.houses(),
            sim.resolved_terrain(),
            &rules,
            &dispatched,
        )
        .expect("Capture/Sabotage MegaMission maps to 8.3 command");
        assert_eq!(
            (request.number, request.actors, request.other, request.cell),
            (expected_number, vec![tank], other, None)
        );
    }
}

#[test]
fn planning_mode_refuses_aircraft_and_mixed_paths_as_for_the_player() {
    let rules = rules();
    let (mut sim, [tank, other, aircraft]) = arena(&rules);
    let plan = |units: &[u64]| CheckedOrder {
        command: OrderCommand::PlanWaypoint(WaypointCommand::Move(10, 12)),
        units: units.to_vec(),
    };
    let connect = |units: &[u64]| CheckedOrder {
        command: OrderCommand::PlanConnectCell(10, 12),
        units: units.to_vec(),
    };
    let owner = sim.houses().order()[0];
    assert!(planning_admits(&sim, &rules, owner, &plan(&[tank, other])));
    // No Aircraft without Phobos ExtendedAircraftMissions, alone or in a group.
    assert!(!planning_admits(&sim, &rules, owner, &plan(&[aircraft])));
    assert!(!planning_admits(
        &sim,
        &rules,
        owner,
        &plan(&[tank, aircraft])
    ));
    assert!(!planning_admits(&sim, &rules, owner, &connect(&[aircraft])));
    assert!(planning_admits(&sim, &rules, owner, &connect(&[tank])));
    // Ordinary orders are not Planning Mode's.
    let moving = CheckedOrder {
        command: OrderCommand::Move(10, 12),
        units: vec![aircraft],
    };
    assert!(planning_admits(&sim, &rules, owner, &moving));
    // Units the house does not have drop out, as at execution.
    assert!(planning_admits(&sim, &rules, owner, &plan(&[tank, 0xdead])));
    // A unit on a path and one on none are a mixed selection for a waypoint.
    let edit = HousePlanningEdit::Waypoint(Command::Move {
        entity_id: tank,
        target_rx: 10,
        target_ry: 12,
    });
    let record =
        encode_house_planning_record(sim.entities(), sim.session(), sim.houses(), owner, &edit)
            .expect("the house's record");
    let applied = sim.apply_command_with_overlays(
        crate::sim::command::CommandSender::HouseOrder,
        owner,
        &Command::PlanningRecord { record },
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(applied, Ok(()), "the waypoint is appended");
    assert!(!planning_admits(&sim, &rules, owner, &plan(&[tank, other])));
    assert!(planning_admits(&sim, &rules, owner, &plan(&[tank])));
}

/// Applies one Planning Mode edit of the house as its command step does.
fn apply_edit(sim: &mut Simulation, rules: &RuleSet, edit: &HousePlanningEdit) {
    let owner = sim.houses().order()[0];
    let record =
        encode_house_planning_record(sim.entities(), sim.session(), sim.houses(), owner, edit)
            .expect("the house's record");
    let applied = sim.apply_command_with_overlays(
        crate::sim::command::CommandSender::HouseOrder,
        owner,
        &Command::PlanningRecord { record },
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(applied, Ok(()), "{edit:?}");
}

#[test]
fn a_plan_connect_executes_only_where_the_players_click_would_connect() {
    let rules = rules();
    let (mut sim, [tank, other, _]) = arena(&rules);
    let spare = sim
        .spawn_object("MTNK", "Russians", 4, 8, 0, &rules)
        .expect("a third tank");
    let owner = sim.houses().order()[0];
    // `tank` and `other` share the path A, B, C.
    let [a, b, c] = [(10u16, 12u16), (14, 12), (14, 16)];
    for (x, y) in [a, b, c] {
        for unit in [tank, other] {
            let command = Command::Move {
                entity_id: unit,
                target_rx: x,
                target_ry: y,
            };
            apply_edit(&mut sim, &rules, &HousePlanningEdit::Waypoint(command));
        }
    }
    // The house's connect order of `units` to the waypoint at `cell`, as
    // `take_due_orders` builds it: the actors it would execute for.
    let connect = |sim: &Simulation, units: &[u64], (x, y): (u16, u16)| {
        let target = MegaMissionTarget::Cell {
            x: x as i16,
            y: y as i16,
        };
        let order: Vec<CommandEnvelope> = units
            .iter()
            .map(|&actor| {
                let edit = HousePlanningEdit::Connect { actor, target };
                let record = encode_house_planning_record(
                    sim.entities(),
                    sim.session(),
                    sim.houses(),
                    owner,
                    &edit,
                )
                .expect("the house's record");
                CommandEnvelope::new(owner, 0, Command::PlanningRecord { record })
            })
            .collect();
        sim.house_connect_group(&order)
            .expect("a connect order")
            .map(|widened| {
                let mut actors: Vec<u64> = widened
                    .iter()
                    .flat_map(|command| {
                        command_request(
                            sim.playfield_bounds(),
                            sim.playfield_size_height(),
                            sim.interner(),
                            sim.session(),
                            sim.houses(),
                            sim.resolved_terrain(),
                            &rules,
                            &command.payload,
                        )
                        .filter(|request| request.number == 29)
                        .map_or_else(Vec::new, |request| request.actors)
                    })
                    .collect();
                actors.sort_unstable();
                actors
            })
    };
    // 63AC70: no waypoint there, the path's last or second-to-last.
    assert_eq!(connect(&sim, &[tank], (20, 20)), Err(()));
    assert_eq!(connect(&sim, &[tank], c), Err(()));
    assert_eq!(connect(&sim, &[tank], b), Err(()));
    // A loop on the first waypoint is the whole group's (0x0063AD50).
    let mut group = vec![tank, other];
    group.sort_unstable();
    assert_eq!(connect(&sim, &[tank], a), Ok(group));
    // A unit with no path joins; one with a path cannot join another.
    assert_eq!(connect(&sim, &[spare], a), Ok(vec![spare]));
    // If `spare` joins mid-path at B (sharing tail C without having A on its
    // own path), widening `[tank]` includes `spare` and must refuse looping
    // back to A instead of corrupting `spare`'s path.
    let target_b = MegaMissionTarget::Cell {
        x: b.0 as i16,
        y: b.1 as i16,
    };
    apply_edit(
        &mut sim,
        &rules,
        &HousePlanningEdit::Connect {
            actor: spare,
            target: target_b,
        },
    );
    assert_eq!(connect(&sim, &[tank], a), Err(()));
    assert_eq!(
        sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::HouseOrder,
            owner,
            &Command::Stop { entity_id: spare },
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        Ok(())
    );
    // Once looped, a unit's path (and its widened tail group) takes no other connect.
    let target = MegaMissionTarget::Cell {
        x: a.0 as i16,
        y: a.1 as i16,
    };
    apply_edit(
        &mut sim,
        &rules,
        &HousePlanningEdit::Connect {
            actor: tank,
            target,
        },
    );
    assert_eq!(connect(&sim, &[tank], a), Err(()));
    assert_eq!(connect(&sim, &[spare, tank], a), Err(()));
    // `other` shares tail C with already-looped `tank`, so widening `[other]`
    // includes `tank` and refuses instead of re-connecting `tank`.
    assert_eq!(connect(&sim, &[other], a), Err(()));
    // Other orders are not connects.
    let waypoint = encode_house_planning_record(
        sim.entities(),
        sim.session(),
        sim.houses(),
        owner,
        &HousePlanningEdit::Waypoint(Command::Move {
            entity_id: spare,
            target_rx: 3,
            target_ry: 3,
        }),
    )
    .expect("the house's record");
    let order = [CommandEnvelope::new(
        owner,
        0,
        Command::PlanningRecord { record: waypoint },
    )];
    assert!(sim.house_connect_group(&order).is_none());
}

#[test]
fn queue_order_refuses_campaign_player_control_house() {
    let rules = rules();
    let (mut sim, [tank, ..]) = arena(&rules);
    let owner = sim.houses().order()[0];
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .expect("computer house")
        .set_player_control_for_test(true);
    let mut frame_effects = FrameEffects::default();
    let mut rng = crate::sim::rng::SimRng::new(1);
    let mut orders = Vec::new();
    let mut host = Host {
        sim: &mut sim,
        rules: &rules,
        overlay_registry: None,
        frame_effects: &mut frame_effects,
        rng: &mut rng,
        source: ModuleSource::Map,
        name: None,
        orders: &mut orders,
        rules_ini: None,
    };
    let status = host
        .queue_order(
            super::super::house_ref(0),
            &order(28, cell_ref(10, 12), 0, &[tank]),
        )
        .expect("valid arguments");
    assert_eq!(status, Status::Refused);
    assert!(orders.is_empty());
}

#[test]
fn commanded_issuer_distinguishes_player_and_house_order_senders() {
    let rules = rules();
    let (mut sim, [tank, other, _]) = arena(&rules);
    sim.set_client_event_forwarding(true);
    let owner = sim.houses().order()[0];
    let mut effects = FrameEffects::default();
    let player_cmd = CommandEnvelope::new(
        owner,
        0,
        Command::Move {
            entity_id: tank,
            target_rx: 10,
            target_ry: 12,
        },
    );
    let module_cmd = CommandEnvelope::new(
        owner,
        0,
        Command::Move {
            entity_id: other,
            target_rx: 12,
            target_ry: 14,
        },
    );
    sim.raise_module_command_outcome_impl(
        &rules,
        &mut effects,
        CommandSender::Player(None),
        &player_cmd,
        Ok(()),
    );
    sim.raise_module_command_outcome_impl(
        &rules,
        &mut effects,
        CommandSender::HouseOrder,
        &module_cmd,
        Ok(()),
    );
    sim.raise_module_command_outcome_impl(
        &rules,
        &mut effects,
        CommandSender::HouseOrder,
        &module_cmd,
        Err(CommandRefusal::Other),
    );

    let outbox = sim.take_client_outbox();
    assert_eq!(outbox.sim_events.len(), 3);
    let field_i32 = |record: &[u8; 120], at: usize| {
        i32::from_le_bytes(record[at..at + 4].try_into().unwrap())
    };
    let field_i64 = |record: &[u8; 120], at: usize| {
        i64::from_le_bytes(record[at..at + 8].try_into().unwrap())
    };
    // Player-stream command -> Commanded with id == PLAYER (0).
    assert_eq!(field_i32(&outbox.sim_events[0].record, 4), EVENT_COMMANDED);
    assert_eq!(field_i64(&outbox.sim_events[0].record, 24), tank as i64);
    assert_eq!(
        field_i32(&outbox.sim_events[0].record, 88),
        command_issuer::PLAYER
    );
    // Simulation/bot house order -> Commanded with id == SIM_MODULE (2).
    assert_eq!(field_i32(&outbox.sim_events[1].record, 4), EVENT_COMMANDED);
    assert_eq!(field_i64(&outbox.sim_events[1].record, 24), other as i64);
    assert_eq!(
        field_i32(&outbox.sim_events[1].record, 88),
        command_issuer::SIM_MODULE
    );
    // Unit OrderRefused keeps id == -1.
    assert_eq!(
        field_i32(&outbox.sim_events[2].record, 4),
        EVENT_ORDER_REFUSED
    );
    assert_eq!(field_i32(&outbox.sim_events[2].record, 88), -1);
}

/// Bots can act out of seat order in one frame, as their triggers fire in the
/// order they were raised. Their orders still go out seat by seat.
#[test]
fn recorded_bots_play_back_in_any_seat_order() {
    use crate::sim::ext_state::recorded::{BotOperation, RecordedBotInput};
    let rules = rules();
    let (mut sim, [tank, other, _]) = arena(&rules);
    // Russians and Americans, each played by a bot.
    let americans = sim.interner().get("Americans").unwrap();
    let americans = sim.houses_mut_for_test().get_mut(&americans).unwrap();
    americans.set_is_human_for_test(false);
    americans.set_player_control_for_test(false);
    let claims = sim.ext_modules_mut().claims_mut_for_test();
    assert!(claims.seat_bot_for_test(0, 1) && claims.seat_bot_for_test(1, 2));
    let input = |seat: u8, unit: u64| RecordedBotInput {
        seat,
        operation: BotOperation::Order {
            house: crate::sim::ext_modules::house_ref(usize::from(seat) - 1),
            // Stop.
            kind: 2,
            target: 0,
            value: 0,
            units: vec![unit as i64],
        },
    };
    let stop = |seat| RecordedBotInput {
        seat,
        operation: BotOperation::Stop {
            reason: "backlog".into(),
        },
    };
    let roster = [
        (1, "a".to_owned()),
        (2, "b".to_owned()),
        (3, "c".to_owned()),
    ];
    let bots = sim.ext_modules_mut().recorded_bots_mut();
    bots.reserve_for_test(&roster);
    bots.queue(&[stop(3), input(2, other), input(1, tank)])
        .unwrap();
    crate::sim::ext_modules::recorded::deliver(
        &mut sim,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    let bots = sim.ext_modules_mut().recorded_bots_mut();
    bots.check().unwrap();
    assert_eq!(bots.stopped(), [3]);
    let units: Vec<_> = bots
        .waiting_orders()
        .iter()
        .map(|o| o.units.clone())
        .collect();
    assert_eq!(units, [vec![tank], vec![other]]);
}
