use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell};
use crate::sim::command::CommandEnvelope;
use crate::sim::house_state::HouseState;
use crate::sim::pathfinding::PathGrid;

fn arena_rules(extra: &str) -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(extra),
        &IniFile::from_str(""),
    )
    .unwrap()
}

/// Runs `record` through the DoList, as a received record runs.
fn execute(sim: &mut Simulation, rules: &RuleSet, record: CommandRecord) {
    let tick = sim.session.tick();
    sim.apply_due_commands(
        &[CommandEnvelope::synchronized(record, tick)],
        rules,
        tick,
        &mut FrameEffects::default(),
    );
}

#[test]
fn records_round_trip() {
    for control in [
        HouseControl::Players,
        HouseControl::Nobody,
        HouseControl::StockAi(HouseDifficulty::Easy),
        HouseControl::StockAi(HouseDifficulty::Normal),
        HouseControl::StockAi(HouseDifficulty::Hard),
    ] {
        let record = HouseControlRecord {
            house_id: 2,
            frame: 40,
            house: 5,
            control,
            sender: -1,
        };
        let encoded = record.encode().unwrap();
        assert_eq!(
            crate::sim::command::event_body_len(encoded.opcode()),
            Some(VERA_HOUSE_CONTROL_PAYLOAD_LEN)
        );
        assert_eq!(HouseControlRecord::decode(&encoded), Some(record));
        let add = AddHouseRecord {
            house_id: 1,
            frame: 7,
            country: 300,
            ally: -1,
            control,
            sender: 3,
        };
        let encoded = add.encode().unwrap();
        assert_eq!(
            crate::sim::command::event_body_len(encoded.opcode()),
            Some(VERA_ADD_HOUSE_PAYLOAD_LEN)
        );
        assert_eq!(AddHouseRecord::decode(&encoded), Some(add));
    }
}

/// Offline, the player hands their own House to the stock AI, then takes
/// it back (the Diplomacy page). The record is sent as that House, now the
/// computer's, which the DoList's House scan would skip
/// (`house_is_eligible`) if the muted sender were not still read.
#[test]
fn offline_take_back_from_the_stock_ai_executes() {
    let rules = arena_rules("");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let me = sim.interner.get("Americans").unwrap();
    sim.session.install_current_house(Some(me));
    let index = sim.houses.index_of(me).unwrap() as u8;
    let issue = |sim: &mut Simulation, control| {
        let sender = sim.local_house_control_sender();
        let record = sim
            .encode_house_control_record(me, index, control, sender)
            .unwrap();
        execute(sim, &rules, record);
    };
    let ai = HouseControl::StockAi(HouseDifficulty::Hard);
    issue(&mut sim, ai);
    assert_eq!(sim.house_control(me), Some(ai));
    assert!(sim.session.local_sender_muted());
    assert!(!sim.houses[&me].player_control());
    issue(&mut sim, HouseControl::Players);
    assert_eq!(sim.house_control(me), Some(HouseControl::Players));
    assert!(!sim.session.local_sender_muted());
    assert!(sim.houses[&me].player_control());
    assert_eq!(
        sim.houses[&me].difficulty(),
        HouseDifficulty::Normal,
        "a human takes back SetDifficulty(1)"
    );
}

/// While muted, the player's own gameplay orders are dropped; once the House
/// is theirs again, they run.
#[test]
fn a_muted_players_orders_are_dropped() {
    let rules = arena_rules("");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let me = sim.interner.get("Americans").unwrap();
    sim.session.install_current_house(Some(me));
    let index = sim.houses.index_of(me).unwrap() as u8;
    let sender = sim.local_house_control_sender();
    let record = sim
        .encode_house_control_record(me, index, HouseControl::Nobody, sender)
        .unwrap();
    execute(&mut sim, &rules, record);
    assert_eq!(sim.house_control(me), Some(HouseControl::Nobody));
    let destruct = |sim: &mut Simulation| {
        let tick = sim.session.tick();
        sim.apply_due_commands(
            &[CommandEnvelope::new(
                me,
                tick,
                crate::sim::command::Command::Destruct,
            )],
            &rules,
            tick,
            &mut FrameEffects::default(),
        );
    };
    // DESTRUCT passes the filter, but a muted sender's resignation leaves the
    // House it handed away alone.
    destruct(&mut sim);
    assert!(!sim.houses[&me].is_to_die());
    let record = sim
        .encode_house_control_record(me, index, HouseControl::Players, sender)
        .unwrap();
    execute(&mut sim, &rules, record);
    destruct(&mut sim);
    assert!(sim.houses[&me].is_to_die());
}

