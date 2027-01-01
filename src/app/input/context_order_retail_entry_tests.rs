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

/// RA2's Unit building arm (game.exe `0x00703E7B..0x00703EC5`) asks CAN_LOAD
/// whatever the base action. An armed Grizzly's base action over an ally's
/// Service Depot is 0 (Techno's tail refuses another House's object to an
/// armed player's object), so YR's arm, which runs only for Select
/// (`0x00740134`), never asks, and the tank cannot enter. RA2's asks, and
/// the tank is sent in, Alt or not: Alt's Move comes from Techno's
/// What_Action (game.exe `0x006CC8CC..0x006CC8FA`), before the arm. In YR
/// Alt stays a force-move. An ally's power plant admits no one in either
/// mode.
#[test]
fn ra2_sends_an_armed_tank_into_an_allys_service_depot() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    for ra2 in [false, true] {
        let mut rules = retail.rules.clone();
        rules.set_ra2_for_test(ra2);
        let rules = &rules;
        let (sim, depot, tank, _) = scene_with(rules, "GADEPT", "Russians");
        assert_eq!(
            entry_action(
                &sim,
                rules,
                tank,
                depot,
                OrderModifier::Normal,
                false,
                Some(&registry)
            ),
            ra2.then_some(crate::sim::world::EntryClickAction::Enter),
            "ra2 {ra2}"
        );
        assert_eq!(
            cursor(&sim, rules, &registry, tank, depot) == Some(CursorId::Enter),
            ra2,
            "ra2 {ra2}"
        );
        assert_eq!(
            chord_cursor(
                &sim,
                rules,
                &registry,
                tank,
                depot,
                OrderModifier::ForceMove,
                true,
            ),
            Some(if ra2 { CursorId::Enter } else { CursorId::Move }),
            "Alt, ra2 {ra2}"
        );
        for (modifier, alt) in [
            (OrderModifier::Normal, false),
            (OrderModifier::ForceMove, true),
        ] {
            let mut selected = vec![tank];
            let orders = entry_orders(
                &sim,
                rules,
                &selected.clone(),
                &mut selected,
                &hover(depot),
                modifier,
                alt,
                Some(&registry),
            );
            if ra2 {
                assert_eq!(orders, Some(vec![enter(tank, depot)]), "alt {alt}");
                assert!(selected.is_empty(), "alt {alt}");
            } else {
                assert_eq!(orders, None, "alt {alt}");
                assert_eq!(selected, [tank], "alt {alt}");
            }
        }

        let (sim, power, tank, _) = scene_with(rules, "GAPOWR", "Russians");
        assert_eq!(
            entry_action(
                &sim,
                rules,
                tank,
                power,
                OrderModifier::Normal,
                false,
                Some(&registry)
            ),
            None,
            "ra2 {ra2}"
        );
    }
}

/// Alt over the player's own Service Depot: Techno's What_Action answers
/// Move first (game.exe `0x006CC8CC..0x006CC8FA`), and RA2's Unit arm
/// (`0x00703E7B..0x00703EC5`) still asks the depot's CAN_LOAD and answers
/// Enter, so the tank is sent in. YR's arm runs only for Select
/// (`0x00740134`), so there Alt stays a force-move.
#[test]
fn ra2_alt_sends_a_tank_into_its_own_service_depot() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    for ra2 in [false, true] {
        let mut rules = retail.rules.clone();
        rules.set_ra2_for_test(ra2);
        let rules = &rules;
        let (sim, depot, tank, _) = scene_with(rules, "GADEPT", "Americans");
        assert_eq!(
            chord_cursor(
                &sim,
                rules,
                &registry,
                tank,
                depot,
                OrderModifier::ForceMove,
                true,
            ),
            Some(if ra2 { CursorId::Enter } else { CursorId::Move }),
            "ra2 {ra2}"
        );
        let mut selected = vec![tank];
        let orders = entry_orders(
            &sim,
            rules,
            &selected.clone(),
            &mut selected,
            &hover(depot),
            OrderModifier::ForceMove,
            true,
            Some(&registry),
        );
        if ra2 {
            assert_eq!(orders, Some(vec![enter(tank, depot)]));
            assert!(selected.is_empty());
        } else {
            assert_eq!(orders, None);
            assert_eq!(selected, [tank]);
        }
    }
}

