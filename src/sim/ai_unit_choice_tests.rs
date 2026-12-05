//! Replay of the chooser and harvester rows of `tools/ai_team_oracle.json`
//! against the computer's unit choices.
//!
//! Each row carries what the native run's stubs answered (CanBuild, Cost_Of
//! and the money, IsRecruitable, the draws); the Rust chooser must ask in
//! the same order and reach the same choice. The teams it tallies are those
//! the original asked for their needs (`Get_Needed_Types`); which teams
//! qualify (`TeamScriptState::wants_members`) rests on instruction reading.

use super::*;
use crate::sim::ai_team_creation::tests::{Draws, events, index};
use crate::sim::ai_team_creation::tests::{dword, flag, native_draws, rows};
use crate::sim::house_state::HouseState;
use serde_json::Value;

// Ares 100216A0 (hooks 0x4FEA60, 0x4FEEE0, 0x4FF210) draws
// `RandomRanged(0, 99)` first (`ares_the_choice_draws_a_percent`).
#[test]
fn the_choosers_match_the_original() {
    for (number, row) in rows("choosers").iter().enumerate() {
        let context = format!("{} chooser row {number}", row["kind"]);
        let teams = row["teams"].as_array().unwrap();
        let types = row["types"].as_array().unwrap();
        let tallied: Vec<(i32, Vec<usize>)> = events(row, "needed")
            .into_iter()
            .map(|asked| {
                let team = &teams[index(&asked[1])];
                // A needed type of another class (`["other", n]`) is not
                // this chooser's.
                let needed = team["needed"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_u64)
                    .map(|class_index| class_index as usize)
                    .collect();
                (dword(&team["created"]), needed)
            })
            .collect();
        let objects = row["objects"].as_array().unwrap();
        let mut asked_recruitable = Vec::new();
        let mut asked_can_build = Vec::new();
        let candidates = tally(
            types.len(),
            tallied,
            objects
                .iter()
                .enumerate()
                .map(|(slot, object)| (index(&object[0]), slot)),
            |slot| {
                asked_recruitable.push(slot);
                flag(&objects[slot][1])
            },
            dword(&row["money"]),
            |class_index| {
                asked_can_build.push(class_index);
                match dword(&types[class_index][0]) {
                    0 => CanBuild::No,
                    1 => CanBuild::Yes,
                    -1 => CanBuild::AtLimit,
                    other => panic!("CanBuild answers {other}"),
                }
            },
            |class_index| dword(&types[class_index][1]),
        );
        let native_can_build: Vec<usize> = events(row, "can_build")
            .into_iter()
            .map(|asked| index(&asked[1]))
            .collect();
        let native_recruitable: Vec<usize> = events(row, "recruitable")
            .into_iter()
            .map(|asked| index(&asked[1]))
            .collect();
        assert_eq!(
            asked_recruitable, native_recruitable,
            "{context}: IsRecruitable"
        );
        assert_eq!(asked_can_build, native_can_build, "{context}: CanBuild");
        let fill = dword(&row["fill"][index(&row["difficulty"])]);
        let mut draws = Draws::new(row);
        let choice = pick(&candidates, fill, false, |low, high| draws.draw(low, high));
        assert_eq!(draws.asked, native_draws(row), "{context}: draws");
        assert_eq!(choice.unwrap_or(-1), dword(&row["choice"]), "{context}");
    }
}

/// The executed gate (`0x004FEE59..0x004FEE89`) at the boundary draws of
/// each `FillEarliestTeamProbability`, the stock 100 among them: the earliest
/// team's type exactly when the native compare falls through.
#[test]
fn the_fill_earliest_gate_takes_the_native_draws() {
    let corpus = crate::test_fixture::json("tools/unit_draw_oracle.json");
    // The earliest team needs type 4; type 7 has the greater need.
    let candidates = [
        Candidate {
            index: 4,
            need: 1,
            earliest: 10,
        },
        Candidate {
            index: 7,
            need: 2,
            earliest: 20,
        },
    ];
    for row in corpus["fill_earliest"].as_array().unwrap() {
        let fill = dword(&row["fill_percent"]);
        let roll = dword(&row["draw"]);
        let mut draws = [roll, 0].into_iter();
        let choice = pick(&candidates, fill, false, |_, _| draws.next().unwrap());
        let earliest = row["earliest"].as_bool().unwrap();
        assert_eq!(
            choice,
            Some(if earliest { 4 } else { 7 }),
            "{fill}%, draw {roll:#x}"
        );
    }
}

