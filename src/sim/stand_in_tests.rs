//! The computer playing a player's House in their place ([`super`]). No run of
//! the original game backs these expectations.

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
    rules_with("")
}

/// [`rules`] with these sections on top.
fn rules_with(sections: &str) -> RuleSet {
    let mut ini = IniFile::from_str(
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
    );
    ini.merge(&IniFile::from_str(sections));
    RuleSet::from_ini(&ini).expect("stand-in rules")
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
    for (index, house) in houses.iter().enumerate() {
        let house = sim.houses.get_mut(house).unwrap();
        house.assign_player_control(index == seat);
    }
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

/// [`rules`] by which a base lives on miners and its buildings can be sold.
fn rules_with_sales() -> RuleSet {
    let mut rules = rules_with(
        "[HARV]\nCost=1400\nResourceGatherer=yes\nPrerequisite=WEAP,REF\nTechLevel=1\nSpeed=4\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n[POW]\nPower=100\n\
         [REF]\nResourceDestination=yes\nPrerequisite=POW\n\
         [WEAP]\nWeaponsFactory=yes\nFactory=UnitType\n",
    );
    for kind in ["CON", "POW", "REF", "BAR", "WEAP", "GUN"] {
        rules.set_buildup_control_for_test(kind, [0, 17, 3]);
    }
    rules
}

/// What stands in a base, by name.
fn standing(sim: &Simulation, house: InternedId) -> String {
    let buildings = sim.houses[&house].base_projection().buildings();
    let mut kinds: Vec<&str> = buildings
        .iter()
        .map(|&id| sim.substrate.entities.get(id).unwrap().type_ref())
        .map(|kind| sim.interner.resolve(kind))
        .collect();
    kinds.sort_unstable();
    kinds.join(" ")
}

/// Whether one of the House's factories has a `kind` in production.
fn builds(sim: &Simulation, house: InternedId, kind: &str) -> bool {
    let factories = sim.production.factories().iter_insertion_ordered();
    factories.into_iter().any(|factory| {
        let object = factory.object();
        factory.owner() == house
            && object.is_some_and(|object| sim.interner.resolve(object.type_id) == kind)
    })
}

/// Whether the computer has sent everything it had to one last attack.
fn hunting(sim: &Simulation, house: InternedId) -> bool {
    sim.houses[&house].strategy_emergency().all_to_hunt_bias()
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
                Command::Presence { here, reached } => {
                    sim.encode_presence_record(*sender, *here, *reached)
                }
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
                    now: PlayedBy::Computer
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
    for leaves in [Command::ExitMatch, Command::RemovePlayer { source: 2 }] {
        let (mut sim, [ann, bob, cat]) = online(&rules, 1);
        assert!(!sim.computer_would_take_over(cat));
        assert_eq!(play_on(&mut sim, &rules, 1, &[ann, bob, cat]), []);
        let output = frame(&mut sim, &rules, &[(cat, leaves)]);
        assert_eq!(handed_over(&output), []);
        assert_eq!(play_on(&mut sim, &rules, 3, &[ann, bob]), []);
        assert!(sim.houses[&cat].stand_in().is_none() && sim.houses[&cat].is_defeated());
    }

    let (mut sim, [ann, bob, cat]) = game(&rules, ScenarioGameMode::Lan, 1);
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

/// What a base lost under its player says nothing of how it fares now: the
/// computer judges by what it loses itself.
#[test]
fn what_was_lost_before_is_not_the_computers_loss() {
    let rules = rules();
    let (mut sim, [ann, ..]) = game(&rules, ScenarioGameMode::Lan, 1);
    let lost = crate::sim::house_state::MatchStatistics::from_totals_for_test(0, 0, 0, 8, 0);
    sim.houses.get_mut(&ann).unwrap().set_stats_for_test(lost);
    frame(&mut sim, &rules, &[(ann, Command::ExitMatch)]);
    let commander = sim.houses[&ann].vera_commander().unwrap();
    assert_eq!(commander.army.strategy.losses, 8);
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
                now: PlayedBy::Player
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

/// A computer without a factory sells everything for one last attack. Not a
/// base its player only handed over.
#[test]
fn a_handed_over_base_without_a_factory_stands() {
    let rules = rules_with_sales();
    let (mut sim, [ann, ..]) = game(&rules, ScenarioGameMode::Skirmish, 0);
    let yard = sim.houses[&ann].base_projection().buildings()[0];
    sim.despawn_entity_for_test(yard);
    // No computer gives up in the first 900 frames.
    for _ in 0..900 {
        frame(&mut sim, &rules, &[]);
    }
    for level in [AiDifficulty::Vera, AiDifficulty::Easy, AiDifficulty::Hard] {
        frame(&mut sim, &rules, &[(ann, hand_over(0, computer(level)))]);
        for _ in 0..200 {
            frame(&mut sim, &rules, &[]);
        }
        assert_eq!(standing(&sim, ann), "BAR GUN POW POW", "{level:?}");
        assert!(!hunting(&sim, ann), "{level:?}");
    }
    let house = sim.houses.get_mut(&ann).unwrap();
    house.forget_stand_in_for_test();
    for _ in 0..200 {
        frame(&mut sim, &rules, &[]);
    }
    assert_eq!(standing(&sim, ann), "", "its own base it gives up");
    assert!(hunting(&sim, ann));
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

/// [`game`] online, at ten frames a second, where the players' games say that
/// they are here.
fn online(rules: &RuleSet, seat: usize) -> (Simulation, [InternedId; 3]) {
    let (mut sim, houses) = game(rules, ScenarioGameMode::Lan, seat);
    let every_frame = std::num::NonZeroU8::new(1).unwrap();
    sim.session
        .install_network_command_timing(0, every_frame, 0..3);
    sim.session.configure_sequenced_clock(10);
    assert_eq!(sim.sign_frames(), 30);
    assert_eq!(sim.signing_house(), Some(houses[seat]));
    (sim, houses)
}

/// What the game of a player who is up with the match says of them.
fn here(sim: &Simulation) -> Command {
    Command::Presence {
        here: true,
        reached: sim.session.binary_frame(),
    }
}

fn leaving_for_now(sim: &Simulation) -> Command {
    Command::Presence {
        here: false,
        reached: sim.session.binary_frame(),
    }
}

/// Who took over which House in this frame.
fn handed_over(output: &SimFrameOutput) -> Vec<(InternedId, PlayedBy)> {
    output
        .lifecycle_outputs
        .iter()
        .filter_map(|output| match output {
            LifecycleOutput::HouseHandedOver { owner, now } => Some((*owner, *now)),
            _ => None,
        })
        .collect()
}

/// Plays on for this many seconds, while the games of `present` give their
/// signs, and lists what changed hands.
fn play_on(
    sim: &mut Simulation,
    rules: &RuleSet,
    seconds: u32,
    present: &[InternedId],
) -> Vec<(InternedId, PlayedBy)> {
    let mut changes = Vec::new();
    for tick in 0..seconds * 10 {
        let orders: Vec<_> = present
            .iter()
            .filter(|_| tick % sim.sign_frames() == 0)
            .map(|&player| (player, here(sim)))
            .collect();
        changes.extend(handed_over(&frame(sim, rules, &orders)));
    }
    changes
}

/// Half a minute without a sign, and the computer plays on for a player, with
/// a teammate or without. A sign from a game that has caught up gives their
/// base back; one that still shows them the past doesn't.
#[test]
fn the_computer_plays_until_a_player_who_dropped_out_is_back() {
    let rules = rules();
    for away in [0, 2] {
        let (mut sim, houses) = online(&rules, 1);
        let gone = houses[away];
        let rest: Vec<_> = houses.into_iter().filter(|&house| house != gone).collect();
        assert_eq!(play_on(&mut sim, &rules, 60, &houses), []);
        assert_eq!(play_on(&mut sim, &rules, 26, &rest), []);
        assert!(sim.houses[&gone].is_human());
        assert_eq!(
            play_on(&mut sim, &rules, 9, &rest),
            [(gone, PlayedBy::ComputerUntilBack)]
        );
        let house = &sim.houses[&gone];
        assert_eq!(house.stand_in_level(), Some(AiDifficulty::Vera));
        assert!(!house.is_human() && house.is_player_seat());
        assert!(house.player_present() && house.player_may_return() && !house.left_game());

        // The match goes on, for as long as the relay keeps their place.
        assert_eq!(play_on(&mut sim, &rules, 120, &rest), []);
        for house in houses.map(|house| &sim.houses[&house]) {
            assert!(!house.has_won() && !house.has_lost());
            assert!(!house.is_defeated() && !house.is_to_die());
        }

        let behind = Command::Presence {
            here: true,
            reached: sim.session.binary_frame() - 40,
        };
        let output = frame(&mut sim, &rules, &[(gone, behind)]);
        assert_eq!(handed_over(&output), []);
        assert!(!sim.houses[&gone].is_human());
        let back = here(&sim);
        let output = frame(&mut sim, &rules, &[(gone, back)]);
        assert_eq!(handed_over(&output), [(gone, PlayedBy::Player)]);
        let house = &sim.houses[&gone];
        assert!(house.is_human() && house.stand_in().is_none());
        assert_eq!(house.ui_name(), &HouseUiName::handle(NAMES[away]));
        assert_eq!(play_on(&mut sim, &rules, 60, &houses), []);
    }
}

/// The time without a sign is what counts: someone whose game never came this
/// far is gone too, and a slow PC's player stays, however far it is behind.
#[test]
fn a_player_who_never_came_is_gone_and_a_slow_one_is_here() {
    let rules = rules();
    let (mut sim, [ann, bob, cat]) = online(&rules, 1);
    assert_eq!(play_on(&mut sim, &rules, 60, &[]), [], "nobody says a word");
    let mut changes = Vec::new();
    for tick in 0..400 {
        let mut orders = Vec::new();
        if tick % 30 == 0 {
            orders.push((bob, here(&sim)));
        }
        if tick % 60 == 0 {
            let reached = sim.session.binary_frame() / 2;
            orders.push((
                cat,
                Command::Presence {
                    here: true,
                    reached,
                },
            ));
        }
        changes.extend(handed_over(&frame(&mut sim, &rules, &orders)));
    }
    assert_eq!(changes, [(ann, PlayedBy::ComputerUntilBack)]);
    assert!(sim.houses[&cat].is_human());
}

/// A player who quits can say so: the computer plays at once.
#[test]
fn a_player_leaves_for_now_and_comes_back() {
    let rules = rules();
    let (mut sim, houses) = online(&rules, 1);
    let [ann, bob, cat] = houses;
    assert_eq!(play_on(&mut sim, &rules, 6, &houses), []);
    let leaves = leaving_for_now(&sim);
    let output = frame(&mut sim, &rules, &[(cat, leaves.clone())]);
    assert_eq!(handed_over(&output), [(cat, PlayedBy::ComputerUntilBack)]);
    assert!(sim.houses[&cat].player_may_return() && !sim.houses[&cat].left_game());
    assert!(!sim.quit_requested());
    // Again, on the way back in: it is with the computer already.
    let output = frame(&mut sim, &rules, &[(cat, leaves)]);
    assert_eq!(handed_over(&output), []);
    assert_eq!(play_on(&mut sim, &rules, 60, &[ann, bob]), []);
    let back = here(&sim);
    let output = frame(&mut sim, &rules, &[(cat, back)]);
    assert_eq!(handed_over(&output), [(cat, PlayedBy::Player)]);

    // On the player's own machine nothing ends: a game that comes back runs
    // through this order of its own again.
    let leaves = leaving_for_now(&sim);
    frame(&mut sim, &rules, &[(bob, leaves)]);
    assert!(!sim.quit_requested() && sim.houses[&bob].player_may_return());
    assert!(sim.take_executed_exit_owner().is_none());
}

/// Only a player with a base of their own to come back to, in a match that
/// goes on without them, leaves for now. Anyone else leaves as ever.
#[test]
fn who_can_leave_for_now() {
    let rules = rules();
    let (mut sim, [ann, bob, cat]) = online(&rules, 1);
    assert!(sim.local_player_may_come_back() && !sim.local_player_let_go());
    let leaves = leaving_for_now(&sim);
    frame(&mut sim, &rules, &[(bob, leaves)]);
    assert!(sim.local_player_let_go());
    // A game that is back, but still catches up, can be closed again.
    assert!(sim.local_player_may_come_back());

    // One who watches after a defeat is still there; one who left is not.
    frame(&mut sim, &rules, &[(ann, Command::Destruct)]);
    let gone = Command::RemovePlayer { source: 2 };
    frame(&mut sim, &rules, &[(cat, gone)]);
    play_on(&mut sim, &rules, 3, &[ann]);
    assert!(sim.houses[&ann].is_defeated() && sim.local_player_may_come_back());
    let gone = Command::RemovePlayer { source: 0 };
    frame(&mut sim, &rules, &[(ann, gone)]);
    assert!(!sim.local_player_may_come_back());

    // The last one there ends the match, though the others are only away.
    let (mut sim, _) = online(&rules, 1);
    for (away, last) in [(ann, false), (cat, true)] {
        assert!(sim.local_player_may_come_back());
        let leaves = leaving_for_now(&sim);
        frame(&mut sim, &rules, &[(away, leaves)]);
        assert_eq!(sim.local_player_may_come_back(), !last);
    }

    // Beaten, or without the option.
    let (mut sim, _) = online(&rules, 1);
    frame(&mut sim, &rules, &[(bob, Command::Destruct)]);
    assert!(!sim.local_player_may_come_back());
    let (mut sim, _) = online(&rules, 1);
    sim.session.game_options_mut_for_test().computer_takeover = false;
    assert!(!sim.local_player_may_come_back());
}

/// The relay takes a player who stayed away too long out of the match, under
/// that player's own name. Their base stays with a teammate, and goes without.
#[test]
fn a_player_who_stays_away_loses_their_place() {
    let rules = rules();
    for (away, kept) in [(0, true), (2, false)] {
        for quits in [false, true] {
            let (mut sim, houses) = online(&rules, 1);
            let gone = houses[away];
            let rest: Vec<_> = houses.into_iter().filter(|&house| house != gone).collect();
            frame(&mut sim, &rules, &[]);
            let leaves = leaving_for_now(&sim);
            frame(&mut sim, &rules, &[(gone, leaves)]);
            // Someone on the way back in may still leave for good, and blows
            // up no base that stays.
            assert_eq!(sim.computer_would_take_over(gone), kept);
            let order = if quits {
                Command::ExitMatch
            } else {
                Command::RemovePlayer {
                    source: away as i32,
                }
            };
            let output = frame(&mut sim, &rules, &[(gone, order)]);
            // The computer has it already, but the others waited until now.
            let told = kept.then_some((gone, PlayedBy::Computer));
            assert_eq!(handed_over(&output), Vec::from_iter(told));
            let house = &sim.houses[&gone];
            assert!(house.left_game() && !house.player_present() && !house.player_may_return());
            assert_eq!(!house.is_defeated() && !house.is_to_die(), kept);
            let back = here(&sim);
            frame(&mut sim, &rules, &[(gone, back)]);
            assert_eq!(play_on(&mut sim, &rules, 3, &rest), []);
            assert!(!sim.houses[&gone].is_human());
            assert_eq!(!sim.houses[&gone].is_defeated(), kept);
        }
    }
}

/// A base that was destroyed while its player was away is nobody's any more:
/// no line says that the computer plays it when the player's time is over.
#[test]
fn a_base_beaten_meanwhile_is_not_announced() {
    let rules = rules();
    for order in [Command::ExitMatch, Command::RemovePlayer { source: 0 }] {
        let (mut sim, [ann, bob, cat]) = online(&rules, 1);
        frame(&mut sim, &rules, &[]);
        let leaves = leaving_for_now(&sim);
        let output = frame(&mut sim, &rules, &[(ann, leaves)]);
        assert_eq!(handed_over(&output), [(ann, PlayedBy::ComputerUntilBack)]);
        sim.flag_house_to_die(ann);
        assert_eq!(play_on(&mut sim, &rules, 3, &[bob, cat]), []);
        assert!(sim.houses[&ann].is_defeated());

        // Coming back gives them nothing: the base is gone.
        let back = here(&sim);
        assert_eq!(handed_over(&frame(&mut sim, &rules, &[(ann, back)])), []);
        assert_eq!(handed_over(&frame(&mut sim, &rules, &[(ann, order)])), []);
        assert_eq!(play_on(&mut sim, &rules, 3, &[bob, cat]), []);
        let house = &sim.houses[&ann];
        assert!(house.is_defeated() && house.left_game() && !house.player_may_return());
        assert!(!sim.houses[&bob].is_defeated() && !sim.houses[&bob].is_to_die());
    }
}

/// A computer that can't pay for the refinery or the miner it needs sells its
/// base for it, the yard included, and attacks with the rest if that isn't
/// enough. For a player who may come back it sells only what the base can do
/// without, and only if that pays. When their time is over it plays as ever.
#[test]
fn a_poor_base_waits_for_its_player() {
    let rules = rules_with_sales();
    // The gun brings 300 and the barracks 250. A refinery takes a power plant
    // and more than 2000, a miner for the base that has one more than 1400.
    for (powered, mines, credits, left) in [
        (true, false, 1_450, "BAR CON GUN POW POW"),
        (true, false, 1_500, "CON POW POW"),
        (true, false, 1_750, "BAR CON POW POW"),
        (true, true, 850, "BAR CON GUN POW POW REF WEAP"),
        (true, true, 900, "CON POW POW REF WEAP"),
        (false, false, 1_750, "BAR CON GUN"),
    ] {
        let (mut sim, [ann, bob, cat]) = online(&rules, 1);
        if mines {
            sim.spawn_object("REF", "Ann", 8, 9, 0, &rules).unwrap();
            sim.spawn_object("WEAP", "Ann", 12, 9, 0, &rules).unwrap();
        }
        if !powered {
            for plant in sim.houses[&ann].base_projection().buildings()[3..].to_vec() {
                sim.despawn_entity_for_test(plant);
            }
        }
        let waits = standing(&sim, ann) == left;
        let house = sim.houses.get_mut(&ann).unwrap();
        house.economy_mut().set_credits_for_test(credits);
        frame(&mut sim, &rules, &[]);
        let leaves = leaving_for_now(&sim);
        frame(&mut sim, &rules, &[(ann, leaves)]);
        play_on(&mut sim, &rules, 30, &[bob, cat]);
        assert_eq!(standing(&sim, ann), left, "{credits} credits");
        assert_eq!(planned(&sim, &rules, ann, "CON"), [(cell(YARD), true)]);
        assert!(!hunting(&sim, ann));
        if waits {
            let gone = Command::RemovePlayer { source: 0 };
            frame(&mut sim, &rules, &[(ann, gone)]);
            play_on(&mut sim, &rules, 30, &[bob, cat]);
            assert_ne!(standing(&sim, ann), left, "it is the computer's own");
        } else {
            let wanted = if mines { "HARV" } else { "REF" };
            assert!(builds(&sim, ann, wanted), "it orders what it sold them for");
        }
    }
}

/// A teammate who is away still holds the place of one who left, and loses it
/// with their own.
#[test]
fn a_team_that_stays_away_goes_together() {
    let rules = rules();
    let (mut sim, houses) = online(&rules, 2);
    let [ann, bob, cat] = houses;
    frame(&mut sim, &rules, &[]);
    let leaves = leaving_for_now(&sim);
    frame(&mut sim, &rules, &[(ann, leaves)]);
    frame(&mut sim, &rules, &[(bob, Command::ExitMatch)]);
    for house in [ann, bob] {
        assert!(!sim.houses[&house].is_to_die() && !sim.houses[&house].is_defeated());
        assert!(!sim.houses[&house].is_human());
    }
    frame(
        &mut sim,
        &rules,
        &[(ann, Command::RemovePlayer { source: 0 })],
    );
    for house in [ann, bob] {
        assert!(sim.houses[&house].is_to_die() || sim.houses[&house].is_defeated());
    }
    assert!(!sim.houses[&cat].is_to_die() && !sim.houses[&cat].is_defeated());
}

/// The computer plays on for everyone at once if it must, and for someone who
/// plays against computers alone. Whoever was beaten and watches has no base
/// for it.
#[test]
fn the_computer_plays_on_when_nobody_is_there() {
    let rules = rules();
    let (mut sim, [ann, bob, cat]) = online(&rules, 1);
    frame(&mut sim, &rules, &[(bob, Command::Destruct)]);
    assert_eq!(play_on(&mut sim, &rules, 6, &[ann, bob, cat]), []);
    assert!(sim.houses[&bob].is_defeated());
    assert_eq!(play_on(&mut sim, &rules, 26, &[]), []);
    assert_eq!(
        play_on(&mut sim, &rules, 60, &[]),
        [ann, cat].map(|house| (house, PlayedBy::ComputerUntilBack))
    );
    assert_eq!(
        play_on(&mut sim, &rules, 60, &[cat]),
        [(cat, PlayedBy::Player)]
    );
    assert!(sim.houses[&bob].stand_in().is_none());
}

/// Two players share a base: either of them plays it on alone.
#[test]
fn a_shared_base_waits_for_nobody_while_one_of_them_plays() {
    let rules = rules();
    let shared = |seat: usize, source: i8| {
        let (mut sim, houses) = game(&rules, ScenarioGameMode::Lan, seat);
        sim.session
            .install_shared_house_sources_for_test(vec![0, 0, 1, 2], Some(source));
        let every_frame = std::num::NonZeroU8::new(1).unwrap();
        sim.session
            .install_network_command_timing(0, every_frame, 0..4);
        sim.session.configure_sequenced_clock(10);
        (sim, houses)
    };
    let (mut sim, [ann, bob, cat]) = shared(1, 2);
    let from = |source: i8, order: Command| {
        let Command::Presence { here, reached } = order else {
            panic!("a sign");
        };
        let record = crate::sim::command::PresenceRecord {
            house_id: source,
            frame: reached as i32,
            here,
            reached,
        };
        let record = record.encode().unwrap();
        (ann, Command::SynchronizedRecord { record })
    };
    let leaves = from(0, leaving_for_now(&sim));
    assert_eq!(handed_over(&frame(&mut sim, &rules, &[leaves])), []);
    for tick in 0..400 {
        let mut orders = Vec::new();
        if tick % 30 == 0 {
            let sign = here(&sim);
            orders = vec![from(1, sign.clone()), from(2, sign.clone()), from(3, sign)];
        }
        assert_eq!(handed_over(&frame(&mut sim, &rules, &orders)), []);
    }
    assert!(sim.houses[&ann].is_human());
    // Then neither of them.
    let mut changes = Vec::new();
    for tick in 0..340 {
        let mut orders = Vec::new();
        if tick % 30 == 0 {
            let sign = here(&sim);
            orders = vec![from(2, sign.clone()), from(3, sign)];
        }
        changes.extend(handed_over(&frame(&mut sim, &rules, &orders)));
    }
    assert_eq!(changes, [(ann, PlayedBy::ComputerUntilBack)]);
    let back = from(1, here(&sim));
    assert_eq!(
        handed_over(&frame(&mut sim, &rules, &[back])),
        [(ann, PlayedBy::Player)]
    );
    // The other one is still away, so this one is missed at once.
    let leaves = from(1, leaving_for_now(&sim));
    assert_eq!(
        handed_over(&frame(&mut sim, &rules, &[leaves])),
        [(ann, PlayedBy::ComputerUntilBack)]
    );
    for house in [bob, cat] {
        assert!(sim.houses[&house].is_human());
    }

    // On the machine of one of the two.
    let (mut sim, _) = shared(0, 0);
    let sign = from(1, here(&sim));
    frame(&mut sim, &rules, &[sign]);
    assert!(sim.others_play_local_base() && !sim.local_player_let_go());
    let leaves = from(0, leaving_for_now(&sim));
    assert_eq!(handed_over(&frame(&mut sim, &rules, &[leaves])), []);
    assert!(sim.others_play_local_base() && sim.local_player_let_go());
    assert!(sim.local_player_may_come_back());
    let leaves = from(1, leaving_for_now(&sim));
    frame(&mut sim, &rules, &[leaves]);
    assert!(!sim.others_play_local_base() && sim.local_player_may_come_back());
}

/// Whoever is left when both players of a base have quit is the last one
/// there, and can't come back either.
#[test]
fn nobody_waits_for_the_last_one_after_a_shared_base() {
    let rules = rules();
    let (mut sim, [_, bob, _]) = game(&rules, ScenarioGameMode::Lan, 1);
    sim.session
        .install_shared_house_sources_for_test(vec![0, 0, 1, 2], Some(2));
    let every_frame = std::num::NonZeroU8::new(1).unwrap();
    sim.session
        .install_network_command_timing(0, every_frame, 0..4);
    sim.session.configure_sequenced_clock(10);
    assert_eq!(sim.signing_house(), Some(bob));
    let ann = sim.houses.order()[0];
    for source in [3, 1, 0] {
        assert!(sim.local_player_may_come_back(), "{source} is still there");
        let record = crate::sim::command::PresenceRecord {
            house_id: source,
            frame: sim.session.binary_frame() as i32,
            here: false,
            reached: sim.session.binary_frame(),
        };
        let record = record.encode().unwrap();
        frame(
            &mut sim,
            &rules,
            &[(ann, Command::SynchronizedRecord { record })],
        );
    }
    assert!(!sim.local_player_may_come_back());
}

/// The sign that gives a player their base back and what they do next can come
/// in one frame.
#[test]
fn a_player_can_quit_in_the_frame_that_brings_them_back() {
    let rules = rules();
    for then in [PlayedBy::ComputerUntilBack, PlayedBy::Computer] {
        let (mut sim, [_, bob, _]) = online(&rules, 1);
        let leaves = leaving_for_now(&sim);
        frame(&mut sim, &rules, &[(bob, leaves.clone())]);
        let for_good = then == PlayedBy::Computer;
        let quits = if for_good { Command::ExitMatch } else { leaves };
        let back = here(&sim);
        let output = frame(&mut sim, &rules, &[(bob, back), (bob, quits)]);
        assert_eq!(handed_over(&output), [(bob, PlayedBy::Player), (bob, then)]);
        assert_eq!(sim.quit_requested(), for_good);
    }
}

/// Whoever watches may follow a player who is away, and sees the same match as
/// the players: what the absent one ordered before they dropped out does
/// nothing there either.
#[test]
fn a_watcher_can_follow_a_base_the_computer_plays() {
    let rules = rules();
    let mut games = [0, 1].map(|seat| online(&rules, seat).0);
    let [ann, bob, _] = online(&rules, 0).1;
    games[1].install_watcher();
    let mut tank = 0;
    for sim in &mut games {
        tank = sim.spawn_object("TANK", "Ann", 14, 14, 0, &rules).unwrap();
    }
    let plant = games[0].houses[&ann].base_projection().buildings()[2];
    let late = [
        Command::Move {
            entity_id: tank,
            target_rx: 14,
            target_ry: 28,
        },
        Command::SellBuilding { entity_id: plant },
    ];
    let every_game = |games: &mut [Simulation; 2], orders: &[Command]| {
        let orders: Vec<_> = orders.iter().map(|order| (ann, order.clone())).collect();
        for sim in games.iter_mut() {
            frame(sim, &rules, &orders);
        }
        let states = games.each_ref().map(Simulation::state_hash);
        assert_eq!(states[0], states[1]);
    };
    let leaves = leaving_for_now(&games[0]);
    every_game(&mut games, &[leaves]);
    assert!(games[1].follow_house(ann) && !games[1].houses[&ann].player_control());
    every_game(&mut games, &late);
    for _ in 0..40 {
        every_game(&mut games, &[]);
    }
    assert!(games[1].substrate.entities.get(plant).is_some());
    let back = here(&games[0]);
    every_game(&mut games, &[back]);
    assert!(games[1].houses[&ann].player_control());
    assert!(games[1].follow_house(bob) && games[1].houses[&bob].player_control());
    every_game(&mut games, &late);
}

/// What a player ordered before they dropped out reaches the match with their
/// connection, long after the computer took over: it does nothing. Once they
/// are back their orders count again.
#[test]
fn orders_sent_while_away_do_nothing() {
    let rules = rules();
    let (mut sim, [ann, ..]) = online(&rules, 0);
    let tank = sim.spawn_object("TANK", "Ann", 14, 14, 0, &rules).unwrap();
    let order = Command::Move {
        entity_id: tank,
        target_rx: 14,
        target_ry: 28,
    };
    let stands = |sim: &Simulation| {
        let tank = sim.substrate.entities.get(tank).unwrap();
        (tank.position.rx(), tank.position.ry())
    };
    frame(&mut sim, &rules, &[]);
    let leaves = leaving_for_now(&sim);
    frame(&mut sim, &rules, &[(ann, leaves)]);
    frame(&mut sim, &rules, &[(ann, order.clone())]);
    play_on(&mut sim, &rules, 6, &[]);
    assert_eq!(stands(&sim), (14, 14));
    let back = here(&sim);
    assert!(sim.can_issue_local_command(&back, &rules));
    frame(&mut sim, &rules, &[(ann, back)]);
    frame(&mut sim, &rules, &[(ann, order)]);
    play_on(&mut sim, &rules, 6, &[]);
    assert!(stands(&sim).1 > 14);
}

/// Nobody asks for signs without the option, and nothing follows from one.
/// A match that goes by them, but where nobody gives any, stays as it is: a
/// local network's, whose players wait for each other.
#[test]
fn a_match_without_signs_is_as_it_was() {
    let rules = rules();
    let (mut sim, houses) = online(&rules, 1);
    let mut other = sim.clone();
    for sim in [&mut sim, &mut other] {
        sim.session.game_options_mut_for_test().computer_takeover = false;
        assert_eq!(sim.signing_house(), None);
    }
    for tick in 0..400 {
        let signs = if tick % 30 == 0 {
            vec![(houses[1], here(&sim)), (houses[2], leaving_for_now(&sim))]
        } else {
            Vec::new()
        };
        assert_eq!(handed_over(&frame(&mut sim, &rules, &signs)), []);
        frame(&mut other, &rules, &[]);
        assert_eq!(sim.state_hash(), other.state_hash());
    }
    let (mut quiet, _) = online(&rules, 1);
    assert_eq!(play_on(&mut quiet, &rules, 60, &[]), []);
    assert!(quiet.session.player_signs().is_empty());
}

/// Every player's game sees the same, whoever drops out, comes back or quits.
#[test]
fn players_come_and_go_alike_in_every_game() {
    let rules = rules();
    let mut games: Vec<Simulation> = (0..3).map(|seat| online(&rules, seat).0).collect();
    let [ann, bob, cat] = online(&rules, 0).1;
    let mut changes = Vec::new();
    for tick in 0..900 {
        let now = here(&games[0]);
        let mut orders = Vec::new();
        if tick % 30 == 0 {
            orders.push((bob, now.clone()));
            // Ann drops out for a minute; Cat quits, comes back and is gone.
            if !(90..690).contains(&tick) {
                orders.push((ann, now.clone()));
            }
            if (0..150).contains(&tick) || (300..450).contains(&tick) {
                orders.push((cat, now));
            }
        }
        if tick == 155 {
            orders.push((cat, leaving_for_now(&games[0])));
        }
        if tick == 880 {
            orders.push((cat, Command::RemovePlayer { source: 2 }));
        }
        let told: Vec<_> = games
            .iter_mut()
            .map(|sim| handed_over(&frame(sim, &rules, &orders)))
            .collect();
        assert!(told.windows(2).all(|pair| pair[0] == pair[1]));
        changes.extend(told[0].iter().map(|&change| (tick, change)));
        let states: Vec<u64> = games.iter().map(|sim| sim.state_hash()).collect();
        assert!(
            states.windows(2).all(|pair| pair[0] == pair[1]),
            "frame {tick}: {states:?}"
        );
        // Each machine controls its own player's base, and only that one.
        for (seat, sim) in games.iter().enumerate() {
            let own = [ann, bob, cat][seat];
            for house in [ann, bob, cat] {
                let controls = house == own && sim.houses[&house].is_human();
                assert_eq!(sim.houses[&house].player_control(), controls);
            }
        }
    }
    let (away, back) = (PlayedBy::ComputerUntilBack, PlayedBy::Player);
    assert_eq!(
        changes,
        [
            (155, (cat, away)),
            (300, (cat, back)),
            (361, (ann, away)),
            (690, (ann, back)),
            (721, (cat, away)),
        ]
    );
}