/// YR's Fly NoEnter (`0x0074018D..0x0074019C`) answers only for base action
/// Select, a plain click over the player's own depot. A plain click over an
/// ally's depot has base action 0, and Alt's is Move over either depot:
/// those stand in both modes rather than ordering nothing. game.exe's arm
/// never answers NoEnter and sends the hawk in wherever the depot admits
/// it; RA2 mode keeps YR's answers here, the residual on
/// `entry_click_action_with` that this test pins.
#[test]
fn a_night_hawk_keeps_its_base_action_over_an_allys_depot() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    for ra2 in [false, true] {
        let mut rules = retail.rules.clone();
        rules.set_ra2_for_test(ra2);
        let rules = &rules;
        for (house, expected) in [
            (
                "Americans",
                Some(crate::sim::world::EntryClickAction::NoEnter),
            ),
            ("Russians", None),
        ] {
            let (mut sim, depot, _, _) = scene_with(rules, "GADEPT", house);
            let hawk = sim
                .spawn_object("SHAD", "Americans", 13, 13, 0, rules)
                .expect("night hawk");
            assert_eq!(
                entry_action(
                    &sim,
                    rules,
                    hawk,
                    depot,
                    OrderModifier::Normal,
                    false,
                    Some(&registry)
                ),
                expected,
                "{house}'s depot, ra2 {ra2}"
            );
            assert_eq!(
                entry_action(
                    &sim,
                    rules,
                    hawk,
                    depot,
                    OrderModifier::ForceMove,
                    true,
                    Some(&registry)
                ),
                None,
                "Alt over {house}'s depot, ra2 {ra2}"
            );
        }
    }
}

/// The tank RA2 mode sends into an ally's Service Depot docks there and is
/// repaired at its own House's expense: the depot's CAN_LOAD and docking
/// admit an allied Unit as they admit the depot owner's.
#[test]
#[ignore = "slow; CI runs it"]
fn ra2_an_allys_service_depot_repairs_the_players_tank() {
    let Some((retail, _)) = retail() else {
        return;
    };
    let mut rules = retail.rules.clone();
    rules.set_ra2_for_test(true);
    let rules = &rules;
    let (mut sim, depot, tank, _) = scene_with(rules, "GADEPT", "Russians");
    // The player keeps a building too, so neither House is defeated.
    sim.spawn_object("GAPOWR", "Americans", 3, 8, 0, rules)
        .expect("american power plant");
    let americans = sim.interner().get("Americans").unwrap();
    sim.houses_mut_for_test()
        .get_mut(&americans)
        .unwrap()
        .economy_mut_for_test()
        .set_credits_for_test(5_000);
    let damaged = sim.entities().health(tank).unwrap().current() / 2;
    sim.entities_mut_for_test()
        .health_mut_for_test(tank)
        .unwrap()
        .set_for_test(damaged);
    assert!(sim.apply_command("Americans", &enter(tank, depot), Some(rules)));
    for _ in 0..900 {
        sim.advance_tick(&[], Some(rules), None, None, 67);
        if sim.entities().health(tank).unwrap().current() > damaged {
            break;
        }
    }
    assert!(
        sim.entities().health(tank).unwrap().current() > damaged,
        "the ally's depot repairs the tank"
    );
    assert!(
        sim.houses()[&americans].economy().credits() < 5_000,
        "the tank's House pays for the repair"
    );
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

/// The player's Americans, a `PlayerControl=` Russians House and the
/// Confederation, allied with the Russians alone, in a campaign; a `kind`
/// carrier of the Confederation, a Russian conscript and an American GI.
fn ally_carrier_scene(rules: &RuleSet, kind: &str) -> (Simulation, u64, u64, u64) {
    let mut sim = arena(rules);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Campaign);
    let ally = sim.intern("Confederation");
    sim.houses_mut_for_test()
        .register(HouseState::new(ally, 1, None, false, 0, 10));
    let russians = sim.intern("Russians");
    sim.houses_mut_for_test()
        .get_mut(&russians)
        .unwrap()
        .set_player_control_for_test(true);
    for (from, to) in [("RUSSIANS", "CONFEDERATION"), ("CONFEDERATION", "RUSSIANS")] {
        sim.house_alliances_mut_for_test()
            .entry(from.into())
            .or_default()
            .insert(to.into());
    }
    let carrier = sim
        .spawn_object(kind, "Confederation", 20, 16, 0, rules)
        .unwrap_or_else(|| panic!("{kind}"));
    let conscript = sim
        .spawn_object("E2", "Russians", 13, 19, 0, rules)
        .expect("conscript");
    let gi = sim
        .spawn_object("E1", "Americans", 13, 13, 0, rules)
        .expect("gi");
    (sim, carrier, conscript, gi)
}

