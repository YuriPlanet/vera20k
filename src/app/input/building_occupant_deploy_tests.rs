//! Stock retail absorber entry followed by the existing window-independent
//! selection/D-command producer. Arena/session/visibility are supplied inputs;
//! this does not execute a window message, physical key or native whole tick.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::command::CommandEnvelope;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::{FrameEffects, TickLane};

fn retail_occupant_runtime(seed: u64) -> Option<SimRuntime> {
    let mut retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "Hills.mmx",
        &IniFile::from_str(""),
    )?;
    let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    let roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&retail.rules);
    retail
        .rules
        .bind_anim_class_assets(&roots, &assets, theater.extension, "TEMPERATE");
    retail
        .rules
        .bind_effect_assets(&assets, theater.extension, "TEMPERATE");
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    for name in ["Americans", "Russians"] {
        let house = sim.interner().get(name).unwrap();
        sim.houses_mut_for_test()
            .get_mut(&house)
            .unwrap()
            .set_current_iq_for_test(0);
        sim.fog_mut_for_test().reveal_all_for_owner(house);
    }
    let terrain_template = sim.resolved_terrain().cloned();
    Some(SimRuntime {
        simulation: sim,
        resources: SimResources {
            rules,
            terrain_template,
        }
        .into(),
    })
}

fn issue(runtime: &mut SimRuntime, payload: Command) {
    let sim = &mut runtime.simulation;
    let owner = sim.session().current_house().unwrap();
    let envelope = super::super::commands::encode_ordinary_local_command(
        sim,
        CommandEnvelope::new(owner, sim.session().tick() + 1, payload),
    )
    .expect("the ordinary command has a native record");
    assert!(
        sim.issue_local_command(envelope),
        "the actual native queue admits the order"
    );
}
fn step(runtime: &mut SimRuntime) -> crate::sim::world::TickResult {
    let due = runtime.simulation.take_due_commands();
    let output = runtime
        .advance_frame(&due, 33, TickLane::Ordinary, &mut FrameEffects::default())
        .expect("ordinary retail garrison frame");
    assert!(output.tick.frame_committed);
    output.tick
}

