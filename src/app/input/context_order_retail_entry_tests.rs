//! The entry click chain on retail rules: CAN_LOAD (Grinder `0x0043C4F8`,
//! Bunker `0x0043C506`, UnitRepair `0x0043C544`, refinery, Unit transport
//! `0x0073758A`), the Unit building arm (`0x00740122..0x007401BC`), the
//! Infantry grinder row (`0x0051F0AF..0x0051F111`), both passenger rows
//! (`0x0051ED10..0x0051EE36`, `0x0074029F..0x00740378`), the Enter/NoEnter
//! cursor rows and Foot ClickedAction's missions Enter (case 3) and Eaten
//! (`0x004D774F`), then the production receivers.

use super::*;
use crate::app::input::cursor::{capability_cursor_for_hover, cursor_id_for_feedback};
use crate::app::types::{CursorFeedbackKind, CursorId};
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;

pub(super) fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::new();
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, side, None, true, 0, 10));
    }
    let house = sim.interner().get("Americans");
    sim.session_mut_for_test().set_current_house_for_test(house);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim
}

/// The player's Grizzly and GI, and a Grinder of `grinder_house`.
fn scene(rules: &RuleSet, grinder_house: &str) -> (Simulation, u64, u64, u64) {
    scene_with(rules, "YAGRND", grinder_house)
}

/// The player's Grizzly and GI, and a `kind` building of `house`.
fn scene_with(rules: &RuleSet, kind: &str, house: &str) -> (Simulation, u64, u64, u64) {
    let mut sim = arena(rules);
    if house != "Americans" {
        for (from, to) in [("AMERICANS", "RUSSIANS"), ("RUSSIANS", "AMERICANS")] {
            sim.house_alliances_mut_for_test()
                .entry(from.into())
                .or_default()
                .insert(to.into());
        }
    }
    // The Russians keep a building, so the skirmish has no winner and every
    // frame reaches its late delete drain.
    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    let building = sim
        .spawn_object(kind, house, 20, 16, 0, rules)
        .unwrap_or_else(|| panic!("{kind}"));
    let tank = sim
        .spawn_object("MTNK", "Americans", 13, 16, 0, rules)
        .expect("tank");
    let gi = sim
        .spawn_object("E1", "Americans", 13, 19, 0, rules)
        .expect("gi");
    (sim, building, tank, gi)
}

fn cursor(
    sim: &Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    actor: u64,
    grinder: u64,
) -> Option<CursorId> {
    chord_cursor(
        sim,
        rules,
        registry,
        actor,
        grinder,
        OrderModifier::Normal,
        false,
    )
}

fn chord_cursor(
    sim: &Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    actor: u64,
    grinder: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> Option<CursorId> {
    cursor_id_for_feedback(capability_cursor_for_hover(
        sim,
        &[actor],
        Some(actor),
        &HoverTargetKindWithId {
            stable_id: grinder,
            kind: HoverTargetKind::FriendlyStructure,
        },
        Some(rules),
        Some(registry),
        modifier,
        force_move_key,
        false,
        &mut Default::default(),
    ))
}

fn hover(grinder: u64) -> HoverTargetKindWithId {
    HoverTargetKindWithId {
        stable_id: grinder,
        kind: HoverTargetKind::FriendlyStructure,
    }
}

fn enter(entity_id: u64, building: u64) -> Command {
    Command::MegaMission {
        entity_id,
        mission: crate::sim::mission::MissionType::Enter,
        target: None,
        destination: Some(TargetKind::Entity(building)),
    }
}

fn eaten(entity_id: u64, grinder: u64) -> Command {
    Command::MegaMission {
        entity_id,
        mission: crate::sim::mission::MissionType::Eaten,
        target: None,
        destination: Some(TargetKind::Entity(grinder)),
    }
}

/// A Crazy Ivan (`AttackCursorOnFriendlies=yes`) over the player's own
/// Grinder (`Bombable=` by default) has base action Attack, so the Ivan row
/// (`0x0051EB24`) answers IvanBomb before the grinder row is reached.
#[test]
fn a_crazy_ivan_bombs_the_players_grinder_rather_than_entering() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let (mut sim, grinder, _, _) = scene(rules, "Americans");
    let ivan = sim
        .spawn_object("IVAN", "Americans", 15, 19, 0, rules)
        .expect("ivan");
    assert_eq!(
        cursor(&sim, rules, &registry, ivan, grinder),
        Some(CursorId::IvanBomb)
    );
    let mut selected = vec![ivan];
    assert_eq!(
        entry_orders(
            &sim,
            rules,
            &selected.clone(),
            &mut selected,
            &hover(grinder),
            OrderModifier::Normal,
            false,
            Some(&registry)
        ),
        None
    );
}