/// Over `hover`, the cursor of `actor` and the orders a click by `actor`
/// alone sends.
fn lone_entry(
    sim: &Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    actor: u64,
    hover: &HoverTargetKindWithId,
) -> (Option<CursorId>, Option<Vec<Command>>) {
    let cursor = cursor_id_for_feedback(capability_cursor_for_hover(
        sim,
        &[actor],
        Some(actor),
        hover,
        Some(rules),
        Some(registry),
        OrderModifier::Normal,
        false,
        false,
        &mut Default::default(),
    ));
    let mut selected = vec![actor];
    let orders = entry_orders(
        sim,
        rules,
        &[actor],
        &mut selected,
        hover,
        OrderModifier::Normal,
        false,
        Some(registry),
    );
    (cursor, orders)
}

/// A campaign can give the player a `PlayerControl=` House allied with a
/// House the player is not (Operation Kutuzov's Soviet 03 sends its Psychic
/// Agent into a lab that way). The pick calls the ally's Bio Reactor an
/// enemy structure, but the Infantry passenger row asks the actor's own
/// House (`0x004F9A90` in `0x0051ED10..0x0051EE36`) and CAN_LOAD the
/// reactor's (`0x0043C2D0` case 0xF): its conscript enters, the player's
/// own GI does not.
#[test]
fn a_player_control_houses_conscript_enters_its_allys_bio_reactor() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (sim, reactor, conscript, gi) = ally_carrier_scene(rules, "YAPOWR");
    let hover = HoverTargetKindWithId {
        stable_id: reactor,
        kind: HoverTargetKind::EnemyStructure,
    };
    assert_eq!(
        lone_entry(&sim, rules, &registry, conscript, &hover),
        (Some(CursorId::Enter), Some(vec![enter(conscript, reactor)]))
    );
    let (cursor, orders) = lone_entry(&sim, rules, &registry, gi, &hover);
    assert_ne!(cursor, Some(CursorId::Enter));
    assert_eq!(orders, None);
}

/// The same over the ally's IFV, which the pick calls an enemy unit.
#[test]
fn a_player_control_houses_conscript_boards_its_allys_ifv() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (sim, ifv, conscript, gi) = ally_carrier_scene(rules, "FV");
    let hover = HoverTargetKindWithId {
        stable_id: ifv,
        kind: HoverTargetKind::EnemyUnit,
    };
    assert_eq!(
        lone_entry(&sim, rules, &registry, conscript, &hover),
        (Some(CursorId::Enter), Some(vec![enter(conscript, ifv)]))
    );
    let (cursor, orders) = lone_entry(&sim, rules, &registry, gi, &hover);
    assert_ne!(cursor, Some(CursorId::Enter));
    assert_eq!(orders, None);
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
        sim.entities_mut_for_test().set_selected_for_test(id, true);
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

