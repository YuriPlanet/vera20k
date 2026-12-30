//! The computer playing a player's House in their place ([`super`]). gamemd's
//! own takeover, for a player who leaves a modem game, is read from its code;
//! no native execution backs these expectations.

use super::*;
use crate::map::houses::HouseAllianceMap;
use crate::rules::ini_parser::IniFile;
use crate::sim::base_plan::unpack_base_plan_cell;
use crate::sim::command::CommandEnvelope;
use crate::sim::credit_income::available_money;
use crate::sim::house_diplomacy::HouseAllianceAdmission;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::{SimFrameOutput, TickLane};

const NAMES: [&str; 3] = ["Ann", "Bob", "Cat"];
const YARD: (u16, u16) = (5, 5);
const PLANTS: [(u16, u16); 2] = [(8, 5), (5, 9)];
const BARRACKS: (u16, u16) = (9, 9);
const GUN: (u16, u16) = (12, 5);

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nHarvesterUnit=HARV\nAIExtraRefineries=0,0,0\nAISlaveMinerNumber=1,1,1\n\
         AlliedBaseDefenseCounts=3,3,3\nSovietBaseDefenseCounts=0,0,0\nThirdBaseDefenseCounts=0,0,0\n\
         [AI]\nBuildConst=CON\nBuildPower=POW\nBuildRefinery=REF\nBuildBarracks=BAR\nBuildWeapons=WEAP\n\
         BuildRadar=RAD\nBuildTech=TECH\nAlliedBaseDefenses=GUN\n\
         [MultiplayerDialogSettings]\nAlliesAllowed=yes\n\
         [Countries]\n0=Americans\n[Sides]\nAllied=Americans\n[Americans]\nSide=Allied\n\
         [VehicleTypes]\n0=HARV\n1=TANK\n2=ARTY\n[HARV]\nOwner=Americans\nStrength=1\n\
         [TANK]\nOwner=Americans\nStrength=300\nSpeed=6\nSight=5\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [ARTY]\nOwner=Americans\nStrength=300\nSight=5\nPrimary=SHOT\n\
         [SHOT]\nDamage=1\nROF=1\nRange=6\nSpeed=100\nProjectile=SHELL\nWarhead=AP\n\
         [SHELL]\nInviso=yes\nImage=none\n[AP]\nVerses=100%\n\
         [BuildingTypes]\n0=CON\n1=POW\n2=REF\n3=BAR\n4=WEAP\n5=RAD\n6=TECH\n7=GUN\n\
         [CON]\nOwner=Americans\nStrength=500\nConstructionYard=yes\nFactory=BuildingType\nAIBuildThis=yes\nTechLevel=1\n\
         [POW]\nOwner=Americans\nStrength=100\nCost=600\nAIBuildThis=yes\nTechLevel=1\n\
         [REF]\nOwner=Americans\nStrength=100\nCost=2000\nAIBuildThis=yes\nTechLevel=1\n\
         [BAR]\nOwner=Americans\nStrength=100\nCost=500\nAIBuildThis=yes\nTechLevel=1\n\
         [WEAP]\nOwner=Americans\nStrength=100\nCost=2000\nAIBuildThis=yes\nTechLevel=1\n\
         [RAD]\nOwner=Americans\nStrength=100\nAIBuildThis=no\n\
         [TECH]\nOwner=Americans\nStrength=100\nAIBuildThis=no\n\
         [GUN]\nOwner=Americans\nStrength=100\nCost=600\nIsBaseDefense=yes\nAIBuildThis=yes\nTechLevel=1\n\
         [Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n",
    ))
    .expect("stand-in rules")
}