/// An AddHouse record adds a computer House to the running match, at war
/// with everybody when it names no ally.
#[test]
fn add_house_joins_the_match_as_the_computer() {
    let rules = arena_rules("[Countries]\n0=Americans\n1=Russians\n2=Germans\n");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let me = sim.interner.get("Americans").unwrap();
    sim.session.install_current_house(Some(me));
    let before = sim.houses.order().len();
    let ai = HouseControl::StockAi(HouseDifficulty::Normal);
    let germans = rules.country_index("Germans").unwrap().0;
    let record = sim
        .encode_add_house_record(me, germans, -1, ai, -1)
        .unwrap();
    execute(&mut sim, &rules, record);
    assert_eq!(sim.houses.order().len(), before + 1);
    let added = *sim.houses.order().last().unwrap();
    assert_eq!(sim.house_control(added), Some(ai));
    assert!(!sim.house_alliances().is_allied(&sim.interner, added, me));
    // The player's own control is untouched.
    assert_eq!(sim.house_control(me), Some(HouseControl::Players));
}

const YARD_RULES: &str = "[General]\nPlacementDelay=.05\nAIAlternateProductionCreditCutoff=10\n\
    [AI]\nBuildConst=YARD\n\
    [Countries]\n0=Americans\n\
    [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n\
    [BuildingTypes]\n0=YARD\n1=PLAIN\n\
    [YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\n\
    [PLAIN]\nStrength=1000\nCost=100\nTechLevel=1\nOwner=Americans\n\
    [Clear]\nBuildable=yes\n";

const YARD_CELLS: [(u16, u16); 3] = [(8, 8), (12, 12), (8, 16)];

/// A skirmish House "Seat" of country 0 with three Construction Yards, the
/// match's starting money and one plan node (PLAIN at (20, 20), its
/// foundation reserved), seated by Create_Houses' own slot code
/// ([`populate_launch_houses_into`]): a computer slot when `computer`,
/// whose yard deploys set its latches (`0x007398FF..0x00739919`), else a
/// human player's.
///
/// [`populate_launch_houses_into`]: crate::sim::scenario_bootstrap::populate_launch_houses_into
fn three_yard_world(computer: bool) -> (Simulation, RuleSet, PathGrid, InternedId, Vec<u64>) {
    let art = IniFile::from_str("[YARD]\nFoundation=2x2\n[PLAIN]\nFoundation=2x2\n");
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(YARD_RULES), &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut sim = Simulation::new();
    let path = crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().starting_credits = 1_000;
    let slot = crate::sim::scenario_bootstrap::NormalizedSkirmishSlot {
        owner_name: "Seat".to_owned(),
        country: crate::skirmish_launch::LaunchCountry::from_country_index(0),
        color_index: 0,
        start_position: crate::skirmish_launch::LaunchStartPosition::Auto,
        team: crate::skirmish_launch::LaunchTeam::None,
        is_human: !computer,
        observer: false,
        controllers: Vec::new(),
        handle: None,
        difficulty: HouseDifficulty::Normal,
        commander: None,
        original_ai: false,
        previous_vera: false,
    };
    crate::sim::scenario_bootstrap::populate_launch_houses_into(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        &mut sim.session,
        &mut sim.houses,
        std::slice::from_ref(&slot),
        &rules,
    );
    let owner = sim.interner.get("Seat").unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    if computer {
        house.enable_ai_deploy_latches();
    } else {
        house.assign_player_control(true);
    }
    house.base_plan_mut().set_nodes_for_test(vec![BasePlanNode {
        type_or_control: rules.building_type_index("PLAIN").unwrap(),
        packed_cell: pack_base_plan_cell(20, 20),
        filled: false,
        retry_count: 0,
    }]);
    if !computer {
        sim.session.install_current_house(Some(owner));
    }
    let yards = YARD_CELLS
        .iter()
        .map(|&(x, y)| sim.spawn_object("YARD", "Seat", x, y, 0, &rules).unwrap())
        .collect();
    for (x, y) in [(20, 20), (21, 20), (20, 21), (21, 21)] {
        sim.substrate
            .base_reservations
            .reserve(sim.map.resolved_terrain.as_ref(), x, y, 0);
    }
    (sim, rules, path, owner, yards)
}

