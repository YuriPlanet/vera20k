//! Replay of the chooser and harvester rows of `tools/ai_team_oracle.json`
//! against the computer's unit choices.
//!
//! Each row carries what the native run's stubs answered (CanBuild, Cost_Of
//! and the money, IsRecruitable, the draws); the Rust chooser must ask in
//! the same order and reach the same choice. The teams it tallies are those
//! the original asked for their needs (`Get_Needed_Types`); which teams
//! qualify (`TeamScriptState::wants_members`) rests on instruction reading.

use super::*;
use crate::sim::ai_team_oracle_fixture::{Draws, dword, events, flag, index, native_draws, rows};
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
                .map(|(slot, object)| (index(&object[0]), &[][..], slot)),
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
        assert_eq!(draws.asked(), native_draws(row), "{context}: draws");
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
        &*sim.team_script_vm,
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
        &*sim.team_script_vm,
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

#[test]
fn smart_macro_defers_harvester_behavior_and_isolation() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[General]\nHarvesterUnit=HARV\nHarvestersPerRefinery=2,2,2\n\
         [IQ]\nHarvester=0\n\
         [AI]\nBuildRefinery=NAREFN\n\
         [Countries]\n0=Russians\n1=Americans\n\
         [Russians]\nSide=Nod\n[Americans]\nSide=GDI\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [120mm]\nDamage=90\nROF=60\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=HTNK\n1=HARV\n\
         [HTNK]\nStrength=400\nCost=900\nSpeed=6\nOwner=Russians\nTechLevel=1\nPrimary=120mm\n\
         [HARV]\nStrength=600\nCost=1400\nSpeed=4\nOwner=Russians\nTechLevel=1\nHarvester=yes\nResourceGatherer=yes\n\
         [BuildingTypes]\n0=NAREFN\n1=NAWEAP\n\
         [NAREFN]\nStrength=900\nCost=2000\nOwner=Russians\nTechLevel=1\nRefinery=yes\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Russians\nTechLevel=1\nFactory=UnitType\n",
    ))
    .unwrap();

    let mut sim = rival_arena_with_size(&rules, 71, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.get("Russians").unwrap();
    let ref_idx = rules.object("NAREFN").unwrap().base_plan_type_index;
    let harv_idx = rules
        .type_array_index(ObjectCategory::Vehicle, "HARV")
        .unwrap();

    {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(2_000);
        house.ai_production_mut().set_for_test(0, ref_idx, true);
    }
    sim.spawn_object("NAREFN", "Russians", 8, 8, 0, &rules)
        .unwrap();

    let defers = |sim: &Simulation| {
        smart_macro_defers_harvester(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.houses,
            &rules,
            owner,
            harv_idx,
        )
    };

    // 0 gatherers: never defer (emergency economy recovery), even with refinery chosen.
    assert!(
        !defers(&sim),
        "must never defer harvester when the house has zero gatherers"
    );

    // 1 gatherer + chosen refinery (cost 2000) + harvester (1400): defers at 2000, allows at 3400.
    sim.spawn_object("HARV", "Russians", 12, 8, 0, &rules)
        .unwrap();
    assert!(
        defers(&sim),
        "1 gatherer with chosen refinery and 2000 credits must defer harvester"
    );
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .add_credits(1_400);
    assert!(
        !defers(&sim),
        "1 gatherer with credits covering both chosen refinery and harvester must not defer"
    );

    // 1 gatherer + commander.wanted_building() == refinery (not yet chosen): still defers,
    // UNLESS the refinery's BasePlanNode already reached FAILED_SITES retries.
    {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.economy_mut().spend_money(1_400);
        house.ai_production_mut().clear_building_choice();
        house
            .vera_commander_mut()
            .unwrap()
            .set_wanted_building_for_test(Some(ref_idx));
    }
    assert!(
        defers(&sim),
        "1 gatherer with wanted_building refinery must defer to prevent refinery/harvester deadlock"
    );
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![crate::sim::base_plan::BasePlanNode {
            type_or_control: ref_idx,
            packed_cell: 0,
            filled: false,
            retry_count: crate::sim::commander_state::FAILED_SITES,
        }]);
    assert!(
        !defers(&sim),
        "1 gatherer must NOT defer when wanted_building refinery has exhausted FAILED_SITES"
    );
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(Vec::new());

    // 2 gatherers: wanted_building alone does NOT defer once combat_vehicles >= gatherers,
    // but combat_vehicles < gatherers DOES defer when cash < 2 * harvester_cost (2800).
    sim.spawn_object("HARV", "Russians", 14, 8, 0, &rules)
        .unwrap();
    assert!(
        defers(&sim),
        "2 gatherers with 0 combat vehicles and 2000 credits (< 2800) must defer extra harvester"
    );
    sim.spawn_object("HTNK", "Russians", 16, 8, 0, &rules)
        .unwrap();
    sim.spawn_object("HTNK", "Russians", 18, 8, 0, &rules)
        .unwrap();
    assert!(
        !defers(&sim),
        "2 gatherers with 2 combat vehicles must not be deferred solely by wanted_building refinery"
    );

    // 2 gatherers + Plan::reserve = 1500: defers at 2000 (< 1500 + 1400), allows at 2900.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .vera_commander_mut()
        .unwrap()
        .plan_mut_for_test()
        .reserve = 1_500;
    assert!(
        defers(&sim),
        "2 gatherers must respect commander Plan::reserve"
    );
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .add_credits(900);
    assert!(
        !defers(&sim),
        "2 gatherers with credits >= reserve + harvester_cost must not defer"
    );

    // Strict isolation: Original AI never defers, and Normal VERA AI (`plays_commander == false`)
    // skips the commander filter in `choose`.
    {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.economy_mut().spend_money(1_500);
        house.ai_production_mut().set_for_test(0, ref_idx, true);
        house.play_ai_profile(AiProfile::Original, &rules, 0, 0);
    }
    assert!(
        !defers(&sim),
        "Original AI must never be deferred by smart_macro_defers_harvester"
    );
    {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Normal);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        assert!(
            !house.plays_commander(),
            "VERA Normal difficulty does not run the commander"
        );
    }
}