#[test]
fn the_harvester_branch_matches_the_original() {
    let mut sim = Simulation::new();
    let name = sim.interner.intern("H0");
    for (number, row) in rows("harvester").iter().enumerate() {
        let mut house = HouseState::new(name, 0, None, flag(&row["human"]), 0, dword(&row["tech"]));
        house.set_player_control_for_test(flag(&row["control"]));
        // The fixture's harvester is vehicle 7; its refinery undeploys into
        // vehicle 9.
        let facts = HarvesterFacts {
            harvester: (flag(&row["harvester"]) && flag(&row["owned"]))
                .then(|| (7, dword(&row["harvester_tech"]))),
            refinery: flag(&row["refinery"]).then(|| flag(&row["undeploys"]).then_some(9)),
            gatherers: dword(&row["gatherers"]),
            destinations: dword(&row["destinations"]),
            harvesters_per_refinery: dword(&row["per_refinery"]),
            slave_miners: dword(&row["slave_miners"]),
            current_iq: dword(&row["iq"]),
            iq_harvester: dword(&row["iq_harvester"]),
            no_ore: flag(&row["no_ore"]),
            human: house.is_controlled_by_human(
                crate::sim::scenario_session::ScenarioGameMode::from_game_mode(dword(
                    &row["game_mode"],
                ))
                .stock_rule_policy(None),
            ),
            tech_level: house.tech_level(),
        };
        for ares in [false, true] {
            // Ares 10023410 compares the TechLevels signed.
            if ares
                && let Some((_, harvester_tech)) = facts.harvester
                && ((harvester_tech as u32) <= (facts.tech_level as u32))
                    != (harvester_tech <= facts.tech_level)
            {
                continue;
            }
            let decision = harvester_decision(&facts, ares);
            assert_eq!(
                decision.unwrap_or(-1),
                dword(&row["choice"]),
                "harvester row {number}, ares {ares}"
            );
            // Past the branch, the team pass (no candidates here) draws once.
            assert_eq!(
                native_draws(row).len(),
                usize::from(decision.is_none()),
                "harvester row {number}: draws"
            );
        }
    }
}

/// Ares 100216A0: the first draw is `RandomRanged(0, 99)`, below
/// `FillEarliestTeamProbability` the earliest team's type (4), else a second
/// draw among the most needed (7); and 10023410 admits a harvester with a
/// negative TechLevel, which gamemd's unsigned compare refuses.
#[test]
fn ares_the_choice_draws_a_percent() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let candidates = [
        Candidate {
            index: 4,
            need: 1,
            earliest: 10,
        },
        Candidate {
            index: 7,
            need: 2,
            earliest: 20,
        },
    ];
    for (roll, choice) in [(49, 4), (50, 7)] {
        let mut asked = Vec::new();
        let mut draws = [roll, 0].into_iter();
        let picked = pick(&candidates, 50, true, |low, high| {
            asked.push((low, high));
            draws.next().unwrap()
        });
        assert_eq!(picked, Some(choice), "draw {roll}");
        assert_eq!(asked[0], (0, 99));
    }
    let facts = HarvesterFacts {
        harvester: Some((7, -1)),
        refinery: Some(None),
        gatherers: 0,
        destinations: 1,
        harvesters_per_refinery: 2,
        slave_miners: 0,
        current_iq: 5,
        iq_harvester: 0,
        no_ore: false,
        human: false,
        tech_level: 10,
    };
    assert_eq!(harvester_decision(&facts, true), Some(7));
}

/// A state saved before the NPSE naval slot existed keeps its land channel and
/// loads the naval one as "no choice".
#[test]
fn a_saved_state_without_the_naval_slot_loads_as_none() {
    let choices: HouseAiUnitChoices =
        serde_json::from_str(r#"{"unit":0,"infantry":-1,"aircraft":-1}"#).unwrap();
    assert_eq!(choices.get(UnitChoiceKind::Unit), 0);
    assert_eq!(choices.get(UnitChoiceKind::NavalUnit), -1);
    let round_trip: HouseAiUnitChoices =
        serde_json::from_str(&serde_json::to_string(&choices).unwrap()).unwrap();
    assert_eq!(round_trip, choices);
    let mut restarted = choices;
    restarted.set(UnitChoiceKind::NavalUnit, 1);
    restarted.clear_all();
    assert_eq!(restarted.get(UnitChoiceKind::Unit), -1);
    assert_eq!(
        restarted.get(UnitChoiceKind::NavalUnit),
        1,
        "native restart preserves an unconsumed naval choice"
    );
}

/// NPSE 2.0 House Update C33AB0 asks both channels without a shipyard
/// gate; both calls share the harvester return at C339D0..C33A34. The
/// fixture's `DisableParallelAIQueues=no` is the NPatch key that turns the
/// per-game switch on.
#[test]
fn naval_choice_runs_the_shared_harvester_branch_without_a_shipyard() {
    use crate::rules::ini_parser::IniFile;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nDisableParallelAIQueues=no\nHarvesterUnit=SHIP\n\
         AISlaveMinerNumber=1,1,1\n\
         [IQ]\nHarvester=0\n[Countries]\n0=AI\n[AI]\nSide=GDI\n\
         [VehicleTypes]\n0=SHIP\n[SHIP]\nOwner=AI\nNaval=yes\nTechLevel=1\n",
    ))
    .unwrap();
    assert!(
        rules.npatch(),
        "the fixture's NPatch key turns the switch on"
    );
    let mut sim = Simulation::with_seed(39);
    let owner = sim.interner.intern("AI");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), false, 1_000, 10));
    crate::sim::ai_base_building::update_production_choices(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &sim.team_script_vm,
        &mut sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        &sim.ext_modules,
        &rules,
        owner,
        None,
    );
    let choices = sim.houses[&owner].ai_unit_choices();
    assert_eq!(choices.get(UnitChoiceKind::Unit), -1);
    assert_eq!(choices.get(UnitChoiceKind::NavalUnit), 0);
}