/// What a frame leaves of the House's production: its credits, how many of
/// its yards hold a factory object, and how many PLAINs stand.
fn production_state(sim: &Simulation, owner: InternedId, yards: &[u64]) -> (i32, usize, usize) {
    let busy = yards
        .iter()
        .filter(|&&yard| {
            sim.production
                .factories()
                .building_factory(yard)
                .and_then(|factory| factory.object())
                .is_some()
        })
        .count();
    let plains = sim
        .substrate
        .entities
        .values()
        .filter(|e| {
            !e.death.is_dying()
                && !e.lifecycle.in_limbo()
                && sim.interner.resolve(e.type_ref()) == "PLAIN"
        })
        .count();
    (sim.houses[&owner].economy().credits(), busy, plains)
}

/// A human player's House with three Construction Yards, handed to the
/// computer, builds exactly as a computer House that had those yards from
/// the start: frame by frame the same credits, busy yards and buildings.
/// gamemd's own Factory_AI clone (every yard starts the House's choice) is
/// all there is; the hand-over adds no production of its own.
#[test]
fn a_house_handed_to_the_ai_builds_as_a_stock_computer_house() {
    let (mut stock, rules, stock_path, stock_owner, stock_yards) = three_yard_world(true);
    let (mut handed, _, handed_path, owner, yards) = three_yard_world(false);
    let record = handed
        .encode_house_control_record(owner, 0, HouseControl::StockAi(HouseDifficulty::Normal), -1)
        .unwrap();
    execute(&mut handed, &rules, record);
    assert_eq!(
        handed.house_control(owner),
        Some(HouseControl::StockAi(HouseDifficulty::Normal))
    );
    let mut most_busy = 0;
    for frame in 0..600 {
        stock.advance_tick(&[], Some(&rules), Some(&stock_path), None, 67);
        handed.advance_tick(&[], Some(&rules), Some(&handed_path), None, 67);
        let expected = production_state(&stock, stock_owner, &stock_yards);
        assert_eq!(
            production_state(&handed, owner, &yards),
            expected,
            "frame {frame}"
        );
        most_busy = most_busy.max(expected.1);
    }
    assert_eq!(most_busy, YARD_CELLS.len(), "every yard clones the choice");
}

/// In a network match the sender map moves with the Houses: a House handed
/// to the computer mutes its sender, which keeps its House index for the
/// lockstep, and the session hash then folds the map; a sender taking
/// another House carries the local view with it, and its old House stands
/// without a player.
#[test]
fn network_senders_follow_the_houses() {
    use std::hash::Hasher;
    let rules = arena_rules("");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let russians = sim.interner.get("Russians").unwrap();
    let americans = sim.interner.get("Americans").unwrap();
    sim.houses.get_mut(&russians).unwrap().make_human();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
    sim.session.install_network_timing(10);
    sim.session
        .install_network_command_timing(0, std::num::NonZeroU8::new(1).unwrap(), [0, 1]);
    sim.session.install_current_house(Some(americans));
    let hash = |sim: &Simulation| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        sim.session.fold_identity(sim.houses.order(), &mut hasher);
        hasher.finish()
    };
    let before = hash(&sim);
    let (r, a) = (
        sim.houses.index_of(russians).unwrap() as u8,
        sim.houses.index_of(americans).unwrap() as u8,
    );
    assert_eq!(sim.house_control(russians), Some(HouseControl::Players));

    let ai = HouseControl::StockAi(HouseDifficulty::Easy);
    let mut hand_over = |sim: &mut Simulation, control, sender| {
        apply_house_control(
            &mut sim.session,
            &mut sim.houses,
            &sim.interner,
            &rules,
            0,
            control,
            sender,
        ) != HandOver::Refused
    };
    assert_eq!(r, 0);
    assert!(hand_over(&mut sim, ai, -1));
    assert_eq!(sim.house_control(russians), Some(ai));
    assert!(sim.session.sender_muted(i8::try_from(r).unwrap()));
    assert_eq!(
        sim.session.network_source_house(i8::try_from(r).unwrap()),
        Some(usize::from(r)),
        "a muted sender keeps its House for the lockstep"
    );
    assert_ne!(hash(&sim), before);
    assert_eq!(sim.house_control(americans), Some(HouseControl::Players));

    // The local player (sender `a`) takes the computer's House.
    let sender = sim.local_house_control_sender();
    assert_eq!(sender, i8::try_from(a).unwrap());
    assert!(hand_over(&mut sim, HouseControl::Players, sender));
    assert_eq!(sim.session.current_house(), Some(russians));
    assert!(sim.houses[&russians].player_control());
    assert!(!sim.houses[&americans].player_control());
    assert_eq!(sim.house_control(russians), Some(HouseControl::Players));
    assert_eq!(sim.house_control(americans), Some(HouseControl::Nobody));
}