#[test]
fn a_considered_type_covers_the_need_it_is_listed_as() {
    let candidates = tally(
        2,
        [(0, vec![1])],
        [(0, &[1][..], ())],
        |_| true,
        100,
        |_| CanBuild::Yes,
        |_| 0,
    );
    assert!(
        candidates.is_empty(),
        "an existing type considered as the needed type satisfies it"
    );
}

#[test]
fn the_exact_type_wins_before_the_considered_list() {
    let candidates = tally(
        3,
        [(0, vec![0, 1])],
        [(0, &[1][..], ())],
        |_| true,
        100,
        |_| CanBuild::Yes,
        |_| 0,
    );
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.index)
            .collect::<Vec<_>>(),
        [1],
        "the object covers its own type before the listed one"
    );
}

#[test]
fn the_considered_list_is_tried_in_ini_order() {
    let candidates = tally(
        3,
        [(0, vec![1, 2])],
        [(0, &[2, 1][..], ())],
        |_| true,
        100,
        |_| CanBuild::Yes,
        |_| 0,
    );
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.index)
            .collect::<Vec<_>>(),
        [1],
        "the first listed type with need left is covered; the later one stays"
    );
}

/// `ExpandEarly=` (the selectable VERA AI): with two harvesters, no fighting
/// vehicle and less than two harvesters' cost, its next harvester does not
/// wait for fighting vehicles, as it does without the key.
#[test]
fn expand_early_harvesters_do_not_wait_for_fighting_vehicles() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[General]\nHarvesterUnit=HARV\nHarvestersPerRefinery=2,2,2\n\
         [IQ]\nHarvester=0\n\
         [AI]\nBuildRefinery=NAREFN\n\
         [Countries]\n0=Russians\n1=Americans\n\
         [Russians]\nSide=Nod\n[Americans]\nSide=GDI\n\
         [VehicleTypes]\n0=HARV\n1=HTNK\n\
         [HTNK]\nStrength=400\nCost=900\nSpeed=6\nOwner=Russians\nTechLevel=1\n\
         [HARV]\nStrength=600\nCost=1400\nSpeed=4\nOwner=Russians\nTechLevel=1\nHarvester=yes\nResourceGatherer=yes\n\
         [BuildingTypes]\n0=NAREFN\n1=NAWEAP\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Russians\nTechLevel=1\nFactory=UnitType\n\
         [NAREFN]\nStrength=900\nCost=2000\nOwner=Russians\nTechLevel=1\nRefinery=yes\nResourceDestination=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 71, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.get("Russians").unwrap();
    let harv_idx = rules
        .type_array_index(ObjectCategory::Vehicle, "HARV")
        .unwrap();
    sim.spawn_object("NAREFN", "Russians", 8, 8, 0, &rules)
        .unwrap();
    sim.spawn_object("HARV", "Russians", 12, 8, 0, &rules)
        .unwrap();
    sim.spawn_object("HARV", "Russians", 14, 8, 0, &rules)
        .unwrap();
    let defers = |sim: &mut Simulation, profile: AiProfile| {
        {
            let house = sim.houses.get_mut(&owner).unwrap();
            house.set_country_for_test(Some(owner));
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.play_ai_profile(profile, &rules, 0, 0);
            house.economy_mut_for_test().set_credits_for_test(2_000);
        }
        smart_macro_defers_harvester(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.houses,
            &rules,
            owner,
            harv_idx,
        )
    };
    assert!(
        defers(&mut sim, AiProfile::Vera),
        "without ExpandEarly= the harvester waits for fighting vehicles"
    );
    assert!(
        !defers(&mut sim, AiProfile::Adaptive),
        "with ExpandEarly= it does not"
    );

    // With room for an extra harvester, exercise the chooser itself. It
    // can start the tank with the remaining credits, then the miner when
    // enough cash arrives.
    sim.spawn_object("NAREFN", "Russians", 8, 14, 0, &rules)
        .unwrap();
    sim.spawn_object("NAWEAP", "Russians", 18, 14, 0, &rules)
        .unwrap();
    let tank = rules
        .type_array_index(ObjectCategory::Vehicle, "HTNK")
        .unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.vera_commander_mut().unwrap().plan_mut_for_test().unit = vec![tank];
    for (money, expected) in [(1_000, tank), (1_400, harv_idx)] {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.economy_mut_for_test().set_credits_for_test(money);
        house.ai_unit_choices_mut().clear(UnitChoiceKind::Unit);
        choose(
            &TeamDemand::new(&*sim.team_script_vm, &sim.substrate.entities, owner),
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &sim.trigger_runtime,
            &sim.ext_modules,
            &rules,
            UnitChoiceKind::Unit,
        );
        assert_eq!(
            sim.houses[&owner]
                .ai_unit_choices()
                .get(UnitChoiceKind::Unit),
            expected,
            "credits {money}"
        );
    }
}