/// Ann and Bob against Cat, in the game of the player at `seat`. Ann has two
/// power plants, a barracks and a gun beside her yard; the others a yard each.
fn game(rules: &RuleSet, mode: ScenarioGameMode, seat: usize) -> (Simulation, [InternedId; 3]) {
    let mut sim = Simulation::with_seed(77);
    // The commander and the team scripts are crates above this one.
    sim.run_commanders_idle_for_test();
    sim.run_teams_without_scripts_for_test();
    sim.session.set_game_mode(mode);
    if mode.is_network() {
        sim.session.install_network_timing(10);
    }
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    let country = sim.interner.intern("Americans");
    let houses = NAMES.map(|name| {
        let house = sim.interner.intern(name);
        let mut state = HouseState::new(house, 0, Some(country), true, 10_000, 10);
        state.set_ui_name(HouseUiName::handle(name));
        sim.houses.register(state);
        house
    });
    sim.session.install_current_house(Some(houses[seat]));
    sim.houses
        .get_mut(&houses[seat])
        .unwrap()
        .assign_player_control(true);
    let team = |ally: &str| [ally.to_ascii_uppercase()].into_iter().collect();
    sim.install_house_alliances(
        HouseAllianceAdmission::Admitted(HouseAllianceMap::from([
            ("ANN".to_owned(), team("Bob")),
            ("BOB".to_owned(), team("Ann")),
        ])),
        rules,
    );
    sim.session.game_options_mut_for_test().computer_takeover = true;
    let base = [("CON", YARD), ("BAR", BARRACKS), ("GUN", GUN)];
    let plants = PLANTS.map(|cell| ("POW", cell));
    for (kind, (x, y)) in base.into_iter().chain(plants) {
        sim.spawn_object(kind, "Ann", x, y, 0, rules).expect(kind);
    }
    sim.spawn_object("CON", "Bob", 5, 24, 0, rules).unwrap();
    sim.spawn_object("CON", "Cat", 24, 24, 0, rules).unwrap();
    (sim, houses)
}

/// One frame with these orders, as every player's game runs them: each in the
/// bytes its player's game sends.
fn frame(
    sim: &mut Simulation,
    rules: &RuleSet,
    orders: &[(InternedId, Command)],
) -> SimFrameOutput {
    let tick = sim.session.tick() + 1;
    let orders: Vec<CommandEnvelope> = orders
        .iter()
        .map(|(sender, order)| {
            if order.uses_frame_ingress() {
                return CommandEnvelope::new(*sender, tick, order.clone());
            }
            let record = match order {
                Command::ExitMatch => sim.encode_exit_record(*sender),
                Command::Destruct => sim.encode_destruct_record(*sender),
                Command::RemovePlayer { source } => {
                    sim.encode_remove_player_record(*sender, *source)
                }
                Command::HandOver {
                    house_index,
                    controller,
                } => sim.encode_hand_over_record(*sender, *house_index, *controller),
                Command::SynchronizedRecord { record } => Some(record.clone()),
                Command::Move { .. } | Command::Attack { .. } => {
                    sim.encode_megamission_record(*sender, order)
                }
                order => sim.encode_object_action_record(*sender, order),
            };
            CommandEnvelope::synchronized(record.expect("an order the game sends"), tick)
        })
        .collect();
    sim.advance_app_frame(
        &orders,
        rules,
        33,
        TickLane::Ordinary,
        &mut FrameEffects::default(),
    )
    .expect("frame")
}

fn health(sim: &Simulation, id: u64) -> i32 {
    let (_, core) = sim.substrate.entities.get_with_core(id).unwrap();
    core.health().current()
}

fn hand_over(house_index: i32, controller: HouseController) -> Command {
    Command::HandOver {
        house_index,
        controller,
    }
}

fn computer(level: AiDifficulty) -> HouseController {
    HouseController::Computer {
        level: level.seat_code() as u8,
    }
}

/// The plan's entries of `kind`: where each goes, and whether it stands.
fn planned(
    sim: &Simulation,
    rules: &RuleSet,
    house: InternedId,
    kind: &str,
) -> Vec<((i16, i16), bool)> {
    let kind = rules.building_type_index(kind).unwrap();
    sim.houses[&house]
        .base_plan()
        .nodes()
        .iter()
        .filter(|node| node.type_or_control == kind)
        .map(|node| (unpack_base_plan_cell(node.packed_cell), node.filled))
        .collect()
}