#[test]
fn force_fire_preserves_unarmed_entry_and_tote_while_deployed_alt_preserves_service_no_enter() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::EntryClickAction;

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=GI\n1=ENGI\n\
         [VehicleTypes]\n0=MCV\n1=FV\n\
         [AircraftTypes]\n0=CARRY\n\
         [BuildingTypes]\n0=DEPOT\n1=GRIND\n2=HOSP\n3=ARMR\n\
         [Warheads]\n0=BulletWH\n\
         [BulletWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Rifle]\nDamage=10\nROF=10\nRange=5\nWarhead=BulletWH\n\
         [GI]\nStrength=100\nSpeed=4\nPrimary=Rifle\nDeployer=yes\nSize=1\n\
         [ENGI]\nStrength=100\nSpeed=4\nSize=1\n\
         [MCV]\nStrength=600\nSpeed=4\nSize=3\n\
         [FV]\nStrength=200\nSpeed=8\nPassengers=5\nSizeLimit=5\n\
         [CARRY]\nCarryall=yes\nLandable=yes\nStrength=75\n\
         Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n\
         [DEPOT]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n\
         [GRIND]\nStrength=500\nGrinding=yes\n\
         [HOSP]\nStrength=500\nHospital=yes\nAmmo=4\n\
         [ARMR]\nStrength=500\nArmory=yes\nAmmo=4\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str(
            "[DEPOT]\nFoundation=2x2\n[GRIND]\nFoundation=2x2\n\
             [HOSP]\nFoundation=2x2\n[ARMR]\nFoundation=2x2\n",
        ),
    )
    .unwrap();
    let mut sim = arena(&rules);

    let gi = sim.spawn_object("GI", "Americans", 10, 10, 0, &rules).unwrap();
    let engi = sim.spawn_object("ENGI", "Americans", 10, 12, 0, &rules).unwrap();
    let mcv = sim.spawn_object("MCV", "Americans", 10, 14, 0, &rules).unwrap();
    let fv = sim.spawn_object("FV", "Americans", 12, 12, 0, &rules).unwrap();
    let carry = sim.spawn_object("CARRY", "Americans", 10, 16, 0, &rules).unwrap();
    let depot = sim.spawn_object("DEPOT", "Americans", 16, 10, 0, &rules).unwrap();
    let grind = sim.spawn_object("GRIND", "Americans", 16, 14, 0, &rules).unwrap();
    let hosp = sim.spawn_object("HOSP", "Americans", 20, 10, 0, &rules).unwrap();
    let armr = sim.spawn_object("ARMR", "Americans", 20, 14, 0, &rules).unwrap();

    // Unarmed unit + Ctrl still enters Service Depot, Grinder, and friendly Transport.
    assert_eq!(
        entry_action(&sim, &rules, mcv, depot, OrderModifier::ForceFire, false, None),
        Some(EntryClickAction::Enter),
        "unarmed unit under Ctrl must still enter friendly Service Depot"
    );
    assert_eq!(
        entry_action(&sim, &rules, mcv, grind, OrderModifier::ForceFire, false, None),
        Some(EntryClickAction::Grind),
        "unarmed unit under Ctrl must still enter friendly Grinder"
    );
    assert_eq!(
        entry_action(&sim, &rules, mcv, fv, OrderModifier::ForceFire, false, None),
        Some(EntryClickAction::Enter),
        "unarmed unit under Ctrl must still enter friendly Transport"
    );

    // Unarmed infantry + Ctrl still enters Transport and Grinder, skips Hospital, enters Armory.
    assert_eq!(
        entry_action(&sim, &rules, engi, fv, OrderModifier::ForceFire, false, None),
        Some(EntryClickAction::Enter),
        "unarmed infantry under Ctrl must still enter friendly Transport"
    );
    assert_eq!(
        entry_action(&sim, &rules, engi, grind, OrderModifier::ForceFire, false, None),
        Some(EntryClickAction::Grind),
        "unarmed infantry under Ctrl must still enter friendly Grinder"
    );
    sim.entities_mut_for_test()
        .health_mut_for_test(engi)
        .unwrap()
        .set_for_test(50);
    assert_eq!(
        entry_action(&sim, &rules, engi, hosp, OrderModifier::ForceFire, false, None),
        None,
        "Ctrl suppresses Hospital entry even for unarmed infantry"
    );
    assert_eq!(
        entry_action(&sim, &rules, engi, armr, OrderModifier::ForceFire, false, None),
        Some(EntryClickAction::Enter),
        "unarmed infantry under Ctrl still enters Armory"
    );

    // Armed infantry + Ctrl suppresses Transport, Grinder, and Hospital, but still enters Armory.
    sim.entities_mut_for_test()
        .health_mut_for_test(gi)
        .unwrap()
        .set_for_test(50);
    assert_eq!(
        entry_action(&sim, &rules, gi, fv, OrderModifier::ForceFire, false, None),
        None,
        "armed infantry under Ctrl force-fires instead of entering Transport"
    );
    assert_eq!(
        entry_action(&sim, &rules, gi, grind, OrderModifier::ForceFire, false, None),
        None,
        "armed infantry under Ctrl force-fires instead of entering Grinder"
    );
    assert_eq!(
        entry_action(&sim, &rules, gi, hosp, OrderModifier::ForceFire, false, None),
        None,
        "armed infantry under Ctrl force-fires instead of entering Hospital"
    );
    assert_eq!(
        entry_action(&sim, &rules, gi, armr, OrderModifier::ForceFire, false, None),
        Some(EntryClickAction::Enter),
        "armed non-elite infantry under Ctrl still enters Armory"
    );
    let mut selected = vec![gi];
    let armr_hover = HoverTargetKindWithId {
        stable_id: armr,
        kind: HoverTargetKind::FriendlyStructure,
    };
    assert_eq!(
        entry_orders(
            &sim,
            &rules,
            &[gi],
            &mut selected,
            &armr_hover,
            OrderModifier::ForceFire,
            false,
            None,
        ),
        Some(vec![enter(gi, armr)]),
        "entry_orders must dispatch Enter for Armory even under Ctrl"
    );

    // Unarmed Carryall + Ctrl still gets Tote over a friendly vehicle.
    assert_eq!(
        entry_action(&sim, &rules, carry, mcv, OrderModifier::ForceFire, false, None),
        Some(EntryClickAction::Tote),
        "unarmed Carryall under Ctrl must still Tote friendly vehicle"
    );

    // Deployed Deployer infantry + Alt keeps NoEnter on full-HP Hospital and Elite Armory,
    // while falling through to None (NoMove) on damaged Hospital, non-elite Armory, and Transport.
    sim.entity_mut_for_test(gi).unwrap().mission_leaf =
        crate::sim::mission::leaf::MissionLeafState::infantry_raw_for_test(0, 28);
    assert_eq!(
        entry_action(&sim, &rules, gi, fv, OrderModifier::ForceMove, true, None),
        None,
        "deployed Deployer + Alt over Transport must fall through to NoMove"
    );
    assert_eq!(
        entry_action(&sim, &rules, gi, hosp, OrderModifier::ForceMove, true, None),
        None,
        "deployed damaged Deployer + Alt over Hospital must fall through to NoMove"
    );
    assert_eq!(
        entry_action(&sim, &rules, gi, armr, OrderModifier::ForceMove, true, None),
        None,
        "deployed non-elite Deployer + Alt over Armory must fall through to NoMove"
    );
    sim.entities_mut_for_test()
        .health_mut_for_test(gi)
        .unwrap()
        .set_for_test(100);
    assert_eq!(
        entry_action(&sim, &rules, gi, hosp, OrderModifier::ForceMove, true, None),
        Some(EntryClickAction::NoEnter),
        "deployed full-health Deployer + Alt over Hospital must still answer NoEnter"
    );
    sim.entity_mut_for_test(gi)
        .unwrap()
        .veterancy
        .set_rank_for_test(crate::sim::combat::veterancy::RANK_ELITE_U16);
    assert_eq!(
        entry_action(&sim, &rules, gi, armr, OrderModifier::ForceMove, true, None),
        Some(EntryClickAction::NoEnter),
        "deployed elite Deployer + Alt over Armory must still answer NoEnter"
    );
}