#[test]
fn a_second_player_controlled_campaign_house_can_empty_its_garrison() {
    use crate::app::input::context_order::{OrderModifier, self_click_command};
    use crate::app::input::cursor::capability_cursor_for_hover;
    use crate::app::input::entity_pick::hover_object_by_id;
    use crate::app::types::{CursorFeedbackKind, HoverTargetKind};
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    let Some(mut runtime) = retail_occupant_runtime(5606) else {
        return;
    };
    let sim = &mut runtime.simulation;
    let rules = &runtime.resources.rules;
    let player = sim.session().current_house().unwrap();
    let second = sim.interner().get("Russians").unwrap();
    let neutral = sim.intern("Neutral");
    let mut civilian = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    civilian.make_multiplay_passive();
    sim.register_house(civilian);
    sim.session_mut_for_test().set_game_mode(Campaign);
    let house = sim
        .spawn_object("CAHSE01", "Neutral", 16, 14, 0, rules)
        .unwrap();
    let gi = sim
        .spawn_object("E1", "Russians", 12, 14, 0, rules)
        .unwrap();
    assert!(
        crate::sim::passenger::add_garrison_occupant(
            sim,
            rules,
            gi,
            house,
            None,
            &mut FrameEffects::default()
        )
        .unwrap()
    );
    for _ in 0..30 {
        step(&mut runtime);
        if runtime.simulation.entities().get(house).unwrap().owner() == second {
            break;
        }
    }
    let sim = &mut runtime.simulation;
    let resources = runtime.resources.clone();
    let rules = &resources.rules;
    assert_eq!(sim.entities().get(house).unwrap().owner(), second);
    let check = |sim: &crate::sim::world::Simulation, allowed: bool| {
        let hover = hover_object_by_id(sim, house, sim.interner().resolve(player))
            .and_then(|object| object.techno())
            .unwrap();
        let clicked = self_click_command(sim, rules, None, player, &[house], Some(&hover), false);
        let cursor = capability_cursor_for_hover(
            sim,
            &[house],
            Some(house),
            &hover,
            Some(rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        );
        assert_eq!(cursor == CursorFeedbackKind::Deploy, allowed);
        assert_eq!(
            clicked,
            allowed.then_some(Command::UnloadPassengers {
                transport_id: house
            })
        );
        let key = deploy_key_commands(sim, Some(rules), &[house], Some(player));
        if allowed {
            assert_eq!(key, [Command::DeployMcv { entity_id: house }]);
        } else {
            assert!(key.is_empty());
        }
        hover.kind
    };
    check(sim, false);
    sim.house_alliances_mut_for_test()
        .entry("AMERICANS".into())
        .or_default()
        .insert("RUSSIANS".into());
    check(sim, false);
    sim.houses_mut_for_test()
        .get_mut(&second)
        .unwrap()
        .set_player_control_for_test(true);
    sim.session_mut_for_test().set_game_mode(Skirmish);
    check(sim, false);
    sim.session_mut_for_test().set_game_mode(Campaign);
    assert_eq!(check(sim, true), HoverTargetKind::FriendlyStructure);
    let record = sim.encode_deploy_record(player, house).unwrap();
    let occupied = sim.clone();
    let verify_exit = |runtime: &mut SimRuntime| {
        for _ in 0..240 {
            step(runtime);
            if !runtime.simulation.entities().status(gi).unwrap().in_limbo() {
                break;
            }
        }
        let (infantry, status) = runtime.simulation.entities().get_with_status(gi).unwrap();
        assert!(!status.in_limbo());
        assert!(!runtime
            .simulation
            .entities()
            .passenger_role(gi)
            .is_inside_transport());
        assert_eq!(infantry.owner(), second);
    };
    issue(&mut runtime, Command::SynchronizedRecord { record });
    verify_exit(&mut runtime);

    for outgoing_ally in [true, false] {
        runtime.replace_simulation(occupied.clone());
        let sim = &mut runtime.simulation;
        if !outgoing_ally {
            let alliances = sim.house_alliances_mut_for_test();
            alliances.get_mut("AMERICANS").unwrap().remove("RUSSIANS");
            alliances
                .entry("RUSSIANS".into())
                .or_default()
                .insert("AMERICANS".into());
            assert_eq!(check(sim, true), HoverTargetKind::EnemyStructure);
        }
        runtime = queue_object_click(runtime, house, (16, 14));
        verify_exit(&mut runtime);
    }
}

#[test]
fn a_second_player_controlled_campaign_house_can_deploy_its_own_units() {
    use crate::app::input::context_order::{OrderModifier, self_click_command};
    use crate::app::input::cursor::capability_cursor_for_hover;
    use crate::app::input::entity_pick::hover_object_by_id;
    use crate::app::types::{CursorFeedbackKind, HoverTargetKind};
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    let Some(mut runtime) = retail_occupant_runtime(5608) else {
        return;
    };
    let sim = &mut runtime.simulation;
    let rules = &runtime.resources.rules;
    let player = sim.session().current_house().unwrap();
    let second = sim.interner().get("Russians").unwrap();
    sim.session_mut_for_test().set_game_mode(Campaign);
    let mcv = sim
        .spawn_object("AMCV", "Russians", 12, 12, 0, rules)
        .unwrap();
    let ggi = sim
        .spawn_object("GGI", "Russians", 18, 12, 0, rules)
        .unwrap();
    let check = |sim: &crate::sim::world::Simulation,
                 id: u64,
                 expected: Command,
                 allowed: bool|
     -> HoverTargetKind {
        let hover = hover_object_by_id(sim, id, sim.interner().resolve(player))
            .and_then(|object| object.techno())
            .unwrap();
        let clicked = self_click_command(sim, rules, None, player, &[id], Some(&hover), false);
        let cursor = capability_cursor_for_hover(
            sim,
            &[id],
            Some(id),
            &hover,
            Some(rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        );
        assert_eq!(cursor == CursorFeedbackKind::Deploy, allowed);
        assert_eq!(clicked, allowed.then(|| expected.clone()));
        let key = deploy_key_commands(sim, Some(rules), &[id], Some(player));
        if allowed {
            assert_eq!(key, [expected]);
        } else {
            assert!(key.is_empty());
        }
        hover.kind
    };
    let mcv_deploy = Command::DeployMcv { entity_id: mcv };
    let ggi_deploy = Command::ToggleInfantryDeploy { entity_id: ggi };
    check(sim, mcv, mcv_deploy.clone(), false);
    check(sim, ggi, ggi_deploy.clone(), false);
    sim.house_alliances_mut_for_test()
        .entry("AMERICANS".into())
        .or_default()
        .insert("RUSSIANS".into());
    check(sim, mcv, mcv_deploy.clone(), false);
    check(sim, ggi, ggi_deploy.clone(), false);
    sim.houses_mut_for_test()
        .get_mut(&second)
        .unwrap()
        .set_player_control_for_test(true);
    sim.session_mut_for_test().set_game_mode(Skirmish);
    check(sim, mcv, mcv_deploy.clone(), false);
    check(sim, ggi, ggi_deploy.clone(), false);
    sim.session_mut_for_test().set_game_mode(Campaign);
    assert_eq!(
        check(sim, mcv, mcv_deploy.clone(), true),
        HoverTargetKind::FriendlyUnit
    );
    check(sim, ggi, ggi_deploy.clone(), true);

    // Without an outgoing alliance, the second PlayerControl house still deploys
    // and Planning Mode still answers NoDeploy on self-hover/click.
    sim.house_alliances_mut_for_test()
        .get_mut("AMERICANS")
        .unwrap()
        .remove("RUSSIANS");
    assert_eq!(
        check(sim, mcv, mcv_deploy, true),
        HoverTargetKind::EnemyUnit
    );
    assert_eq!(
        check(sim, ggi, ggi_deploy, true),
        HoverTargetKind::EnemyUnit
    );
    for id in [mcv, ggi] {
        let hover = hover_object_by_id(sim, id, sim.interner().resolve(player))
            .and_then(|object| object.techno())
            .unwrap();
        assert_eq!(
            self_click_command(sim, rules, None, player, &[id], Some(&hover), true),
            None
        );
        assert!(crate::app::input::context_order::self_answers_no_deploy(
            sim,
            rules,
            None,
            player,
            &[id],
            &hover,
            true,
        ));
        assert_eq!(
            capability_cursor_for_hover(
                sim,
                &[id],
                Some(id),
                &hover,
                Some(rules),
                None,
                OrderModifier::Normal,
                false,
                true,
                &mut Default::default(),
            ),
            CursorFeedbackKind::NoDeploy
        );
    }

    // End-to-end click deploys the second PlayerControl house's GGI.
    runtime = queue_object_click(runtime, ggi, (18, 12));
    for _ in 0..32 {
        step(&mut runtime);
        if runtime
            .simulation
            .entities()
            .get(ggi)
            .is_some_and(|entity| entity.infantry_deploy_doing())
        {
            break;
        }
    }
    assert!(
        runtime
            .simulation
            .entities()
            .get(ggi)
            .unwrap()
            .infantry_deploy_doing()
    );
}

#[test]
fn a_second_player_controlled_campaign_house_distinguishes_self_click_from_the_deploy_key() {
    use crate::app::input::context_order::{
        OrderModifier, self_answers_no_deploy, self_click_command,
    };
    use crate::app::input::cursor::capability_cursor_for_hover;
    use crate::app::input::entity_pick::hover_object_by_id;
    use crate::app::types::CursorFeedbackKind;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    let Some(mut runtime) = retail_occupant_runtime(5609) else {
        return;
    };
    let resources = runtime.resources.clone();
    let rules = &resources.rules;
    let player = runtime.simulation.session().current_house().unwrap();
    let second = runtime.simulation.interner().get("Russians").unwrap();
    runtime.simulation.session_mut_for_test().set_game_mode(Campaign);
    runtime
        .simulation
        .houses_mut_for_test()
        .get_mut(&second)
        .unwrap()
        .set_player_control_for_test(true);

    let fv = runtime
        .simulation
        .spawn_object("FV", "Russians", 10, 10, 0, rules)
        .unwrap();
    let yuri = runtime
        .simulation
        .spawn_object("YURI", "Russians", 24, 24, 0, rules)
        .unwrap();
    let ivan = runtime
        .simulation
        .spawn_object("IVAN", "Russians", 16, 10, 0, rules)
        .unwrap();
    let reactor = runtime
        .simulation
        .spawn_object_with_map_overlays("YAPOWR", "Russians", 10, 20, 0, rules)
        .unwrap();
    let init = runtime
        .simulation
        .spawn_object("INIT", "Russians", 12, 20, 0, rules)
        .unwrap();
    let mut cargo = PassengerCargo::new(5, 0.0);
    cargo.board_forced_chain(&[(init, 1.0)]);
    runtime
        .simulation
        .substrate
        .entities
        .set_passenger_role_for_test(reactor, PassengerRole::transport(cargo));

    // Empty transport answers NoDeploy in Campaign, not in Skirmish.
    let fv_hover = hover_object_by_id(
        &runtime.simulation,
        fv,
        runtime.simulation.interner().resolve(player),
    )
    .and_then(|object| object.techno())
    .unwrap();
    assert_eq!(
        self_click_command(&runtime.simulation, rules, None, player, &[fv], Some(&fv_hover), false),
        None
    );
    assert!(self_answers_no_deploy(
        &runtime.simulation,
        rules,
        None,
        player,
        &[fv],
        &fv_hover,
        false,
    ));
    assert_eq!(
        capability_cursor_for_hover(
            &runtime.simulation,
            &[fv],
            Some(fv),
            &fv_hover,
            Some(rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ),
        CursorFeedbackKind::NoDeploy
    );
    runtime.simulation.session_mut_for_test().set_game_mode(Skirmish);
    assert!(!self_answers_no_deploy(
        &runtime.simulation,
        rules,
        None,
        player,
        &[fv],
        &fv_hover,
        false,
    ));
    runtime.simulation.session_mut_for_test().set_game_mode(Campaign);

    // A controlled Bio Reactor unloads on self-click. The deploy key is for garrisons.
    let reactor_hover = hover_object_by_id(
        &runtime.simulation,
        reactor,
        runtime.simulation.interner().resolve(player),
    )
    .and_then(|object| object.techno())
    .unwrap();
    assert_eq!(
        self_click_command(
            &runtime.simulation,
            rules,
            None,
            player,
            &[reactor],
            Some(&reactor_hover),
            false,
        ),
        Some(Command::UnloadPassengers { transport_id: reactor })
    );
    assert!(deploy_key_commands(&runtime.simulation, Some(rules), &[reactor], Some(player)).is_empty());

    // Deployed UndeployDelay > -1 infantry (YURI) answers NoDeploy on self-click.
    assert!(runtime.simulation.apply_command(
        "Russians",
        &Command::ToggleInfantryDeploy { entity_id: yuri },
        Some(rules),
    ));
    for _ in 0..32 {
        step(&mut runtime);
        if runtime
            .simulation
            .entities()
            .get(yuri)
            .is_some_and(|entity| entity.infantry_deploy_doing())
        {
            break;
        }
    }
    assert!(
        runtime
            .simulation
            .entities()
            .get(yuri)
            .unwrap()
            .infantry_deploy_doing()
    );
    let yuri_hover = hover_object_by_id(
        &runtime.simulation,
        yuri,
        runtime.simulation.interner().resolve(player),
    )
    .and_then(|object| object.techno())
    .unwrap();
    assert_eq!(
        self_click_command(
            &runtime.simulation,
            rules,
            None,
            player,
            &[yuri],
            Some(&yuri_hover),
            false,
        ),
        None
    );
    assert!(self_answers_no_deploy(
        &runtime.simulation,
        rules,
        None,
        player,
        &[yuri],
        &yuri_hover,
        false,
    ));
    assert_eq!(
        capability_cursor_for_hover(
            &runtime.simulation,
            &[yuri],
            Some(yuri),
            &yuri_hover,
            Some(rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ),
        CursorFeedbackKind::NoDeploy
    );

    // Lone Crazy Ivan clicking himself does not bomb himself.
    runtime = queue_object_click(runtime, ivan, (16, 10));
    for _ in 0..20 {
        step(&mut runtime);
    }
    assert!(!runtime.simulation.has_bomb(ivan));
}

#[test]
fn a_second_player_controlled_campaign_house_can_empty_its_loaded_transport() {
    use crate::app::input::context_order::{OrderModifier, self_click_command};
    use crate::app::input::cursor::capability_cursor_for_hover;
    use crate::app::input::entity_pick::hover_object_by_id;
    use crate::app::types::{CursorFeedbackKind, HoverTargetKind};
    use crate::sim::passenger::BoardingArm;
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    let Some(mut runtime) = retail_occupant_runtime(5607) else {
        return;
    };
    let resources = runtime.resources.clone();
    let rules = &resources.rules;
    let sim = &mut runtime.simulation;
    let player = sim.session().current_house().unwrap();
    let second = sim.interner().get("Russians").unwrap();
    sim.session_mut_for_test().set_game_mode(Campaign);
    let transport = sim
        .spawn_object("FV", "Russians", 12, 14, 0, rules)
        .unwrap();
    let capacity = sim
        .interner()
        .object_type(sim.entities().get(transport).unwrap().type_ref(), rules)
        .unwrap()
        .passengers as u32;
    assert!(capacity > 0, "the fixture transport holds passengers");
    let passenger = sim
        .spawn_object("E1", "Russians", 13, 14, 0, rules)
        .unwrap();
    assert!(crate::sim::passenger::board_passenger(
        sim,
        rules,
        passenger,
        transport,
        BoardingArm::InfantryTransport,
        None,
        &mut FrameEffects::default(),
    ));
    let check = |sim: &crate::sim::world::Simulation, allowed: bool| {
        let hover = hover_object_by_id(sim, transport, sim.interner().resolve(player))
            .and_then(|object| object.techno())
            .unwrap();
        let clicked =
            self_click_command(sim, rules, None, player, &[transport], Some(&hover), false);
        let cursor = capability_cursor_for_hover(
            sim,
            &[transport],
            Some(transport),
            &hover,
            Some(rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        );
        assert_eq!(cursor == CursorFeedbackKind::Deploy, allowed);
        assert_eq!(
            clicked,
            allowed.then_some(Command::UnloadPassengers {
                transport_id: transport
            })
        );
        let key = deploy_key_commands(sim, Some(rules), &[transport], Some(player));
        if allowed {
            assert_eq!(
                key,
                [Command::DeployMcv {
                    entity_id: transport
                }]
            );
        } else {
            assert!(key.is_empty());
        }
        hover.kind
    };
    check(sim, false);
    sim.house_alliances_mut_for_test()
        .entry("AMERICANS".into())
        .or_default()
        .insert("RUSSIANS".into());
    check(sim, false);
    sim.houses_mut_for_test()
        .get_mut(&second)
        .unwrap()
        .set_player_control_for_test(true);
    sim.session_mut_for_test().set_game_mode(Skirmish);
    check(sim, false);
    sim.session_mut_for_test().set_game_mode(Campaign);
    assert_eq!(check(sim, true), HoverTargetKind::FriendlyUnit);
    sim.house_alliances_mut_for_test()
        .get_mut("AMERICANS")
        .unwrap()
        .remove("RUSSIANS");
    assert_eq!(check(sim, true), HoverTargetKind::EnemyUnit);

    runtime = queue_object_click(runtime, transport, (12, 14));
    for _ in 0..240 {
        if !runtime
            .simulation
            .entities()
            .status(passenger)
            .unwrap()
            .in_limbo()
        {
            break;
        }
        step(&mut runtime);
    }
    let (infantry, status) = runtime.simulation.entities().get_with_status(passenger).unwrap();
    assert!(!status.in_limbo());
    assert!(!runtime
        .simulation
        .entities()
        .passenger_role(passenger)
        .is_inside_transport());
    assert_eq!(infantry.owner(), second);
}

#[test]
fn a_second_player_controlled_campaign_house_can_empty_its_loaded_aircraft() {
    use crate::app::input::context_order::{OrderModifier, self_click_command};
    use crate::app::input::cursor::capability_cursor_for_hover;
    use crate::app::input::entity_pick::hover_object_by_id;
    use crate::app::types::{CursorFeedbackKind, HoverTargetKind};
    use crate::map::entities::EntityCategory;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    let Some(mut runtime) = retail_occupant_runtime(5608) else {
        return;
    };
    // Stock `[AircraftTypes]` entries have `Passengers=0`; a mod can set it,
    // and AircraftClass::What_Action_OnObject (`0x00417CC0`) answers self
    // unload for that type's loaded hold.
    let mut rules = runtime.resources.rules.clone();
    rules.object_mut_for_test("ORCA").unwrap().passengers = 1;
    let sim = &mut runtime.simulation;
    let player = sim.session().current_house().unwrap();
    let second = sim.interner().get("Russians").unwrap();
    sim.session_mut_for_test().set_game_mode(Campaign);
    let aircraft = sim.spawn_object("ORCA", "Russians", 12, 14, 0, &rules).unwrap();
    assert_eq!(
        sim.entities().get(aircraft).unwrap().category(),
        EntityCategory::Aircraft
    );
    let mut cargo = PassengerCargo::new(1, 0.0);
    cargo.board_forced_chain(&[(999, 1.0)]);
    sim.substrate
        .entities
        .set_passenger_role_for_test(aircraft, PassengerRole::transport(cargo));
    let check = |sim: &crate::sim::world::Simulation, allowed: bool| {
        let hover = hover_object_by_id(sim, aircraft, sim.interner().resolve(player))
            .and_then(|object| object.techno())
            .unwrap();
        let clicked =
            self_click_command(sim, &rules, None, player, &[aircraft], Some(&hover), false);
        let cursor = capability_cursor_for_hover(
            sim,
            &[aircraft],
            Some(aircraft),
            &hover,
            Some(&rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        );
        assert_eq!(cursor == CursorFeedbackKind::Deploy, allowed);
        assert_eq!(
            clicked,
            allowed.then_some(Command::UnloadPassengers {
                transport_id: aircraft
            })
        );
        let key = deploy_key_commands(sim, Some(&rules), &[aircraft], Some(player));
        if allowed {
            assert_eq!(
                key,
                [Command::UnloadPassengers {
                    transport_id: aircraft
                }]
            );
        } else {
            assert!(key.is_empty());
        }
        hover.kind
    };
    check(sim, false);
    sim.houses_mut_for_test()
        .get_mut(&second)
        .unwrap()
        .set_player_control_for_test(true);
    sim.session_mut_for_test().set_game_mode(Skirmish);
    check(sim, false);
    sim.session_mut_for_test().set_game_mode(Campaign);
    assert_eq!(check(sim, true), HoverTargetKind::EnemyUnit);
}

#[test]
fn a_second_player_controlled_campaign_house_can_disarm_a_bomb_for_the_player() {
    use crate::app::input::context_order::OrderModifier;
    use crate::app::input::cursor::{capability_cursor_for_hover, cursor_id_for_feedback};
    use crate::app::input::entity_pick::hover_object_by_id;
    use crate::app::types::CursorId;
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    let Some(mut runtime) = retail_occupant_runtime(5608) else {
        return;
    };
    let sim = &mut runtime.simulation;
    let rules = &runtime.resources.rules;
    let player = sim.session().current_house().unwrap();
    let second = sim.interner().get("Russians").unwrap();
    let enemy = sim.intern("Confederation");
    sim.register_house(HouseState::new(enemy, 1, None, false, 0, 10));
    sim.session_mut_for_test().set_game_mode(Campaign);
    let tank = sim
        .spawn_object("MTNK", "Americans", 16, 14, 0, rules)
        .unwrap();
    let engineer = sim
        .spawn_object("SENGINEER", "Russians", 15, 14, 0, rules)
        .unwrap();
    let ivan = sim
        .spawn_object("IVAN", "Confederation", 24, 14, 0, rules)
        .unwrap();
    for (from, to) in [("AMERICANS", "RUSSIANS"), ("RUSSIANS", "AMERICANS")] {
        sim.house_alliances_mut_for_test()
            .entry(from.into())
            .or_default()
            .insert(to.into());
    }
    sim.bomb_attach_for_test(ivan, Some(tank), rules);
    sim.bomb_list_update_for_test(rules);
    sim.bomb_list_update_for_test(rules);
    assert!(!sim.bomb_seen_by(tank, player), "ordinary ally");
    sim.houses_mut_for_test()
        .get_mut(&second)
        .unwrap()
        .set_player_control_for_test(true);
    sim.session_mut_for_test().set_game_mode(Skirmish);
    assert!(!sim.bomb_seen_by(tank, player), "independent seats");
    sim.session_mut_for_test().set_game_mode(Campaign);
    assert!(sim.control_projection().can_order(second));
    let hover = hover_object_by_id(sim, tank, "Americans")
        .unwrap()
        .techno()
        .unwrap();
    let cursor = capability_cursor_for_hover(
        sim,
        &[engineer],
        Some(engineer),
        &hover,
        Some(rules),
        Some(rules.overlay_registry()),
        OrderModifier::Normal,
        false,
        false,
        &mut Default::default(),
    );
    assert_eq!(cursor_id_for_feedback(cursor), Some(CursorId::Disarm));
    assert!(sim.bomb_seen_by(tank, player), "the player's clock");
    runtime = queue_target_click(runtime, engineer, tank, (16, 14));
    for _ in 0..60 {
        step(&mut runtime);
        if !runtime.simulation.has_bomb(tank) {
            break;
        }
    }
    assert!(
        !runtime.simulation.has_bomb(tank),
        "the selected Engineer defused the tank"
    );
    assert!(runtime.simulation.entities().get(tank).is_some());
}

fn queue_object_click(runtime: SimRuntime, object: u64, cell: (u16, u16)) -> SimRuntime {
    queue_target_click(runtime, object, object, cell)
}

/// Enter the shared tactical dispatch with a radar hit so the simulation
/// supplies the hover identity and alliance classification, without a GPU.
fn queue_target_click(
    runtime: SimRuntime,
    selected: u64,
    object: u64,
    cell: (u16, u16),
) -> SimRuntime {
    use crate::app::input::commands::CommandBus;
    use crate::app::input::context_order::{
        ContextClick, ContextOrderTarget, try_queue_context_order,
    };
    use crate::app::input::messages::MessageEnv;
    use crate::app::input::state::MatchInputState;
    use crate::app::match_runtime::sim_host::SimHost;
    use crate::app::presentation::sidebar_surface::MessageLaneView;
    use crate::app::shell_rules::{RulesSource, ShellRules};
    use crate::render::radar::NativeRadarInputTarget;

    let mut host = SimHost::without_drivers_for_test();
    host.install(Some(runtime));
    let mut input = MatchInputState::new(Default::default());
    input.replace_selection_order(vec![selected], true);
    let mut bus = CommandBus {
        sim_runtime: &mut host,
        match_diagnostics: &Default::default(),
        live_network: None,
        messages: &mut Default::default(),
        message_env: MessageEnv {
            bit_font: &crate::render::bit_font::tests::make_test_font(&[], 4),
            rules_source: RulesSource::MatchThenShell,
            shell_rules: &ShellRules::new(None),
            house_colors: &Default::default(),
            now_ms: 0,
            replay_playback: false,
            lane: MessageLaneView {
                x: 0,
                y: 0,
                width: 640,
                typing: false,
            },
            detailed_eva_text: false,
            campaign_faction_colors: false,
            chat_box: None,
            chat_box_top_left: Default::default(),
        },
    };
    let click = try_queue_context_order(
        &crate::app::config::Config::new(None),
        &mut input,
        &Default::default(),
        false,
        &mut bus,
        &mut Default::default(),
        &mut Default::default(),
        &crate::app::strings::Strings::new(None),
        &mut Default::default(),
        ContextOrderTarget::Radar(NativeRadarInputTarget {
            cell,
            tracker_hit: Some(object),
        }),
        false,
    );
    assert_eq!(click, ContextClick::Consumed);
    host.take_runtime().unwrap()
}

#[test]
fn deploy_key_on_a_selected_loaded_bio_reactor_does_not_unload_absorber_cargo() {
    let Some(mut runtime) = retail_occupant_runtime(0x730af0) else {
        return;
    };
    let reactor_type = runtime.resources.rules.object("YAPOWR").unwrap();
    assert!(reactor_type.infantry_absorb);
    assert!(!reactor_type.can_be_occupied);
    let owner = runtime.simulation.interner().get("Americans").unwrap();
    let reactor = runtime
        .simulation
        .spawn_object_with_map_overlays("YAPOWR", "Americans", 16, 14, 0, &runtime.resources.rules)
        .unwrap();
    runtime
        .simulation
        .spawn_object_with_map_overlays("NAPOWR", "Russians", 28, 28, 0, &runtime.resources.rules)
        .unwrap();
    let initiate = runtime
        .simulation
        .spawn_object_with_map_overlays("INIT", "Americans", 12, 14, 0, &runtime.resources.rules)
        .unwrap();
    assert!(runtime.apply_command_for_test(
        "Americans",
        &Command::clicked_mission(
            initiate,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(reactor),
        )
    ));
    for _ in 0..600 {
        let due = runtime.simulation.take_due_commands();
        let output = runtime
            .advance_frame(&due, 33, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
        assert!(output.tick.frame_committed);
        if runtime
            .simulation
            .entities()
            .passenger_role(initiate)
            .inside_transport_id()
            == Some(reactor)
        {
            break;
        }
    }
    assert_eq!(
        runtime
            .simulation
            .entities()
            .passenger_role(initiate)
            .inside_transport_id(),
        Some(reactor)
    );
    assert!(
        runtime
            .simulation
            .entities()
            .status(initiate)
            .unwrap()
            .in_limbo()
    );
    assert!(runtime.apply_command_for_test(
        "Americans",
        &Command::Select {
            entity_ids: vec![reactor],
            additive: false
        }
    ));
    assert!(
        runtime
            .simulation
            .entities()
            .hot_of(reactor)
            .unwrap()
            .is_selected()
    );
    // Physical DeployObject=D reaches Selection730AF0. Its special Building
    // arm queries the garrison vector, then ordinary Building465D30 refuses.
    // Cargo-only Bio Reactor self-click Unload is a separate legal producer.
    let commands = deploy_key_commands(
        &runtime.simulation,
        Some(&runtime.resources.rules),
        &[reactor],
        Some(owner),
    );
    assert!(
        commands.is_empty(),
        "D must not turn absorber Cargo into garrison occupants"
    );
    let due = runtime.simulation.take_due_commands();
    let output = runtime
        .advance_frame(&due, 33, TickLane::Ordinary, &mut FrameEffects::default())
        .unwrap();
    assert!(output.tick.frame_committed);
    assert_eq!(
        runtime
            .simulation
            .entities()
            .passenger_role(reactor)
            .cargo()
            .unwrap()
            .passengers(),
        [initiate]
    );
    assert_eq!(
        runtime
            .simulation
            .entities()
            .passenger_role(initiate)
            .inside_transport_id(),
        Some(reactor)
    );
    assert!(
        runtime
            .simulation
            .entities()
            .status(initiate)
            .unwrap()
            .in_limbo()
    );
    // The same physical loaded object still admits its independent self-click
    // Unload through Building447330/44353F and actually releases its Cargo.
    let hover = crate::app::input::entity_pick::HoverTargetKindWithId {
        kind: crate::app::types::HoverTargetKind::FriendlyStructure,
        stable_id: reactor,
    };
    let clicked = crate::app::input::context_order::self_click_command(
        &runtime.simulation,
        &runtime.resources.rules,
        Some(runtime.resources.rules.overlay_registry()),
        owner,
        &[reactor],
        Some(&hover),
        false,
    )
    .expect("loaded stock Bio Reactor self-click remains legal");
    assert_eq!(
        clicked,
        Command::UnloadPassengers {
            transport_id: reactor
        }
    );
    assert!(runtime.apply_command_for_test("Americans", &clicked));
    for _ in 0..180 {
        let due = runtime.simulation.take_due_commands();
        let output = runtime
            .advance_frame(&due, 33, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
        assert!(output.tick.frame_committed);
        if runtime
            .simulation
            .entities()
            .passenger_role(reactor)
            .cargo()
            .unwrap()
            .is_empty()
        {
            break;
        }
    }
    assert!(
        runtime
            .simulation
            .entities()
            .passenger_role(reactor)
            .cargo()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        runtime
            .simulation
            .entities()
            .passenger_role(initiate)
            .inside_transport_id(),
        None
    );
    assert!(
        !runtime
            .simulation
            .entities()
            .status(initiate)
            .unwrap()
            .in_limbo()
    );
}

/// Native Selection730B5C emits Event9 for its first occupied Building.
/// Event4C77F8/4C7804 clears destination/target before Queue Unload. Check
/// the actual admitted D command's authoritative result, not just its opcode.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_garrison_deploy_key_clears_target_before_releasing_real_occupants() {
    use crate::sim::house_state::{HouseState, resolve_multiplay_passive};

    // Original components observe Event9 itself, not the whole app frame.
    // Component clock values are not app-frame expectations.
    let native = crate::test_fixture::json("tools/spatial_oracle/building_garrison_deploy.json");
    for fired_before_d in [true, false] {
        let control_name = if fired_before_d {
            "existing_cell_target"
        } else {
            "null_target"
        };
        let expected = native["receiver"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == control_name)
            .unwrap();
        let Some(mut runtime) = retail_occupant_runtime(0x457de0) else {
            return;
        };
        let owner = runtime.simulation.interner().get("Americans").unwrap();
        let neutral = runtime.simulation.intern("Neutral");
        let mut neutral_house = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
        neutral_house.set_multiplay_passive_for_test(resolve_multiplay_passive(
            &runtime.resources.rules,
            Some("Neutral"),
        ));
        assert!(
            neutral_house.multiplay_passive(),
            "retail Neutral country input"
        );
        runtime
            .simulation
            .houses_mut_for_test()
            .register(neutral_house);
        let house = runtime
            .simulation
            .spawn_object_with_map_overlays(
                "CAHSE01",
                "Neutral",
                16,
                14,
                0,
                &runtime.resources.rules,
            )
            .expect("ordinary stock civilian house");
        let gi = runtime
            .simulation
            .spawn_object_with_map_overlays("E1", "Americans", 12, 14, 0, &runtime.resources.rules)
            .expect("real GI with its Walk locomotor");
        runtime
            .simulation
            .spawn_object_with_map_overlays(
                "NAPOWR",
                "Russians",
                28,
                28,
                0,
                &runtime.resources.rules,
            )
            .unwrap();
        assert!(
            runtime
                .simulation
                .entities()
                .get(gi)
                .unwrap()
                .locomotor
                .is_some()
        );
        assert!(
            runtime
                .simulation
                .can_enter_transport(&runtime.resources.rules, gi, house,)
        );
        // Infantry WhatAction9 -> FootClicked4D7716 emits Capture8.
        // Enter7 is the carrier path and does not occupy a civilian house.
        issue(
            &mut runtime,
            Command::CaptureBuilding {
                engineer_id: gi,
                target_building_id: house,
            },
        );
        for _ in 0..600 {
            step(&mut runtime);
            if runtime
                .simulation
                .entities()
                .passenger_role(gi)
                .inside_transport_id()
                == Some(house)
                && runtime.simulation.entities().get(house).unwrap().owner() == owner
            {
                break;
            }
        }
        let building = runtime.simulation.entities().get(house).unwrap();
        assert_eq!(
            runtime
                .simulation
                .entities()
                .passenger_role(gi)
                .inside_transport_id(),
            Some(house),
            "production garrison Capture reaches the actual passenger owner, fired={fired_before_d}"
        );
        assert_eq!(
            building.owner(),
            owner,
            "real entry captures the civilian house"
        );
        assert_eq!(
            runtime
                .simulation
                .entities()
                .passenger_role(house)
                .occupants()
                .ids(),
            [gi]
        );
        assert!(
            runtime
                .simulation
                .entities()
                .status(gi)
                .unwrap()
                .in_limbo()
        );

        if fired_before_d {
            let enemy = runtime
                .simulation
                .spawn_object_with_map_overlays(
                    "AMCV",
                    "Russians",
                    20,
                    15,
                    0,
                    &runtime.resources.rules,
                )
                .expect("stock unarmed enemy within the garrison's range");
            let health = runtime
                .simulation
                .entities()
                .health(enemy)
                .unwrap()
                .current();
            issue(
                &mut runtime,
                Command::Attack {
                    attacker_id: house,
                    target_id: enemy,
                },
            );
            for _ in 0..600 {
                step(&mut runtime);
                if runtime
                    .simulation
                    .entities()
                    .health(enemy)
                    .unwrap()
                    .current()
                    < health
                {
                    break;
                }
            }
            assert!(
                runtime
                    .simulation
                    .entities()
                    .health(enemy)
                    .unwrap()
                    .current()
                    < health,
                "a legal garrison shot precedes D, rather than a raw target/timer write"
            );
            assert_eq!(
                runtime
                    .simulation
                    .entities()
                    .passenger_role(house)
                    .occupants()
                    .ids(),
                [gi]
            );
        }
        assert!(runtime.apply_command_for_test(
            "Americans",
            &Command::Select {
                entity_ids: vec![house],
                additive: false,
            }
        ));
        let before_mission = runtime
            .simulation
            .entities()
            .mission(house)
            .unwrap()
            .current();
        assert_eq!(
            runtime.simulation.entities().attack_target_of(house).is_some(),
            fired_before_d,
            "actual NULL and legal fired-target controls"
        );
        let commands = deploy_key_commands(
            &runtime.simulation,
            Some(&runtime.resources.rules),
            &[house],
            Some(owner),
        );
        assert_eq!(
            commands.len(),
            1,
            "a real occupied first Building takes the D route"
        );
        let mut actual_opcodes = Vec::new();
        for command in commands {
            // The D producer's dedicated deploy DTO uses its Event9 encoder.
            let Command::DeployMcv { entity_id } = command else {
                panic!("the D route issues only deploy commands: {command:?}");
            };
            let record = runtime
                .simulation
                .encode_deploy_record(owner, entity_id)
                .expect("the actual D handler's dedicated record");
            actual_opcodes.push(u64::from(record.opcode()));
            issue(&mut runtime, Command::SynchronizedRecord { record });
        }
        let mut received = false;
        for _ in 0..240 {
            let tick = step(&mut runtime);
            if tick.executed_commands != 0 {
                received = true;
                let (_, building_hot) =
                    runtime.simulation.entities().get_with_hot(house).unwrap();
                assert_eq!(
                    runtime.simulation.entities().attack_target_of(house).is_some(),
                    expected["target_is_set"].as_bool().unwrap(),
                    "native Event9 target after real receipt, fired={fired_before_d}"
                );
                assert_eq!(
                    building_hot
                        .mission()
                        .queued()
                        .known()
                        .map(|mission| mission as i32),
                    Some(expected["queued_mission"].as_i64().unwrap() as i32)
                );
                assert_eq!(
                    runtime
                        .simulation
                        .entities()
                        .passenger_role(house)
                        .occupants()
                        .count(),
                    expected["occupants"].as_i64().unwrap() as i32
                );
                assert_eq!(
                    building_hot.mission().current(),
                    before_mission,
                    "Event9 queues Unload without forcing Commence"
                );
                break;
            }
        }
        assert!(
            received,
            "the admitted D copy actually executes, fired={fired_before_d}"
        );
        assert_eq!(
            actual_opcodes,
            [native["producer"]["event_opcode"].as_u64().unwrap()],
            "the state-checked D route must retain the native dedicated event"
        );
        for _ in 0..240 {
            if !runtime
                .simulation
                .entities()
                .passenger_role(gi)
                .is_inside_transport()
            {
                break;
            }
            step(&mut runtime);
        }
        let (_, actor_status) = runtime.simulation.entities().get_with_status(gi).unwrap();
        assert!(
            !runtime
                .simulation
                .entities()
                .passenger_role(gi)
                .is_inside_transport(),
            "actual Unload releases GI, fired={fired_before_d}"
        );
        assert!(!actor_status.in_limbo());
        assert!(actor_status.is_object_alive());
        assert!(
            runtime
                .simulation
                .entities()
                .passenger_role(house)
                .occupants()
                .is_empty()
        );
    }
}

/// A second controlled campaign house can set a primary factory and unload
/// cargo. Supercharging is specific to the current house.
#[test]
fn campaign_structure_self_click_respects_each_actions_ownership_rule() {
    use crate::app::input::context_order::{OrderModifier, self_click_command};
    use crate::app::input::cursor::capability_cursor_for_hover;
    use crate::app::input::entity_pick::hover_object_by_id;
    use crate::app::types::CursorFeedbackKind;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::command::Command;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    const RULES_INI: &str = "\
[Sides]
GDI=Americans
Nod=Russians

[Countries]
0=Americans
1=Russians

[Americans]
Side=GDI

[Russians]
Side=Nod

[InfantryTypes]
0=INIT

[INIT]
Name=Initiate
Strength=125
Armor=none
TechLevel=1
Sight=5
Owner=Americans,Russians
Cost=150

[BuildingTypes]
0=GAPOWR
1=GAPILE
2=GAGAP
3=YAPOWR

[GAPOWR]
Name=Power Plant
Strength=750
Armor=wood
TechLevel=1
Sight=4
Owner=Americans,Russians
Power=200

[GAPILE]
Name=Barracks
Strength=500
Armor=steel
Factory=InfantryType
TechLevel=1
Sight=5
Owner=Americans,Russians
Power=-10

[GAGAP]
Name=Gap Generator
Strength=600
Armor=wood
GapGenerator=yes
GapRadiusInCells=10
SuperGapRadiusInCells=24
Power=-60
ExtraPower=-100
TechLevel=1
Sight=5
Owner=Americans,Russians

[YAPOWR]
Name=Bio Reactor
Strength=600
Armor=wood
InfantryAbsorb=yes
Passengers=5
TechLevel=1
Sight=4
Owner=Americans,Russians
Power=150
";

    const ART_INI: &str = "\
[GAPOWR]
Foundation=2x2
[GAPILE]
Foundation=2x2
[GAGAP]
Foundation=1x1
[YAPOWR]
Foundation=2x2
";

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES_INI),
        &IniFile::from_str(ART_INI),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 6579);
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let player = sim.interner().get("Americans").unwrap();
    let second = sim.interner().get("Russians").unwrap();
    sim.session_mut_for_test().set_current_house_for_test(Some(player));
    sim.session_mut_for_test().set_game_mode(Campaign);
    sim.session_mut_for_test().game_options_mut_for_test().short_game = false;
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    for house in [player, second] {
        sim.houses_mut_for_test()
            .get_mut(&house)
            .unwrap()
            .set_current_iq_for_test(0);
        sim.fog_mut_for_test().reveal_all_for_owner(house);
    }
    sim.houses_mut_for_test()
        .get_mut(&second)
        .unwrap()
        .set_player_control_for_test(true);

    // Give the second house power, two barracks (so the second is non-primary),
    // a Gap Generator with enough surplus power to supercharge, and a Bio Reactor
    // with absorbed infantry.
    let _power1 = sim
        .spawn_object_with_map_overlays("GAPOWR", "Russians", 6, 6, 0, &rules)
        .unwrap();
    let _power2 = sim
        .spawn_object_with_map_overlays("GAPOWR", "Russians", 10, 6, 0, &rules)
        .unwrap();
    let _barracks1 = sim
        .spawn_object_with_map_overlays("GAPILE", "Russians", 6, 12, 0, &rules)
        .unwrap();
    let barracks2 = sim
        .spawn_object_with_map_overlays("GAPILE", "Russians", 12, 12, 0, &rules)
        .unwrap();
    let gap = sim
        .spawn_object_with_map_overlays("GAGAP", "Russians", 18, 12, 0, &rules)
        .unwrap();
    let reactor = sim
        .spawn_object_with_map_overlays("YAPOWR", "Russians", 10, 20, 0, &rules)
        .unwrap();
    let init = sim
        .spawn_object("INIT", "Russians", 12, 20, 0, &rules)
        .unwrap();
    let mut cargo = PassengerCargo::new(5, 0.0);
    cargo.board_forced_chain(&[(init, 1.0)]);
    sim.substrate
        .entities
        .set_passenger_role_for_test(reactor, PassengerRole::transport(cargo));
    sim.advance_tick(&[], Some(&rules), None, None, 33);

    let hover_for = |sim: &crate::sim::world::Simulation, id: u64| {
        hover_object_by_id(sim, id, sim.interner().resolve(player))
            .and_then(|object| object.techno())
            .unwrap()
    };

    // Campaign: non-primary factory offers TogglePrimaryFactory + Deploy cursor.
    let barracks_hover = hover_for(&sim, barracks2);
    assert_eq!(
        self_click_command(
            &sim,
            &rules,
            None,
            player,
            &[barracks2],
            Some(&barracks_hover),
            false,
        ),
        Some(Command::TogglePrimaryFactory {
            entity_id: barracks2,
        })
    );
    assert_eq!(
        capability_cursor_for_hover(
            &sim,
            &[barracks2],
            Some(barracks2),
            &barracks_hover,
            Some(&rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ),
        CursorFeedbackKind::Deploy
    );

    // The second house has enough power but only the current house can supercharge.
    let gap_hover = hover_for(&sim, gap);
    assert_eq!(
        self_click_command(
            &sim,
            &rules,
            None,
            player,
            &[gap],
            Some(&gap_hover),
            false,
        ),
        None
    );
    assert_eq!(
        capability_cursor_for_hover(
            &sim,
            &[gap],
            Some(gap),
            &gap_hover,
            Some(&rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ),
        CursorFeedbackKind::Default
    );

    // A loaded Bio Reactor only needs campaign control.
    let reactor_hover = hover_for(&sim, reactor);
    assert_eq!(
        self_click_command(
            &sim,
            &rules,
            None,
            player,
            &[reactor],
            Some(&reactor_hover),
            false,
        ),
        Some(Command::UnloadPassengers { transport_id: reactor })
    );
    assert_eq!(
        capability_cursor_for_hover(
            &sim,
            &[reactor],
            Some(reactor),
            &reactor_hover,
            Some(&rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ),
        CursorFeedbackKind::Deploy
    );

    // Skirmish: another house's structures are rejected even if player_control is set.
    sim.session_mut_for_test().set_game_mode(Skirmish);
    assert_eq!(
        self_click_command(
            &sim,
            &rules,
            None,
            player,
            &[barracks2],
            Some(&barracks_hover),
            false,
        ),
        None
    );
    assert_eq!(
        self_click_command(
            &sim,
            &rules,
            None,
            player,
            &[gap],
            Some(&gap_hover),
            false,
        ),
        None
    );
}