fn cell((x, y): (u16, u16)) -> (i16, i16) {
    (x as i16, y as i16)
}

/// Leaving and losing the connection for good come to the same.
#[test]
fn the_computer_plays_a_leavers_base_on_for_their_teammate() {
    let rules = rules();
    for lost in [false, true] {
        let (mut sim, [ann, bob, _]) = game(&rules, ScenarioGameMode::Lan, 1);
        assert!(sim.computer_would_take_over(ann));
        let order = if lost {
            (bob, Command::RemovePlayer { source: 0 })
        } else {
            (ann, Command::ExitMatch)
        };
        let output = frame(&mut sim, &rules, &[order]);
        assert!(
            output
                .lifecycle_outputs
                .contains(&LifecycleOutput::HouseHandedOver {
                    owner: ann,
                    computer: true
                }),
            "everyone is told"
        );
        let house = &sim.houses[&ann];
        assert!(!house.is_to_die() && !house.is_defeated() && !house.has_lost());
        assert!(!house.is_human() && house.is_player_seat() && !house.player_present());
        assert_eq!(house.stand_in_level(), Some(AiDifficulty::Vera));
        assert_eq!(house.ui_name(), &HouseUiName::Computer);
        assert_eq!(house.name(), ann, "the House itself keeps its name");
        assert_eq!(available_money(&sim.houses, ann), 10_000);
        for _ in 0..30 {
            frame(&mut sim, &rules, &[]);
        }
        let house = &sim.houses[&ann];
        assert!(!house.is_defeated() && !house.has_lost());
        assert!(!sim.houses[&bob].has_lost() && !sim.houses[&bob].has_won());
    }
}

#[test]
fn each_standing_building_counts_once_in_the_new_plan() {
    let rules = rules();
    let (mut sim, [ann, ..]) = game(&rules, ScenarioGameMode::Lan, 1);
    frame(&mut sim, &rules, &[(ann, Command::ExitMatch)]);
    assert_eq!(planned(&sim, &rules, ann, "CON"), [(cell(YARD), true)]);
    assert_eq!(sim.houses[&ann].base_plan_center(), YARD);
    let plants = planned(&sim, &rules, ann, "POW");
    assert!(!plants.is_empty());
    for (index, plant) in plants.iter().enumerate() {
        match PLANTS.get(index) {
            Some(&stands) => assert_eq!(*plant, (cell(stands), true)),
            None => assert!(!plant.1, "a third plant is still to build"),
        }
    }
    assert_eq!(planned(&sim, &rules, ann, "BAR")[0], (cell(BARRACKS), true));
    assert!(
        planned(&sim, &rules, ann, "REF")
            .iter()
            .all(|entry| !entry.1),
        "it builds what is missing"
    );
    assert_eq!(planned(&sim, &rules, ann, "GUN"), [(cell(GUN), true)]);
}

/// Nobody is left to play for: the base goes, as it does without the option.
#[test]
fn a_base_without_a_teammate_goes_when_its_player_leaves() {
    let rules = rules();
    let (mut sim, [ann, bob, cat]) = game(&rules, ScenarioGameMode::Lan, 1);
    assert!(!sim.computer_would_take_over(cat));
    frame(&mut sim, &rules, &[(cat, Command::ExitMatch)]);
    assert!(sim.houses[&cat].stand_in().is_none());
    assert!(sim.houses[&cat].is_defeated() || sim.houses[&cat].is_to_die());

    // Bob's base is played on, until Ann, the last of the team, leaves too.
    let (mut sim, _) = game(&rules, ScenarioGameMode::Lan, 2);
    frame(&mut sim, &rules, &[(bob, Command::ExitMatch)]);
    assert!(sim.houses[&bob].stand_in().is_some());
    assert!(!sim.computer_would_take_over(ann));
    frame(&mut sim, &rules, &[(ann, Command::ExitMatch)]);
    for house in [ann, bob] {
        assert!(sim.houses[&house].is_defeated() || sim.houses[&house].is_to_die());
    }
    assert!(!sim.houses[&cat].is_defeated() && !sim.houses[&cat].is_to_die());
}