/// In RA2 an admitting friendly depot takes priority over Ctrl and
/// Ctrl+Alt. Neither modifier should make the unit board a transport.
#[test]
fn ra2_mode_unit_building_entry_runs_under_ctrl_and_ctrl_alt() {
    use crate::app::input::cursor::capability_cursor_for_hover;
    use crate::app::input::entity_pick::hover_object_by_id;
    use crate::app::types::CursorFeedbackKind;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::world::EntryClickAction;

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

[Warheads]
0=AP

[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%

[Weapons]
0=Cannon

[Cannon]
Damage=50
ROF=30
Range=5
Speed=40
Warhead=AP

[InfantryTypes]
0=GI

[GI]
Name=GI
Strength=125
Armor=none
Primary=Cannon
Speed=4
TechLevel=1
Sight=5
Owner=Americans

[VehicleTypes]
0=MTNK
1=FV

[MTNK]
Name=Grizzly Tank
Strength=300
Armor=heavy
Primary=Cannon
Speed=7
TechLevel=1
Sight=6
Owner=Americans
Locomotor={4A582745-9839-11d1-B709-00A024DDAFD1}

[FV]
Name=IFV
Strength=200
Armor=light
Passengers=1
SizeLimit=1
Speed=8
TechLevel=1
Sight=6
Owner=Americans
Locomotor={4A582745-9839-11d1-B709-00A024DDAFD1}

[BuildingTypes]
0=DEPOT
1=POWR

[DEPOT]
Name=Service Depot
Strength=900
Armor=wood
UnitRepair=yes
NumberOfDocks=1
TechLevel=1
Sight=5
Owner=Americans

[POWR]
Name=Power Plant
Strength=750
Armor=wood
TechLevel=1
Sight=4
Owner=Americans
";

    const ART_INI: &str = "\
[DEPOT]
Foundation=3x3
[POWR]
Foundation=2x2
";

    let mut yr_rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES_INI),
        &IniFile::from_str(ART_INI),
    )
    .unwrap();
    let mut ra2_rules = yr_rules.clone();
    ra2_rules.set_ra2_for_test(true);
    yr_rules.set_ra2_for_test(false);

    for (mode, rules) in [("YR", &yr_rules), ("RA2", &ra2_rules)] {
        let mut sim = arena(rules);
        let tank = sim.spawn_object("MTNK", "Americans", 10, 10, 0, rules).unwrap();
        let gi = sim.spawn_object("GI", "Americans", 10, 12, 0, rules).unwrap();
        let depot = sim.spawn_object("DEPOT", "Americans", 13, 10, 0, rules).unwrap();
        let powr = sim.spawn_object("POWR", "Americans", 16, 16, 0, rules).unwrap();
        let fv = sim.spawn_object("FV", "Americans", 12, 12, 0, rules).unwrap();

        let depot_hover = hover_object_by_id(&sim, depot, "Americans")
            .and_then(|object| object.techno())
            .unwrap();

        let expected = if rules.ra2() {
            Some(EntryClickAction::Enter)
        } else {
            None
        };
        assert_eq!(
            entry_action(&sim, rules, tank, depot, OrderModifier::ForceFire, false, None),
            expected,
            "{mode}: armed tank + Ctrl over admitting Service Depot"
        );
        assert_eq!(
            entry_action(&sim, rules, tank, depot, OrderModifier::GuardArea, false, None),
            expected,
            "{mode}: armed tank + Ctrl+Alt over admitting Service Depot"
        );

        let expected_ctrl_cursor = if rules.ra2() {
            CursorFeedbackKind::Enter
        } else {
            CursorFeedbackKind::EnemyUnit
        };
        let expected_guard_cursor = if rules.ra2() {
            CursorFeedbackKind::Enter
        } else {
            CursorFeedbackKind::GuardArea
        };
        assert_eq!(
            capability_cursor_for_hover(
                &sim,
                &[tank],
                Some(tank),
                &depot_hover,
                Some(rules),
                None,
                OrderModifier::ForceFire,
                false,
                false,
                &mut Default::default(),
            ),
            expected_ctrl_cursor,
            "{mode}: cursor for armed tank + Ctrl over Service Depot"
        );
        assert_eq!(
            capability_cursor_for_hover(
                &sim,
                &[tank],
                Some(tank),
                &depot_hover,
                Some(rules),
                None,
                OrderModifier::GuardArea,
                false,
                false,
                &mut Default::default(),
            ),
            expected_guard_cursor,
            "{mode}: cursor for armed tank + Ctrl+Alt over Service Depot"
        );

        // Non-admitting building (Power Plant) and passenger transport (IFV)
        // must NOT enter under Ctrl / Ctrl+Alt in either mode.
        assert_eq!(
            entry_action(&sim, rules, tank, powr, OrderModifier::ForceFire, false, None),
            None,
            "{mode}: Ctrl over non-admitting building stays Attack"
        );
        assert_eq!(
            entry_action(&sim, rules, tank, powr, OrderModifier::GuardArea, false, None),
            None,
            "{mode}: Ctrl+Alt over non-admitting building stays GuardArea"
        );
        assert_eq!(
            entry_action(&sim, rules, tank, fv, OrderModifier::ForceFire, false, None),
            None,
            "{mode}: Ctrl over transport skips passenger row"
        );
        assert_eq!(
            entry_action(&sim, rules, tank, fv, OrderModifier::GuardArea, false, None),
            None,
            "{mode}: Ctrl+Alt over transport skips passenger row"
        );

        // Mixed selection [gi, tank] (GI owns the cursor) under Ctrl and Ctrl+Alt:
        // in RA2 mode the tank enters the Service Depot while the GI stays in `selected`.
        for modifier in [OrderModifier::ForceFire, OrderModifier::GuardArea] {
            let mut selected = vec![gi, tank];
            let orders = super::entry_orders(
                &sim,
                rules,
                &[gi, tank],
                &mut selected,
                &depot_hover,
                modifier,
                false,
                None,
            );
            if rules.ra2() {
                let orders = orders.unwrap_or_default();
                assert!(
                    matches!(
                        orders.as_slice(),
                        [crate::sim::command::Command::MegaMission {
                            entity_id,
                            mission: crate::sim::mission::MissionType::Enter,
                            ..
                        }] if *entity_id == tank
                    ),
                    "{mode}: mixed selection {modifier:?} sends tank into depot, got {orders:?}"
                );
                assert_eq!(
                    selected,
                    vec![gi],
                    "{mode}: mixed selection {modifier:?} leaves GI for attack/guard"
                );
            } else {
                assert_eq!(
                    orders, None,
                    "{mode}: mixed selection {modifier:?} does not enter depot"
                );
            }
        }

        // A warping unit can lose the guard action. Falling through the key
        // checks still must not turn Ctrl+Alt into a boarding order.
        use crate::sim::game_entity::GameEntityFixtures;
        use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
        sim.entity_mut_for_test(tank)
            .unwrap()
            .install_teleport_state_for_test(Some(TeleportState::for_test(
                TeleportPhase::ChronoDelay,
                8,
                8,
                1,
            )));
        assert_eq!(
            entry_action(&sim, rules, tank, fv, OrderModifier::GuardArea, false, None),
            None,
            "{mode}: a tank arriving by teleport skips the transport row"
        );
    }
}