/// Ares `100254B0` (hook `0x0051EB48`): a Crazy Ivan over an allied
/// Grinder answers Grind ahead of the bomb test while the force-fire key is
/// up, Shift's cancel aside, and the click sends him in as mission Eaten;
/// he is ground there. With the key down he bombs it, as in stock.
#[test]
#[ignore = "slow; CI runs it"]
fn an_ares_crazy_ivan_walks_into_an_allied_grinder_unless_ctrl_is_held() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "Hills.mmx",
        &crate::rules::ini_parser::IniFile::from_str("[General]\nTogglePowerAllowed=yes\n"),
    ) else {
        return;
    };
    let rules = &retail.rules;
    assert!(rules.ares());
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let (mut sim, grinder, _, _) = scene(rules, "Russians");
    // The player keeps a building too, so neither House is defeated.
    sim.spawn_object("GAPOWR", "Americans", 3, 8, 0, rules)
        .expect("american power plant");
    let ivan = sim
        .spawn_object("IVAN", "Americans", 15, 19, 0, rules)
        .expect("ivan");
    let selected = [ivan];
    let cursor = |force_fire_key| {
        crate::app::input::cursor::ActionQuery {
            sim: &sim,
            rules: Some(rules),
            overlays: Some(&registry),
            viewer: sim.session().current_house(),
            selected: &selected,
            modifier: OrderModifier::Normal,
            force_move_key: false,
            force_fire_key,
            order_mode: crate::app::types::OrderMode::Move,
            planning: false,
            mouse_over: true,
            full_visibility: true,
        }
        .selection_action((20, 16), Some(HoverObject::Techno(hover(grinder))))
        .0
    };
    assert_eq!(cursor(false), Some(CursorFeedbackKind::Grind));
    assert_eq!(cursor(true), Some(CursorFeedbackKind::IvanBomb));
    assert_eq!(
        friendly_ivans(&sim, rules, &selected, 1, grinder, true, Some(&registry)),
        [(ivan, FriendlyIvanAction::Bomb)]
    );
    assert_eq!(
        friendly_ivans(&sim, rules, &selected, 1, grinder, false, Some(&registry)),
        [(ivan, FriendlyIvanAction::Grind)]
    );

    let russians = sim.interner().get("Russians").unwrap();
    let credits = sim.houses()[&russians].economy().credits();
    assert!(sim.apply_command("Americans", &eaten(ivan, grinder), Some(rules)));
    for _ in 0..900 {
        sim.advance_tick(&[], Some(rules), None, None, 67);
        if sim.entities().get(ivan).is_none() {
            break;
        }
    }
    assert!(sim.entities().get(ivan).is_none(), "the Ivan is ground");
    assert!(
        sim.houses()[&russians].economy().credits() > credits,
        "the Grinder's House is refunded"
    );
}

/// Alt answers Move before any object row (`0x007001E9`), in the
/// Ctrl+Shift+Alt chord too.
#[test]
fn the_alt_chord_moves_rather_than_grinds() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let (sim, grinder, tank, _) = scene(rules, "Americans");
    assert_eq!(
        chord_cursor(
            &sim,
            rules,
            &registry,
            tank,
            grinder,
            OrderModifier::AttackMove,
            true,
        ),
        Some(CursorId::Move)
    );
}

pub(super) fn retail() -> Option<(
    crate::rules::retail_ini_fixture::RetailBattleRules,
    crate::rules::overlay_types::OverlayTypeRegistry,
)> {
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules()?;
    // Hills' processed Rules and fixed art are the same for every caller, so
    // the registry read from them is built once per test process.
    let registry = crate::test_fixture::once_per_process("Hills overlay types", || {
        Some(crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
            &retail.processed_rules,
            Some(&retail.fixed_art),
        ))
    })?;
    Some((retail, registry))
}

/// A Chrono Miner over the player's refinery answers Enter through the
/// refinery's CAN_LOAD and is sent mission Enter, like any Unit the building
/// admits. Beside an armed Grizzly, which wins the cursor (DetermineAction
/// scores an armed object above an unarmed one) and answers Select, the
/// release selects the refinery and sends no one (`0x004ABE18`).
#[test]
fn a_miner_enters_the_players_refinery_unless_a_tank_owns_the_cursor() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, refinery, tank, _) = scene_with(rules, "GAREFN", "Americans");
    let miner = sim
        .spawn_object("CMIN", "Americans", 13, 13, 0, rules)
        .expect("miner");
    assert_eq!(
        cursor(&sim, rules, &registry, miner, refinery),
        Some(CursorId::Enter)
    );
    let mut selected = vec![miner];
    let orders = entry_orders(
        &sim,
        rules,
        &selected.clone(),
        &mut selected,
        &hover(refinery),
        OrderModifier::Normal,
        false,
        Some(&registry),
    )
    .expect("the miner enters");
    assert_eq!(orders, [enter(miner, refinery)]);
    assert!(selected.is_empty());

    assert_eq!(
        entry_action(
            &sim,
            rules,
            tank,
            refinery,
            OrderModifier::Normal,
            false,
            Some(&registry)
        ),
        None
    );
    let mut selected = vec![tank, miner];
    assert_eq!(
        entry_orders(
            &sim,
            rules,
            &selected.clone(),
            &mut selected,
            &hover(refinery),
            OrderModifier::Normal,
            false,
            Some(&registry)
        ),
        None
    );
    assert_eq!(selected, [tank, miner]);
}