/// A beaten player who watches still holds their team's place, against
/// players and computers alike; the bases of the players who left go once
/// they leave as well.
#[test]
fn a_watching_teammate_keeps_the_base_in_the_match() {
    let rules = rules();
    for against_computers in [false, true] {
        let (mut sim, [ann, bob, cat]) = game(&rules, ScenarioGameMode::Lan, 1);
        let enemy = sim.houses.get_mut(&cat).unwrap();
        enemy.set_is_human_for_test(!against_computers);
        frame(&mut sim, &rules, &[(ann, Command::ExitMatch)]);
        frame(&mut sim, &rules, &[(bob, Command::Destruct)]);
        for _ in 0..30 {
            frame(&mut sim, &rules, &[]);
        }
        assert!(sim.houses[&bob].is_defeated(), "{against_computers}");
        assert!(!sim.houses[&ann].is_to_die() && !sim.houses[&ann].is_defeated());
        for house in [ann, bob, cat] {
            let house = &sim.houses[&house];
            assert!(!house.has_won() && !house.has_lost(), "the match goes on");
        }
        frame(&mut sim, &rules, &[(bob, Command::ExitMatch)]);
        assert!(sim.houses[&ann].is_to_die() || sim.houses[&ann].is_defeated());
    }
}

/// A unit of the taken-over base uncovers ground, and a shot at the base
/// later in the same frame looks its shooter up on the same map.
#[test]
fn a_taken_over_bases_units_explore_while_it_is_shot_at() {
    let rules = rules();
    for seat in [1, 2] {
        let (mut sim, [ann, _, cat]) = game(&rules, ScenarioGameMode::Lan, seat);
        let scout = sim.spawn_object("TANK", "Ann", 14, 14, 0, &rules).unwrap();
        let enemy = sim.spawn_object("ARTY", "Cat", 5, 13, 0, &rules).unwrap();
        let plant = *sim.houses[&ann]
            .base_projection()
            .buildings()
            .last()
            .unwrap();
        let explore = Command::Move {
            entity_id: scout,
            target_rx: 14,
            target_ry: 28,
        };
        let shoot = Command::Attack {
            attacker_id: enemy,
            target_id: plant,
        };
        frame(&mut sim, &rules, &[(ann, explore), (cat, shoot)]);
        frame(&mut sim, &rules, &[(ann, Command::ExitMatch)]);
        let state = |sim: &Simulation| {
            let map = sim.fog.by_owner().get(&ann).expect("Ann's map");
            let explored = (0..32 * 32)
                .filter(|cell| map.is_revealed(cell % 32, cell / 32))
                .count();
            (explored, health(sim, plant))
        };
        let before = state(&sim);
        for _ in 0..60 {
            frame(&mut sim, &rules, &[]);
        }
        let after = state(&sim);
        assert!(after.0 > before.0, "it goes on exploring");
        assert!(after.1 < before.1, "the enemy goes on shooting");
    }
}

/// The computer repairs what it took over, as it does what it builds.
#[test]
fn the_computer_repairs_the_buildings_it_finds() {
    let rules = rules();
    let (mut sim, [ann, bob, _]) = game(&rules, ScenarioGameMode::Lan, 1);
    let hit = [ann, bob].map(|house| {
        *sim.houses[&house]
            .base_projection()
            .buildings()
            .last()
            .unwrap()
    });
    for building in hit {
        let (_, health) = sim
            .substrate
            .entities
            .get_mut_with_health(building)
            .unwrap();
        health.set_for_test(60);
    }
    frame(&mut sim, &rules, &[(ann, Command::ExitMatch)]);
    for _ in 0..120 {
        frame(&mut sim, &rules, &[]);
    }
    assert!(health(&sim, hit[0]) > 60, "the computer repairs");
    assert_eq!(
        health(&sim, hit[1]),
        60,
        "a player's buildings wait for their order"
    );
}