#[test]
fn ctrl_alt_over_campaign_shrouded_carrier_runs_passenger_entry_rows() {
    use crate::app::input::cursor::capability_cursor_for_hover;
    use crate::app::input::entity_pick::hover_object_by_id;
    use crate::app::types::CursorFeedbackKind;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::vision_fixtures::FogStateFixtures;
    use crate::sim::world::EntryClickAction;

    const RULES_INI: &str = r"
[General]
Name=Test

[Sides]
GDI=Americans

[Countries]
0=Americans

[Americans]
Side=GDI

[InfantryTypes]
0=GI

[VehicleTypes]
0=MTNK
1=FV

[Warheads]
0=AP

[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%

[Gun]
Damage=25
ROF=30
Range=5
Speed=100
Warhead=AP

[GI]
Name=GI
Owner=Americans
Cost=200
Strength=125
Armor=none
Speed=4
Sight=5
Size=1
Category=Soldier
Primary=Gun
MoveToShroud=yes

[MTNK]
Name=Grizzly
Owner=Americans
Cost=700
Strength=300
Armor=heavy
Speed=7
Sight=6
Size=3
Category=AFV
Primary=Gun
MoveToShroud=yes

[FV]
Name=IFV
Owner=Americans
Cost=600
Strength=200
Armor=light
Speed=10
Sight=6
Passengers=5
SizeLimit=3
Category=Transport
";

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES_INI),
        &IniFile::from_str(""),
    )
    .unwrap();

    let mut sim = arena(&rules);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Campaign);

    let gi = sim.spawn_object("GI", "Americans", 10, 10, 0, &rules).unwrap();
    let tank = sim
        .spawn_object("MTNK", "Americans", 10, 12, 0, &rules)
        .unwrap();
    let fv = sim.spawn_object("FV", "Americans", 12, 12, 0, &rules).unwrap();
    // Reset fog after spawning so the carrier's cell is shrouded.
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    let fv_hover = hover_object_by_id(&sim, fv, "Americans")
        .and_then(|object| object.techno())
        .unwrap();

    // In a campaign, Foot's shroud rung rewrites Ctrl+Alt's GuardArea to
    // Move/NoMove over a shrouded carrier, so both cursor and click still run
    // the passenger entry rows.
    for (label, actor) in [("GI", gi), ("MTNK", tank)] {
        assert_eq!(
            entry_action(&sim, &rules, actor, fv, OrderModifier::GuardArea, false, None),
            Some(EntryClickAction::Enter),
            "{label}: Ctrl+Alt over shrouded campaign carrier enters"
        );
        assert_eq!(
            capability_cursor_for_hover(
                &sim,
                &[actor],
                Some(actor),
                &fv_hover,
                Some(&rules),
                None,
                OrderModifier::GuardArea,
                false,
                false,
                &mut Default::default(),
            ),
            CursorFeedbackKind::Enter,
            "{label}: cursor for Ctrl+Alt over shrouded campaign carrier is Enter"
        );
        let mut selected = vec![actor];
        let orders = entry_orders(
            &sim,
            &rules,
            &[actor],
            &mut selected,
            &fv_hover,
            OrderModifier::GuardArea,
            false,
            None,
        )
        .unwrap_or_default();
        assert!(
            matches!(
                orders.as_slice(),
                [crate::sim::command::Command::MegaMission {
                    entity_id,
                    mission: crate::sim::mission::MissionType::Enter,
                    ..
                }] if *entity_id == actor
            ),
            "{label}: Ctrl+Alt click over shrouded campaign carrier emits Enter, got {orders:?}"
        );
        assert!(
            selected.is_empty(),
            "{label}: entering actor is consumed from selected"
        );
    }

    // Once revealed, Ctrl+Alt's guard rung answers GuardArea and skips the
    // passenger entry rows again.
    let americans = sim.intern("Americans");
    sim.fog_mut_for_test().reveal_all_for_owner(americans);
    for (label, actor) in [("GI", gi), ("MTNK", tank)] {
        assert_eq!(
            entry_action(&sim, &rules, actor, fv, OrderModifier::GuardArea, false, None),
            None,
            "{label}: Ctrl+Alt over revealed carrier skips passenger entry"
        );
        assert_eq!(
            capability_cursor_for_hover(
                &sim,
                &[actor],
                Some(actor),
                &fv_hover,
                Some(&rules),
                None,
                OrderModifier::GuardArea,
                false,
                false,
                &mut Default::default(),
            ),
            CursorFeedbackKind::GuardArea,
            "{label}: cursor for Ctrl+Alt over revealed carrier is GuardArea"
        );
        let mut selected = vec![actor];
        assert_eq!(
            entry_orders(
                &sim,
                &rules,
                &[actor],
                &mut selected,
                &fv_hover,
                OrderModifier::GuardArea,
                false,
                None,
            ),
            None,
            "{label}: Ctrl+Alt click over revealed carrier produces no entry order"
        );
    }
}