/// Handing a House over drops the old controller's queue (its factories
/// are abandoned and refunded), and a House the computer gives back keeps
/// no AI latch or IQ, so no factory goes on starting the computer's choice
/// with the new owner's money.
#[test]
fn a_hand_over_leaves_no_queue_of_the_old_controller() {
    let (mut sim, rules, path, owner, yards) = three_yard_world(false);
    let hand = |sim: &mut Simulation, control| {
        let record = sim
            .encode_house_control_record(owner, 0, control, -1)
            .unwrap();
        execute(sim, &rules, record);
    };
    hand(&mut sim, HouseControl::StockAi(HouseDifficulty::Normal));
    let mut busy = 0;
    for _ in 0..20 {
        sim.advance_tick(&[], Some(&rules), Some(&path), None, 67);
        busy = busy.max(production_state(&sim, owner, &yards).1);
    }
    assert_eq!(busy, YARD_CELLS.len(), "the computer's yards build");
    assert!(
        sim.houses[&owner].economy().credits() < 1_000,
        "and pay for it"
    );
    hand(&mut sim, HouseControl::Nobody);
    let house = &sim.houses[&owner];
    assert_eq!(house.economy().credits(), 1_000, "its queue is refunded");
    assert!(!house.ai_activation().production);
    assert_eq!(house.current_iq(), 0);
    for frame in 0..300 {
        sim.advance_tick(&[], Some(&rules), Some(&path), None, 67);
        assert_eq!(
            production_state(&sim, owner, &yards),
            (1_000, 0, 0),
            "frame {frame}"
        );
    }
}

/// Online a record changes only what its sender may: a House no other
/// player commands, with its own sender (or none) as the new player.
/// Offline everything is the local player's.
#[test]
fn online_a_player_changes_only_houses_no_other_player_commands() {
    let rules = arena_rules("");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let russians = sim.interner.get("Russians").unwrap();
    let americans = sim.interner.get("Americans").unwrap();
    sim.houses.get_mut(&russians).unwrap().make_human();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
    sim.session.install_network_timing(10);
    sim.session
        .install_network_command_timing(0, std::num::NonZeroU8::new(1).unwrap(), [0, 1]);
    let (r, a) = (
        sim.houses.index_of(russians).unwrap(),
        sim.houses.index_of(americans).unwrap(),
    );
    let (r_sender, a_sender) = (i8::try_from(r).unwrap(), i8::try_from(a).unwrap());
    let may = |sim: &Simulation, source, issuer, target, new_sender| {
        network_issuer_may(&sim.session, &sim.houses, source, issuer, target, new_sender)
    };
    // Offline: anything.
    assert!(may(&sim, None, Some(americans), Some(r), 5));
    // Its own House, with no new player or itself.
    assert!(may(&sim, Some(a_sender), Some(americans), Some(a), -1));
    assert!(may(&sim, Some(a_sender), Some(americans), Some(a), a_sender));
    // Not the other player's House, and never another sender as the player.
    assert!(!may(&sim, Some(a_sender), Some(americans), Some(r), -1));
    assert!(!may(&sim, Some(a_sender), Some(americans), Some(a), r_sender));
    // Once the other player's House is the computer's, it may take it.
    assert!(
        apply_house_control(
            &mut sim.session,
            &mut sim.houses,
            &sim.interner,
            &rules,
            r as u8,
            HouseControl::StockAi(HouseDifficulty::Easy),
            -1,
        ) != HandOver::Refused
    );
    assert!(may(&sim, Some(a_sender), Some(americans), Some(r), a_sender));
    // A new House is anyone's to add.
    assert!(may(&sim, Some(a_sender), Some(americans), None, -1));
}

/// A House the computer already plays only changes its difficulty: its
/// queue stays, and nothing is refunded.
#[test]
fn a_new_ai_level_keeps_the_computers_queue() {
    let (mut sim, rules, path, owner, yards) = three_yard_world(true);
    for _ in 0..20 {
        sim.advance_tick(&[], Some(&rules), Some(&path), None, 67);
    }
    let before = production_state(&sim, owner, &yards);
    assert!(before.1 > 0, "the computer builds");
    // `Done`: its caller abandons no factory and hands over no base.
    assert_eq!(
        apply_house_control(
            &mut sim.session,
            &mut sim.houses,
            &sim.interner,
            &rules,
            0,
            HouseControl::StockAi(HouseDifficulty::Hard),
            -1,
        ),
        HandOver::Done
    );
    assert_eq!(
        sim.house_control(owner),
        Some(HouseControl::StockAi(HouseDifficulty::Hard))
    );
    assert_eq!(production_state(&sim, owner, &yards), before);
}