/// VERA AI has an ore purifier's bonus for free as an opponent. The base it
/// plays for a player earns what theirs did.
#[test]
fn a_taken_over_base_gets_no_free_ore() {
    let rules = rules();
    let (mut sim, [ann, ..]) = game(&rules, ScenarioGameMode::Skirmish, 0);
    let purifiers = |sim: &Simulation| {
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            ann,
        )
    };
    assert_eq!(purifiers(&sim), 0);
    let vera = computer(AiDifficulty::Vera);
    frame(&mut sim, &rules, &[(ann, hand_over(0, vera))]);
    assert!(sim.houses[&ann].plays_commander());
    assert_eq!(purifiers(&sim), 0);
    // The same computer in a slot of its own.
    let mut opponent = sim.clone();
    let house = opponent.houses.get_mut(&ann).unwrap();
    house.forget_stand_in_for_test();
    assert_eq!(purifiers(&opponent), 1);
}

/// A map can tell a House to build its base, which sets the computers on the
/// players if a computer plays it. Not if it plays there for a player.
#[test]
fn a_maps_build_order_leaves_the_teams_as_they_are() {
    let rules = rules();
    for stand_in in [true, false] {
        let (mut sim, [ann, bob, cat]) = game(&rules, ScenarioGameMode::Skirmish, 0);
        for computer in [bob, cat] {
            let house = sim.houses.get_mut(&computer).unwrap();
            house.set_is_human_for_test(false);
        }
        if stand_in {
            let vera = computer(AiDifficulty::Vera);
            frame(&mut sim, &rules, &[(ann, hand_over(0, vera))]);
        }
        let told = if stand_in { ann } else { cat };
        let house = sim.houses.get_mut(&told).unwrap();
        house.base_plan_mut().rebuild([]);
        assert!(sim.trigger_auto_base_building(
            told,
            1,
            &rules,
            None,
            &mut FrameEffects::default()
        ));
        assert!(!sim.houses[&told].base_plan().nodes().is_empty());
        let sides_with = |other| sim.house_alliances.is_allied(&sim.interner, bob, other);
        assert_eq!((sides_with(ann), sides_with(cat)), (stand_in, !stand_in));
    }
}

/// The option is off by default, and off in a tournament game: everything
/// about a leaver is as it was.
#[test]
fn without_the_option_nothing_changes_hands() {
    let rules = rules();
    for tournament in [false, true] {
        let mode = if tournament {
            ScenarioGameMode::Wol
        } else {
            ScenarioGameMode::Lan
        };
        let (mut sim, [ann, bob, _]) = game(&rules, mode, 1);
        if tournament {
            crate::sim::world::sim_state_access::install_wol_start(
                &mut sim.session,
                1,
                Default::default(),
            );
        } else {
            sim.session.game_options_mut_for_test().computer_takeover = false;
        }
        assert!(!sim.computer_would_take_over(ann));
        frame(&mut sim, &rules, &[(ann, Command::ExitMatch)]);
        assert!(sim.houses[&ann].stand_in().is_none());
        assert!(sim.houses[&ann].is_human() && sim.houses[&ann].left_game());
        let (mut sim, _) = game(&rules, ScenarioGameMode::Lan, 1);
        sim.session.game_options_mut_for_test().computer_takeover = false;
        frame(
            &mut sim,
            &rules,
            &[(bob, Command::RemovePlayer { source: 0 })],
        );
        assert!(sim.houses[&ann].stand_in().is_none());
        assert!(sim.houses[&ann].is_to_die() || sim.houses[&ann].is_defeated());
    }
}