/// Original RA2 rules (`-ra2`) for country `Comp`: harvester HARV, `[AI]
/// BuildRefinery=REF,REF2` and a scalar `HarvestersPerRefinery=3`.
fn ra2_harvester_rules() -> RuleSet {
    use crate::rules::ini_parser::IniFile;

    let ini = IniFile::from_str(
        "[General]\nHarvesterUnit=HARV\nHarvestersPerRefinery=3\n\
         [IQ]\nHarvester=0\n[Countries]\n0=Comp\n[Comp]\nSide=GDI\n\
         [AI]\nBuildRefinery=REF,REF2\n\
         [VehicleTypes]\n0=MCV\n1=HARV\n[HARV]\nOwner=Comp\nTechLevel=1\n\
         [BuildingTypes]\n0=REF\n1=REF2\n[REF]\nOwner=Comp\n[REF2]\nOwner=Comp\n",
    );
    crate::util::ra2_launch::set_override(true);
    let rules = RuleSet::from_ini(&ini);
    crate::util::ra2_launch::clear_override();
    rules.unwrap()
}

/// The Unit choice house `Comp`'s chooser block makes at `frame` with
/// `harvesters` HARV and one REF2 on the map.
fn chooser_block_unit_choice(rules: &RuleSet, frame: u32, harvesters: i32) -> i32 {
    let mut sim = Simulation::with_seed(5);
    let owner = sim.interner.intern("Comp");
    let harvester = sim.interner.intern("HARV");
    let refinery = sim.interner.intern("REF2");
    sim.session.set_binary_frame_for_test(frame);
    let house = sim
        .houses
        .register(HouseState::new(owner, 0, Some(owner), false, 1_000, 10));
    let tracking = house.tracking_mut_for_test();
    tracking.set_active_for_test(EntityCategory::Unit, harvester, harvesters);
    tracking.set_active_for_test(EntityCategory::Structure, refinery, 1);
    crate::sim::ai_base_building::update_production_choices(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &sim.team_script_vm,
        &mut sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        &sim.ext_modules,
        rules,
        owner,
        None,
    );
    sim.houses[&owner]
        .ai_unit_choices()
        .get(UnitChoiceKind::Unit)
}

/// Original RA2's harvester branch (game.exe `0x004E9C90`): one
/// `HarvestersPerRefinery=` for every difficulty (the house plays Normal)
/// against its on-map HARV and its first two BuildRefinery= buildings.
#[test]
fn ra2_keeps_harvesters_per_refinery_on_the_map() {
    let rules = ra2_harvester_rules();
    assert_eq!(rules.ra2_harvesters_per_refinery, 3);
    assert_eq!(chooser_block_unit_choice(&rules, 0, 2), 1, "2 < 3 * 1");
    assert_eq!(chooser_block_unit_choice(&rules, 0, 3), -1, "3 = 3 * 1");
}

/// Original RA2's chooser block runs every frame (`HouseClass::AI @
/// 0x004E4110`, `0x004E4C23..0x004E4DE9`); gamemd's every eighth.
#[test]
fn ra2_chooses_production_on_every_frame() {
    let mut rules = ra2_harvester_rules();
    assert_eq!(chooser_block_unit_choice(&rules, 1, 2), 1);
    rules.set_ra2_for_test(false);
    assert_eq!(chooser_block_unit_choice(&rules, 1, 2), -1);
}