/// The player's `carrier` beside the Grizzly and GI of [`scene_with`].
fn carrier_scene(rules: &RuleSet, carrier: &str) -> (Simulation, u64, u64, u64) {
    let (mut sim, _, tank, gi) = scene_with(rules, "GAPOWR", "Americans");
    let carrier = sim
        .spawn_object(carrier, "Americans", 16, 18, 0, rules)
        .unwrap_or_else(|| panic!("{carrier}"));
    (sim, carrier, tank, gi)
}

fn unit_hover(carrier: u64) -> HoverTargetKindWithId {
    HoverTargetKindWithId {
        stable_id: carrier,
        kind: HoverTargetKind::FriendlyUnit,
    }
}

/// A GI selected with the player's IFV, clicking the IFV. The IFV owns the
/// cursor (distance 0); its rung skips itself (`0x00740312`) and its 0 over
/// the selected IFV becomes NoMove (`0x007403EB`), an order, so the release
/// dispatches and the GI's own row sends him in.
#[test]
fn a_gi_selected_with_the_ifv_boards_it_when_the_ifv_is_clicked() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, ifv, _, gi) = carrier_scene(rules, "FV");
    for id in [gi, ifv] {
        sim.entity_mut_for_test(id)
            .unwrap()
            .seldom
            .selection
            .set_selected_for_test(true);
    }
    assert_eq!(cursor_owner(&sim, rules, &[gi, ifv], ifv), Some(ifv));
    assert_eq!(
        entry_action(
            &sim,
            rules,
            ifv,
            ifv,
            OrderModifier::Normal,
            false,
            Some(&registry)
        ),
        None
    );
    let mut selected = vec![gi, ifv];
    assert_eq!(
        entry_orders(
            &sim,
            rules,
            &[gi, ifv],
            &mut selected,
            &unit_hover(ifv),
            OrderModifier::Normal,
            false,
            Some(&registry),
        ),
        Some(vec![enter(gi, ifv)])
    );
    assert_eq!(selected, [ifv]);
}

/// A player's empty Carryall (`Carryall=`, `+0xDFC`) over the player's tank
/// shows the Tote row (What_Action `0x00417D06..0x00417D75`, action 0x11),
/// and its click sends Move onto the tank (Aircraft ClickedAction
/// `0x00417BD0` case 0x11, `Player_Assign_Mission(Move, NULL, unit)`).
#[test]
fn a_carryall_over_the_players_tank_totes_it() {
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [AircraftTypes]\n0=CARRY\n[CARRY]\nCarryall=yes\nLandable=yes\nStrength=75\n\
         Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=4\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let mut sim = arena(&rules);
    let carryall = sim
        .spawn_object("CARRY", "Americans", 13, 16, 0, &rules)
        .expect("carryall");
    let tank = sim
        .spawn_object("MTNK", "Americans", 16, 16, 0, &rules)
        .expect("tank");
    let hover = HoverTargetKindWithId {
        stable_id: tank,
        kind: HoverTargetKind::FriendlyUnit,
    };
    assert_eq!(
        cursor_id_for_feedback(capability_cursor_for_hover(
            &sim,
            &[carryall],
            Some(carryall),
            &hover,
            Some(&rules),
            Some(&registry),
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        )),
        Some(CursorId::Tote)
    );
    let mut selected = vec![carryall];
    assert_eq!(
        entry_orders(
            &sim,
            &rules,
            &[carryall],
            &mut selected,
            &hover,
            OrderModifier::Normal,
            false,
            Some(&registry),
        ),
        Some(vec![Command::MoveToObject {
            entity_id: carryall,
            target_id: tank,
        }])
    );
    assert!(selected.is_empty());
}

/// A Carryall's hold counts (`+0x114`, Aircraft What_Action
/// `0x00417DCD..0x00417DDA`) though its type has no `Passengers=`: loaded,
/// its self-click offers Unload.
#[test]
fn a_loaded_carryall_offers_unload() {
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [AircraftTypes]\n0=CARRY\n[CARRY]\nCarryall=yes\nLandable=yes\nStrength=75\n\
         Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = arena(&rules);
    let carryall = sim
        .spawn_object("CARRY", "Americans", 13, 16, 0, &rules)
        .expect("carryall");
    let owner = sim.interner().get("Americans");
    let unload = |sim: &Simulation| {
        let entity = sim.entities().get(carryall).unwrap();
        let object = sim.interner().object_type(entity.type_ref(), &rules);
        crate::app::input::transport_orders::unload_command(sim, entity, object, owner)
    };
    assert_eq!(unload(&sim), None, "empty");
    let mut cargo = crate::sim::passenger::PassengerCargo::new(0, 0.0);
    cargo.board_forced_chain(&[(999, 2.0)]);
    sim.entity_mut_for_test(carryall)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(cargo));
    assert_eq!(
        unload(&sim),
        Some(Command::UnloadPassengers {
            transport_id: carryall
        })
    );
}