/// Each player's game shows another House as its own, and still holds the
/// same match: before, during and long after the computer takes a base over.
#[test]
fn every_players_game_stays_the_same() {
    let rules = rules();
    for lost in [false, true] {
        let mut games: Vec<Simulation> = (0..3)
            .map(|seat| game(&rules, ScenarioGameMode::Lan, seat).0)
            .collect();
        let [ann, bob, _] = game(&rules, ScenarioGameMode::Lan, 0).1;
        for tick in 0..400 {
            let orders = match tick {
                20 if lost => vec![(bob, Command::RemovePlayer { source: 0 })],
                20 => vec![(ann, Command::ExitMatch)],
                _ => Vec::new(),
            };
            // Ann's own game ends as she leaves, without counting that frame:
            // all it holds is still the others'.
            let playing = if tick > 20 { 1 } else { 0 };
            for sim in &mut games[playing..] {
                frame(sim, &rules, &orders);
            }
            let counting = if tick == 20 { 1 } else { playing };
            let states: Vec<u64> = games[counting..]
                .iter()
                .map(|sim| sim.state_hash())
                .collect();
            assert!(
                states.windows(2).all(|pair| pair[0] == pair[1]),
                "frame {tick}: {states:?}"
            );
            let held: Vec<_> = games[playing..]
                .iter()
                .map(|sim| sim.hash_owner_diagnostics_for_test())
                .collect();
            assert!(
                held.windows(2).all(|pair| pair[0] == pair[1]),
                "frame {tick}: {held:?}"
            );
        }
        assert!(games[1].houses[&ann].stand_in().is_some());
    }
}

#[test]
fn a_player_hands_their_base_over_and_takes_it_back() {
    let rules = rules();
    let (mut sim, [ann, ..]) = game(&rules, ScenarioGameMode::Skirmish, 0);
    let before = (
        sim.houses[&ann].difficulty(),
        sim.houses[&ann].ai_profile(),
        sim.houses[&ann].current_iq(),
        sim.houses[&ann].ai_activation(),
    );
    for level in [
        AiDifficulty::Easy,
        AiDifficulty::Normal,
        AiDifficulty::Hard,
        AiDifficulty::Vera,
    ] {
        // Straight from one level to the next, without playing in between.
        frame(&mut sim, &rules, &[(ann, hand_over(0, computer(level)))]);
        let house = &sim.houses[&ann];
        assert_eq!(house.stand_in_level(), Some(level));
        assert!(!house.is_human() && house.player_present());
        assert_eq!(house.stand_in().unwrap().difficulty(), before.0);
        assert_eq!(
            house.stand_in().unwrap().player_name(),
            &HouseUiName::handle("Ann")
        );
        assert_eq!(planned(&sim, &rules, ann, "CON"), [(cell(YARD), true)]);
        for _ in 0..20 {
            frame(&mut sim, &rules, &[]);
        }
        assert!(!sim.houses[&ann].has_lost() && !sim.houses[&ann].has_won());
    }
    // The computer had thrown everything it had at one enemy.
    let emergency = sim
        .houses
        .get_mut(&ann)
        .unwrap()
        .strategy_emergency_mut_for_test();
    emergency.set_mode_for_test(3);
    emergency.set_all_to_hunt_bias_for_test();
    let output = frame(
        &mut sim,
        &rules,
        &[(ann, hand_over(0, HouseController::Player))],
    );
    assert!(
        output
            .lifecycle_outputs
            .contains(&LifecycleOutput::HouseHandedOver {
                owner: ann,
                computer: false
            })
    );
    let emergency = sim.houses[&ann].strategy_emergency();
    assert_eq!((emergency.mode(), emergency.all_to_hunt_bias()), (0, false));
    let house = &sim.houses[&ann];
    assert!(house.is_human() && house.player_control() && house.stand_in().is_none());
    assert_eq!(house.stand_in_level(), None);
    assert_eq!(house.ui_name(), &HouseUiName::handle("Ann"));
    assert_eq!(
        (
            house.difficulty(),
            house.ai_profile(),
            house.current_iq(),
            house.ai_activation()
        ),
        before
    );
    assert!(house.base_plan().nodes().is_empty() && !house.plays_commander());
    assert_eq!(available_money(&sim.houses, ann), 10_000);
    // It stays a person's: nothing the computer began goes on.
    for _ in 0..200 {
        frame(&mut sim, &rules, &[]);
    }
    assert_eq!(available_money(&sim.houses, ann), 10_000);
    assert_eq!(sim.houses[&ann].base_projection().buildings().len(), 5);
}