#[test]
fn yard_replacement_reserves_cash_but_still_replaces_a_lost_mining_fleet() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[General]\nHarvesterUnit=MINER\nHarvestersPerRefinery=2,2,2\nBaseUnit=RIG\n\
         [IQ]\nHarvester=0\n[AI]\nBuildRefinery=REF\nBuildConst=YARD\n\
         [Countries]\n0=Russians\n1=Americans\n[Russians]\nSide=Nod\n[Americans]\nSide=GDI\n\
         [VehicleTypes]\n0=RIG\n1=MINER\n2=BOAT\n\
         [BOAT]\nStrength=200\nCost=500\nSpeed=5\nOwner=Russians\nTechLevel=1\nNaval=yes\n\
         [RIG]\nStrength=400\nCost=3000\nSpeed=6\nOwner=Russians\nTechLevel=1\nDeploysInto=YARD\n\
         [MINER]\nStrength=600\nCost=1400\nSpeed=4\nOwner=Russians\nTechLevel=1\nHarvester=yes\nResourceGatherer=yes\n\
         [BuildingTypes]\n0=REF\n1=FACTORY\n2=YARD\n3=DOCK\n\
         [DOCK]\nStrength=900\nCost=1000\nOwner=Russians\nTechLevel=1\nFactory=UnitType\nNaval=yes\n\
         [FACTORY]\nStrength=1000\nCost=2000\nOwner=Russians\nTechLevel=1\nFactory=UnitType\n\
         [YARD]\nStrength=800\nCost=3000\nOwner=Russians\nTechLevel=1\nConstructionYard=yes\nFactory=BuildingType\n\
         [REF]\nStrength=900\nCost=2000\nOwner=Russians\nTechLevel=1\nRefinery=yes\nResourceDestination=yes\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 71, 48);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.get("Russians").unwrap();
    let miner = rules
        .type_array_index(ObjectCategory::Vehicle, "MINER")
        .unwrap();
    let rig = rules
        .type_array_index(ObjectCategory::Vehicle, "RIG")
        .unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_country_for_test(Some(owner));
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    assert!(house.commander_uses_player_rules(sim.session.rule_policy()));
    let plan = house.vera_commander_mut().unwrap().plan_mut_for_test();
    plan.unit = vec![rig];
    plan.reserve = 3000;
    sim.spawn_object("REF", "Russians", 8, 8, 0, &rules)
        .unwrap();
    sim.spawn_object("FACTORY", "Russians", 14, 14, 0, &rules)
        .unwrap();
    let pick = |sim: &mut Simulation, money, cached| {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.economy_mut_for_test().set_credits_for_test(money);
        house
            .ai_unit_choices_mut()
            .set(UnitChoiceKind::Unit, cached);
        choose(
            &TeamDemand::new(&*sim.team_script_vm, &sim.substrate.entities, owner),
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &sim.trigger_runtime,
            &sim.ext_modules,
            &rules,
            UnitChoiceKind::Unit,
        );
        sim.houses[&owner]
            .ai_unit_choices()
            .get(UnitChoiceKind::Unit)
    };
    assert_eq!(pick(&mut sim, 3000, -1), miner);
    assert_eq!(pick(&mut sim, 3000, rig), miner);
    sim.spawn_object("MINER", "Russians", 12, 8, 0, &rules)
        .unwrap();
    assert_eq!(pick(&mut sim, 2999, -1), -1);
    assert_eq!(pick(&mut sim, 2999, rig), -1);
    assert_eq!(pick(&mut sim, 3000, -1), rig);
    assert_eq!(pick(&mut sim, 4399, miner), rig);
    assert_eq!(pick(&mut sim, 4400, -1), miner);
    // The vehicle is already being paid for, so the new plan only
    // has the amount still owed. Don't let an old miner order spend it.
    let plan = sim
        .houses
        .get_mut(&owner)
        .unwrap()
        .vera_commander_mut()
        .unwrap()
        .plan_mut_for_test();
    plan.unit.clear();
    plan.reserve = 850;
    assert_eq!(pick(&mut sim, 2249, miner), -1);
    assert_eq!(pick(&mut sim, 2250, -1), miner);

    // The reserve already includes this replacement. A ship can use the
    // remaining credits, but never the balance of another queued vehicle.
    {
        use crate::sim::production::ProductionCategory::Vehicle;
        let mut fleet = sim.clone();
        fleet.spawn_object("DOCK", "Russians", 24, 12, 0, &rules).unwrap();
        let boat = rules.type_array_index(ObjectCategory::Vehicle, "BOAT").unwrap();
        let plan = fleet.houses.get_mut(&owner).unwrap().vera_commander_mut().unwrap()
            .plan_mut_for_test();
        plan.naval = vec![boat];
        let mcv = fleet.interner.get("RIG").unwrap();
        let worker = fleet.interner.get("MINER").unwrap();
        let mut queued = fleet.clone();
        let factories = fleet.production_mut_for_test().factories_mut();
        assert!(factories.test_enqueue_kernel(owner, Vehicle, mcv, 1, 850));
        assert_eq!(pick(&mut fleet, 1349, boat), -1);
        assert_eq!(pick(&mut fleet, 1350, -1), boat);
        assert_eq!(pick(&mut fleet, 1350, boat), boat);

        // The queued MCV has not received any payments yet.
        queued.houses.get_mut(&owner).unwrap().vera_commander_mut().unwrap()
            .plan_mut_for_test().reserve = 3000;
        let factories = queued.production_mut_for_test().factories_mut();
        assert!(factories.test_enqueue_kernel(owner, Vehicle, worker, 1, 350));
        assert!(!factories.test_enqueue_kernel(owner, Vehicle, mcv, 2, 3000));
        let line = factories.view(owner, Vehicle).unwrap();
        assert_eq!(line.object.unwrap().type_id, worker);
        assert_eq!(line.queue.front().unwrap().type_id, mcv);
        assert_eq!(pick(&mut queued, 3849, -1), -1);
        assert_eq!(pick(&mut queued, 3850, -1), boat);
    }

    // Another vehicle finished before this cached order could start.
    sim.spawn_object("RIG", "Russians", 21, 8, 0, &rules)
        .unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .vera_commander_mut()
        .unwrap()
        .plan_mut_for_test()
        .reserve = 0;
    assert_ne!(pick(&mut sim, 6000, rig), rig);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .vera_commander_mut()
        .unwrap()
        .plan_mut_for_test()
        .reserve = 850;
    sim.spawn_object("YARD", "Russians", 18, 8, 0, &rules)
        .unwrap();
    assert_eq!(pick(&mut sim, 1400, -1), miner);

    // A fourth miner does not spend the first patrol's credits. Clear
    // the naval priority or fund both lines and normal expansion resumes.
    sim.spawn_object("DOCK", "Russians", 24, 12, 0, &rules).unwrap();
    sim.spawn_object("REF", "Russians", 8, 15, 0, &rules).unwrap();
    let boat = rules.type_array_index(ObjectCategory::Vehicle, "BOAT").unwrap();
    let plan = sim.houses.get_mut(&owner).unwrap().vera_commander_mut().unwrap().plan_mut_for_test();
    plan.reserve = 0;
    plan.naval_first = true;
    plan.naval = vec![boat];
    plan.lead[1] = 1;
    assert_eq!(pick(&mut sim, 1400, -1), miner);
    sim.spawn_object("MINER", "Russians", 14, 8, 0, &rules).unwrap();
    sim.spawn_object("MINER", "Russians", 15, 8, 0, &rules).unwrap();
    assert_eq!(pick(&mut sim, 1400, -1), boat);
    assert_eq!(pick(&mut sim, 1400, miner), boat);
    assert_eq!(pick(&mut sim, 1900, -1), miner);
    sim.houses.get_mut(&owner).unwrap().vera_commander_mut().unwrap().plan_mut_for_test().lead[1] = 0;
    assert_eq!(pick(&mut sim, 1400, -1), miner);
}

#[test]
fn use_the_other_line_only_when_exactly_one_factory_is_working() {
    assert_eq!(idle_line(Some(710), None), Some((UnitChoiceKind::NavalUnit, 710)));
    assert_eq!(idle_line(None, Some(400)), Some((UnitChoiceKind::Unit, 400)));
    assert_eq!(idle_line(Some(300), Some(0)), None);
    assert_eq!(idle_line(None, None), None);
}

#[test]
fn a_new_shortlist_only_displaces_a_weaker_idle_suggestion() {
    assert!(!outranked(&[7, 4, 2], 0, 2, 4));
    assert!(outranked(&[7, 4, 2], 0, 1, 4));
    assert!(outranked(&[7, 4, 2], 1, 2, 4));
    assert!(!outranked(&[7, 4, 2], 1, 2, 7));
    assert!(!outranked(&[], 0, 0, 4));
}