/// A path its player planned would send a unit on a leg at a time for as long
/// as it lasts, whoever plays.
#[test]
fn units_leave_the_paths_their_player_planned() {
    let rules = rules();
    let (mut sim, [ann, ..]) = game(&rules, ScenarioGameMode::Skirmish, 0);
    let tank = sim.spawn_object("TANK", "Ann", 15, 10, 0, &rules).unwrap();
    let mut planned = [(18, 18), (18, 8)]
        .map(|(target_rx, target_ry)| {
            let leg = Command::Move {
                entity_id: tank,
                target_rx,
                target_ry,
            };
            sim.encode_planning_order_record(ann, &leg, None)
        })
        .to_vec();
    planned.push(sim.encode_plan_commit_record(ann));
    for record in planned {
        let record = record.expect("a planned path");
        frame(
            &mut sim,
            &rules,
            &[(ann, Command::SynchronizedRecord { record })],
        );
    }
    assert_eq!(sim.planning_paths(ann).len(), 1);
    let vera = computer(AiDifficulty::Vera);
    frame(&mut sim, &rules, &[(ann, hand_over(0, vera))]);
    assert!(sim.planning_paths(ann).is_empty());
}

/// A player who looks on may still group units on the number keys. The
/// computer's teams leave out what the shared group number holds, so theirs
/// stays beside it.
#[test]
fn groups_made_while_looking_on_leave_the_computer_its_units() {
    let rules = rules();
    let (mut sim, [ann, ..]) = game(&rules, ScenarioGameMode::Skirmish, 0);
    let tanks = [(15, 10), (17, 10)]
        .map(|(x, y)| sim.spawn_object("TANK", "Ann", x, y, 0, &rules).unwrap());
    let group = |group, tank: u64| Command::AssignControlGroup {
        group,
        entity_ids: vec![tank],
    };
    let numbers = |sim: &Simulation| {
        tanks.map(|tank| {
            let tank = sim.substrate.entities.get(tank).unwrap();
            (tank.control_group(), tank.object_group())
        })
    };
    frame(&mut sim, &rules, &[(ann, group(1, tanks[0]))]);
    assert_eq!(numbers(&sim), [(1, 1), (-1, -1)]);
    let vera = computer(AiDifficulty::Vera);
    frame(&mut sim, &rules, &[(ann, hand_over(0, vera))]);
    frame(&mut sim, &rules, &[(ann, group(2, tanks[1]))]);
    assert_eq!(numbers(&sim), [(1, -1), (2, -1)]);
    let back = hand_over(0, HouseController::Player);
    frame(&mut sim, &rules, &[(ann, back)]);
    assert_eq!(numbers(&sim), [(1, -1), (2, -1)]);
    frame(&mut sim, &rules, &[(ann, group(3, tanks[1]))]);
    assert_eq!(numbers(&sim), [(1, -1), (3, 3)]);
}

/// A replay goes from any point to any other: from after a take-over to
/// before it, and the other way round.
#[test]
fn a_replay_jumps_across_a_take_over() {
    let rules = rules();
    let start = || {
        let (mut sim, [ann, ..]) = game(&rules, ScenarioGameMode::Skirmish, 0);
        sim.play_computer_inputs().unwrap();
        (sim, ann)
    };
    let (before, ann) = start();
    let (mut after, _) = start();
    let effects = &mut FrameEffects::default();
    assert!(after.computer_takes_house(ann, AiDifficulty::Vera, false, &rules, effects));

    let mut restored = before.clone();
    restored.resume_computers(&after, &[None; 3]).unwrap();
    assert!(!restored.houses[&ann].plays_commander());
    let mut restored = after.clone();
    let stances = [Some(true), None, None];
    restored.resume_computers(&before, &stances).unwrap();
    assert!(restored.houses[&ann].commander_last_stand());

    // A point whose base is the player's holds no computer's decisions.
    let mut restored = before.clone();
    assert!(restored.resume_computers(&after, &stances).is_err());
}

/// Your own base only, in an offline match, and nothing a record can say
/// makes it more.
#[test]
fn a_hand_over_is_refused_for_anyone_elses_base() {
    let rules = rules();
    let vera = computer(AiDifficulty::Vera);
    let unknown = HouseController::Computer { level: 9 };
    for (mode, order) in [
        (ScenarioGameMode::Skirmish, hand_over(1, vera)),
        (ScenarioGameMode::Skirmish, hand_over(2, vera)),
        (ScenarioGameMode::Skirmish, hand_over(7, vera)),
        (ScenarioGameMode::Skirmish, hand_over(-1, vera)),
        (ScenarioGameMode::Skirmish, hand_over(0, unknown)),
        (
            ScenarioGameMode::Skirmish,
            hand_over(0, HouseController::Player),
        ),
        (ScenarioGameMode::Lan, hand_over(0, vera)),
    ] {
        let (mut sim, houses) = game(&rules, mode, 0);
        let (mut other, _) = game(&rules, mode, 0);
        frame(&mut sim, &rules, &[(houses[0], order.clone())]);
        frame(&mut other, &rules, &[]);
        for house in houses {
            assert!(sim.houses[&house].is_human(), "{order:?}");
            assert!(sim.houses[&house].stand_in().is_none(), "{order:?}");
        }
        assert_eq!(sim.state_hash(), other.state_hash(), "{order:?}");
    }
}

/// While the computer plays, its player's other orders do nothing; they can
/// still open the menu, where they take it back, set the speed and leave.
#[test]
fn a_player_who_looks_on_gives_no_orders() {
    let rules = rules();
    let (mut sim, [ann, ..]) = game(&rules, ScenarioGameMode::Skirmish, 0);
    let vera = computer(AiDifficulty::Vera);
    let plant = *sim.houses[&ann]
        .base_projection()
        .buildings()
        .last()
        .unwrap();
    let sell = Command::SellBuilding { entity_id: plant };
    assert!(sim.can_issue_local_command(&sell, &rules));
    frame(&mut sim, &rules, &[(ann, hand_over(0, vera))]);
    assert!(
        !sim.can_issue_local_command(&sell, &rules),
        "no unit answers it"
    );
    let speed = Command::SetGameSpeed { speed: 2 };
    for order in [
        hand_over(0, HouseController::Player),
        speed.clone(),
        Command::OpenOptions,
        Command::ExitMatch,
    ] {
        assert!(sim.can_issue_local_command(&order, &rules), "{order:?}");
    }
    frame(&mut sim, &rules, &[(ann, sell), (ann, speed)]);
    assert_eq!(sim.session.game_options().game_speed, 2);
    for _ in 0..60 {
        frame(&mut sim, &rules, &[]);
    }
    assert!(sim.substrate.entities.get(plant).is_some());
    assert!(sim.queue_options_request());
    assert!(
        frame(&mut sim, &rules, &[])
            .lifecycle_outputs
            .contains(&LifecycleOutput::OptionsRequested)
    );
    frame(&mut sim, &rules, &[(ann, Command::ExitMatch)]);
    assert!(sim.quit_requested());
}
