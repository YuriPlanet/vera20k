//! Unit tests for fresh Scenario bootstrap: start gathering and assignment,
//! the stock-offline prefix plan, launch House population and alliances,
//! starting objects, the bootstrap RNG handoff, and the online seats'
//! senders (each seat's MCV deploy).

use super::*;

// Each stock Country reaches its section, so its ParentCountry defaults to
// its own ID as in retail; a sectionless Country keeps ctor-empty
// ParentCountry and owns nothing.
const CONTROLLED_STOCK_COUNTRIES: &str = "[Countries]\n0=Americans\n1=Alliance\n2=French\n3=Germans\n4=British\n5=Africans\n6=Arabs\n7=Confederation\n8=Russians\n9=YuriCountry\n[Sides]\nAllied=Americans,Alliance,French,Germans,British\nSoviet=Africans,Arabs,Confederation,Russians\nThirdSide=YuriCountry\n[Americans]\nParentCountry=Americans\n[Alliance]\nParentCountry=Alliance\n[French]\nParentCountry=French\n[Germans]\nParentCountry=Germans\n[British]\nParentCountry=British\n[Africans]\nParentCountry=Africans\n[Arabs]\nParentCountry=Arabs\n[Confederation]\nParentCountry=Confederation\n[Russians]\nParentCountry=Russians\n[YuriCountry]\nParentCountry=YuriCountry\n";

/// Layer a test's source over the Countries fixture, so its own Country
/// keys join the fixture's sections; a fresh load would keep only the
/// first of two same-named sections.
fn launch_fixture_ini(source: &str) -> IniFile {
    let mut ini = IniFile::from_str(CONTROLLED_STOCK_COUNTRIES);
    ini.merge(&IniFile::from_str(source));
    ini
}

const ARES_START_TYPES_RULES: &str = "[General]\nBaseUnit=AMCV\n\
     [Countries]\n0=Americans\n1=Russians\n2=Iraq\n3=Cuba\n\
     [Americans]\nSide=GDI\nStartInMultiplayer.Types=HTNK,E1,GAPOWR,AMCV\n\
     [Russians]\nSide=Nod\n[Iraq]\nSide=Nod\nStartInMultiplayer.Types=GAPOWR\n\
     [Cuba]\nSide=Nod\nStartInMultiplayer.Types=NOSUCH\n\
     [VehicleTypes]\n0=AMCV\n1=MTNK\n2=HTNK\n[InfantryTypes]\n0=E1\n\
     [BuildingTypes]\n0=GAPOWR\n\
     [AMCV]\nOwner=Americans\nCost=1000\nTechLevel=1\n\
     [MTNK]\nOwner=Russians\nCost=700\nTechLevel=1\n\
     [HTNK]\nOwner=Russians\nCost=300\nTechLevel=99\nAllowedToStartInMultiplayer=no\n\
     [E1]\nOwner=Russians\nCost=100\nTechLevel=99\n[GAPOWR]\nOwner=Americans\n";

/// Ares MPGameMode_SpawnStartingUnits_Types (1001F220, hook 0x5D7163):
/// the country's own list is the candidates, unfiltered (even its
/// BaseUnit); a list of only other types takes the refusal at 0x5D72AB,
/// one that resolved to nothing the success edge 0x5D743E.
#[test]
fn ares_start_in_multiplayer_types_replace_the_starting_candidates() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = crate::rules::ruleset::RuleSet::from_ini(
        &crate::rules::ini_parser::IniFile::from_str(ARES_START_TYPES_RULES),
    )
    .unwrap();
    let candidates = |index| {
        starting_unit_candidates_for_country(&rules, LaunchCountry::from_country_index(index), 1)
    };
    let ids = |pool: &[StartingUnitCandidate]| {
        pool.iter()
            .map(|candidate| candidate.type_id.clone())
            .collect::<Vec<_>>()
    };
    let listed = candidates(0);
    assert_eq!(ids(&listed.vehicles), ["HTNK", "AMCV"]);
    assert_eq!(ids(&listed.infantry), ["E1"]);
    assert!(!listed.listed_empty);
    let empty = candidates(3);
    assert!(empty.vehicles.is_empty() && empty.infantry.is_empty() && empty.listed_empty);
    let refused = candidates(2);
    assert!(refused.vehicles.is_empty() && refused.infantry.is_empty());
    assert!(!refused.listed_empty);
}

/// Ares MPGameModeClass_CreateStartingUnits_UnitCost (1001EE10, hook
/// 0x5D6D9A): the listed Unit/Infantry types join the types the unlisted
/// countries own, then BaseUnit leaves: {HTNK, E1, MTNK} averages
/// (1 + 1100) / 3 = 367, where the native average over both countries'
/// owned types is MTNK's 700.
#[test]
fn ares_start_in_multiplayer_types_enter_the_unit_cost_average() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = crate::rules::ruleset::RuleSet::from_ini(
        &crate::rules::ini_parser::IniFile::from_str(ARES_START_TYPES_RULES),
    )
    .unwrap();
    let countries = [0, 1].map(crate::rules::ruleset::CountryIdx);
    assert_eq!(starting_unit_budget(&rules, countries, 10, 3), 367 * 3);
}

#[test]
fn starting_country_native_qualifier_sentinels_reach_shared_consumers() {
    let corpus =
        crate::test_fixture::json("tools/rules_oracle/session_country_starting_ownership.json");
    let gate = &corpus["qualifier_gates"];
    let mut source = String::from("[Countries]\n");
    for (index, id) in gate["sentinel_registry_ids"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        source.push_str(&format!("{index}={}\n", id.as_str().unwrap()));
    }
    // The native House's Country reads its retained ParentCountry, which
    // supplies the Owner-side bit; its actual index supplies the rest.
    let actual_country = gate["actual_country"].as_str().unwrap();
    source.push_str(&format!(
        "[{actual_country}]\nParentCountry={}\n",
        gate["owner_parent"].as_str().unwrap()
    ));
    let type_id = gate["type_id"].as_str().unwrap();
    source.push_str(&format!(
        "[VehicleTypes]\n0={type_id}\n[{type_id}]\nTechLevel=1\n"
    ));
    // The fixture is an Ares game exactly when its thread reads Rules
    // the Ares way.
    if crate::rules::ares_switch::ares_way() {
        source.push_str(
            "[BuildingTypes]\n0=QUALIFIER_FACTORY\n\
             [QUALIFIER_FACTORY]\nStrength=100\nFactory=UnitType\nOwner=Americans,Alliance\n",
        );
    }
    for row in gate["rows"].as_array().unwrap() {
        let mut ini = IniFile::from_str(&source);
        ini.merge(&IniFile::from_str(gate["owner_layer"].as_str().unwrap()));
        ini.merge(&IniFile::from_str(row["physical_layer"].as_str().unwrap()));
        let rules = RuleSet::from_ini(&ini).unwrap();
        let object = rules.object(type_id).unwrap();
        assert_eq!(
            object.owner_mask(&rules),
            gate["owner_mask"].as_u64().unwrap() as u32
        );
        assert_eq!(
            crate::sim::ai_buildable::house_country_bit(&rules, actual_country),
            1 << gate["actual_index"].as_u64().unwrap()
        );
        assert_eq!(
            crate::sim::ai_buildable::candidate_allowed(
                object,
                crate::sim::ai_buildable::CountryBuildMasks::for_country(&rules, actual_country),
                gate["planned_side"].as_i64().unwrap() as i32,
                true,
                &rules,
            ),
            row["first_buildable_result"].as_str() == Some(type_id),
            "{} FirstBuildable",
            row["name"],
        );
        // Only the original qualifier region is a native CanBuild
        // golden. Other production gates are open in this Rust scene.
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("QualifierHouse");
        let country = sim.interner.intern(actual_country);
        sim.houses
            .register(HouseState::new(owner, -1, Some(country), false, 0, 10));
        if rules.ares_form() {
            // The Ares CanBuild suffix also requires an online factory;
            // leave that gate open while comparing the Country qualifiers.
            let factory = sim
                .spawn_object("QUALIFIER_FACTORY", "QualifierHouse", 10, 10, 0, &rules)
                .unwrap();
            sim.substrate
                .entities
                .get_mut(factory)
                .unwrap()
                .finish_building_construction_for_test();
        }
        assert_eq!(
            crate::sim::production::can_build(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                &sim.ext_modules,
                &rules,
                owner,
                object,
                false,
                false
            ) == crate::sim::production::CanBuild::Yes,
            row["can_build_qualifier_gate"].as_bool().unwrap(),
            "{} CanBuild qualifier integration",
            row["name"],
        );
    }
}

const ARES_WITH_CONST_RULES: &str = "[General]\nBaseUnit=AMCV\n[AI]\nBuildConst=GACNST\n\
     [Americans]\nStartInMultiplayer.WithConst=yes\n[VehicleTypes]\n0=AMCV\n\
     [AMCV]\nStrength=1000\nSpeed=4\nOwner=Americans\nDeploysInto=GACNST\n\
     [BuildingTypes]\n0=GACNST\n\
     [GACNST]\nStrength=1000\nConstructionYard=yes\nOwner=Americans\n\
     [Clear]\nBuildable=yes\n";

/// Ares MPGameMode_SpawnBaseUnit_BuildConst (1001F0B0, hook 0x5D7048)
/// and CreateStartingUnits_BaseCenter (1001ED60, hook 0x5D6F61): a
/// WithConst house's base unit is its first BuildConst yard, one cell
/// up-left of its start for a 4x3 foundation, with Guard queued. Either
/// owner's yard opens during its Unlimbo (a human's at its cell put, a
/// computer's at its owner discovery) and commences Construction; a
/// computer's house also gets the deploy's AI half at that cell.
#[test]
fn ares_start_with_const_places_a_construction_yard_for_the_base_unit() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::sim::mission::{MissionId, MissionType};
    // `Foundation=` is an ART key of the type's Image.
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &launch_fixture_ini(ARES_WITH_CONST_RULES),
        &IniFile::from_str("[GACNST]\nFoundation=4x3\n"),
    )
    .unwrap();
    for human in [true, false] {
        let mut session = one_player_battle_launch("withconst.map").session().clone();
        session.options.bases = true;
        session.options.unit_count = 0;
        let launch = MatchLaunchDescriptor::from_resolved(session).unwrap();
        let map = one_start_prefix_map(Waypoint {
            index: 0,
            rx: 44,
            ry: 48,
        });
        let terrain = techno_constructor_flat_start_terrain(96);
        let mut sim = techno_constructor_start_sim(0xC701_1006, 96);
        // A skirmish's discovery rules: the cell put's DiscoveredBy(PlayerPtr)
        // runs outside a campaign (`0x0047E9C8..0x0047E9DC`).
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.install_resolved_terrain_for_new_map(terrain.clone());
        initialize_skirmish_launch_houses(&mut sim, &HouseRoster::default(), &rules, &launch);
        let owner = sim.session.current_house().unwrap();
        if !human {
            let house = sim.houses.get_mut(&owner).unwrap();
            house.set_is_human_for_test(false);
            house.set_player_control_for_test(false);
        }
        let result = apply_explicit_skirmish_launch_session(
            &mut sim,
            &map,
            &HouseRoster::default(),
            &rules,
            &terrain,
            &launch,
        );
        assert_eq!(result.spawned_mcvs, 1);
        assert_eq!(sim.entities().len(), 1, "the yard replaces the MCV");
        let yard = sim
            .substrate
            .entities
            .values()
            .find(|entity| entity.category() == EntityCategory::Structure)
            .unwrap();
        assert_eq!(sim.interner.resolve(yard.type_ref()), "GACNST");
        let yard_id = yard.stable_id();
        assert!(yard.building_art.actually_placed(), "the yard opened");
        assert_eq!(
            yard.mission.current(),
            MissionId::from_known(MissionType::Construction)
        );
        assert_eq!(
            yard.mission.queued(),
            MissionId::from_known(MissionType::Guard)
        );
        let house = &sim.houses[&owner];
        // The decrement moves only the yard: its Unlimbo republishes the
        // primary centre (House 4FD150), which leaves none here, and
        // 1001ED60 restores the start cell it saved before the callback.
        assert_eq!(house.base_center(), Some((44, 48)));
        assert!(sim.substrate.occupancy.contains_entity(43, 47, yard_id));
        assert!(!sim.substrate.occupancy.contains_entity(47, 47, yard_id));
        if !human {
            let latches = house.ai_activation();
            assert!(latches.production && latches.ai_triggers_active);
            assert!(latches.auto_base_building);
            assert_eq!(house.base_plan_center(), (43, 47));
        }
    }
}

#[test]
fn registered_nonstock_country_reaches_house_without_stock_remapping() {
    let mut ini = String::from(CONTROLLED_STOCK_COUNTRIES);
    // A second physical Countries section is not a registry extension;
    // append the new ID inside the original master list instead.
    ini = ini.replace("[Sides]", "10=Allocated\n[Sides]");
    let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
    let mut session = one_player_battle_launch("allocated.map").session().clone();
    session.local_slot_mut().country = LaunchCountry::from_country_index(10);
    let launch = MatchLaunchDescriptor::from_resolved(session).unwrap();
    let mut sim = Simulation::new();
    initialize_skirmish_launch_houses(&mut sim, &HouseRoster::default(), &rules, &launch);
    let local = sim.session.current_house().unwrap();
    let house = &sim.houses[&local];
    assert_eq!(sim.interner.resolve(house.country().unwrap()), "Allocated");
    assert_eq!(
        house.side_index(),
        -1,
        "Country ctor's absent Side remains native-1"
    );
}

#[test]
fn multiple_humans_including_observer_apply_layered_comp_easy_bonus_before_house_biases() {
    let mut session = one_player_battle_launch("bonus.map").session().clone();
    let mut observer = session.humans[0].clone();
    observer.name = "Observer".into();
    observer.raw_slot_index = Some(1);
    observer.set_observer(true);
    observer.slot.color_index = 8;
    session.humans.push(observer);
    session
        .opponents
        .push(crate::skirmish_launch::SkirmishAiSlot {
            raw_slot_index: 2,
            country: LaunchCountry::Russia,
            country_random: false,
            color_index: 1,
            color_random: false,
            start_position: LaunchStartPosition::Auto,
            team: LaunchTeam::None,
            difficulty: crate::skirmish_launch::AiDifficulty::Normal,
        });

    let descriptor = MatchLaunchDescriptor::from_resolved(session).unwrap();
    for (setting, expected) in [
        ("", HouseDifficulty::Hard),
        ("[AI]\nCompEasyBonus=no\n", HouseDifficulty::Normal),
    ] {
        let rules = RuleSet::from_ini(&launch_fixture_ini(setting)).unwrap();
        let mut sim = Simulation::new();
        initialize_skirmish_launch_houses(&mut sim, &HouseRoster::default(), &rules, &descriptor);
        let ai = sim.interner.get("Computer1").unwrap();
        assert_eq!(sim.houses[&ai].difficulty(), expected);
    }
}

#[test]
fn observer_start_views_match_executed_native_chooser_and_rng() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/lan_lobby.json",
    ))
    .unwrap();
    for case in corpus["observer_starts"].as_array().unwrap() {
        let mut session = one_player_battle_launch("observer.map").session().clone();
        let template = session.humans[0].clone();
        session.humans = case["observers"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, observer)| {
                let mut human = template.clone();
                human.name = format!("Human{index}");
                human.raw_slot_index = Some(index as u8);
                human.set_observer(observer.as_bool().unwrap());
                human.slot.color_index = if human.is_observer() { 8 } else { index as u8 };
                human.slot.start_position = case["initial_table"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .position(|owner| owner.as_i64() == Some(index as i64))
                    .map_or(LaunchStartPosition::Auto, |start| {
                        LaunchStartPosition::Position(start as u8)
                    });
                human
            })
            .collect();

        let starts: Vec<_> = case["starts"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, cell)| Waypoint {
                index: index as u32,
                rx: cell[0].as_u64().unwrap() as u16,
                ry: cell[1].as_u64().unwrap() as u16,
            })
            .collect();
        let mut rng =
            SimRng::from_native_state_hex_for_test(case["initial_rng_hex"].as_str().unwrap());
        let result = native_assign_launch_starts(&session, &starts, &mut rng);
        assert_eq!(
            result
                .start_table
                .iter()
                .map(|owner| owner.map_or(-1, |owner| owner as i64))
                .collect::<Vec<_>>(),
            case["table"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_i64().unwrap())
                .collect::<Vec<_>>()
        );
        for (index, position) in &result.placements {
            assert_eq!(
                [u64::from(position.rx), u64::from(position.ry)],
                [
                    case["placements"][*index][0].as_u64().unwrap(),
                    case["placements"][*index][1].as_u64().unwrap()
                ]
            );
        }
        assert_eq!(
            rng.native_state_hex(),
            case["rng_hex"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

fn network_hash_perspective(local_player: usize) -> (crate::sim::runtime::SimRuntime, [u64; 2]) {
    network_hash_perspective_with_survivor(local_player, false)
}

fn network_hash_perspective_with_survivor(
    local_player: usize,
    third_human: bool,
) -> (crate::sim::runtime::SimRuntime, [u64; 2]) {
    network_vision_perspective(local_player, 2 + usize::from(third_human), None, "")
}

fn network_vision_perspective(
    local_player: usize,
    human_count: usize,
    observer: Option<usize>,
    extra_rules: &str,
) -> (crate::sim::runtime::SimRuntime, [u64; 2]) {
    use crate::sim::runtime::{SimResources, SimRuntime};
    use crate::sim::scenario_session::ScenarioGameMode;
    let mut ini = launch_fixture_ini(
        "[Clear]\nBuildable=yes\n[CombatDamage]\nC4Warhead=Super\n[Warheads]\n0=Super\n[Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nSight=4\nOwner=Americans\nMovementZone=Normal\nSpeedType=Track\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    ini.merge(&IniFile::from_str(extra_rules));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut session = one_player_battle_launch("shared-world.map")
        .session()
        .clone();
    let template = session.humans[0].clone();
    session.humans = (0..human_count)
        .map(|index| {
            let mut human = template.clone();
            human.name = match index {
                0 => "Host".into(),
                1 => "Guest".into(),
                2 => "Third".into(),
                _ => format!("Player{index:02}"),
            };
            human.raw_slot_index = Some(index as u8);
            human.set_observer(observer == Some(index));
            human.slot.color_index = if human.is_observer() {
                8
            } else {
                (index * 8 / human_count.max(8)) as u8
            };
            human
        })
        .collect();
    session.local_player_index = local_player;
    session.options.short_game = false;
    session.options.bases = false;
    session.options.unit_count = 0;

    let launch = MatchLaunchDescriptor::from_resolved(session).unwrap();
    let mut sim = Simulation::with_seed(73);
    sim.session.set_game_mode(ScenarioGameMode::Wol);
    sim.session.install_network_timing(10);
    initialize_skirmish_launch_houses(&mut sim, &HouseRoster::default(), &rules, &launch);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    *sim.fog = crate::sim::vision::FogState::new(32, 32);
    let actors = [
        sim.spawn_object("MTNK", "Host", 8, 8, 0, &rules).unwrap(),
        sim.spawn_object("MTNK", "Guest", 24, 24, 0, &rules)
            .unwrap(),
    ];
    for (index, human) in launch.session().humans.iter().enumerate().skip(2) {
        if !human.is_observer() {
            sim.spawn_object(
                "MTNK",
                &human.name,
                8 + ((index - 2) % 8) as u16 * 2,
                24 - ((index - 2) / 8) as u16 * 2,
                0,
                &rules,
            )
            .unwrap();
        }
    }
    sim.finalize_scenario_post_map(crate::sim::scenario_post_map::ScenarioPostMapInput {
        map_width: 32,
        map_height: 32,
        fill_silos: false,
        rules: &rules,
        overlay_registry: rules.overlay_registry(),
        house_roster: &HouseRoster::default(),
        construction_rules: sim.session.rule_policy(),
        skirmish_session: Some(&launch),
        campaign_map: None,
        stage_home_global: None,
    })
    .unwrap();
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    (
        SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        },
        actors,
    )
}

#[test]
fn network_local_perspectives_share_startup_fog_and_ordinary_frame_hashes() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::{FrameEffects, TickLane};
    let (mut left, actors) = network_hash_perspective(0);
    let (mut right, other_actors) = network_hash_perspective(1);
    assert_eq!(actors, other_actors);
    assert_ne!(
        left.simulation.session.current_house(),
        right.simulation.session.current_house()
    );
    assert_eq!(
        left.simulation.fog.plane_digests(),
        right.simulation.fog.plane_digests()
    );
    assert_eq!(
        left.simulation.state_hash(),
        right.simulation.state_hash(),
        "fresh accepted world"
    );
    let start = left.simulation.entities().get(actors[0]).unwrap().position;
    let start = (start.rx(), start.ry());
    for frame in 0..48 {
        // These are ordinary local frame-ingress inputs, intentionally
        // different on the two clients, not synchronized player orders.
        if frame == 2 {
            for (runtime, actor) in [(&mut left, actors[0]), (&mut right, actors[1])] {
                let owner = runtime.simulation.session.current_house().unwrap();
                assert!(runtime.simulation.issue_local_command(CommandEnvelope::new(
                    owner,
                    runtime.simulation.session.tick(),
                    Command::Select {
                        entity_ids: vec![actor],
                        additive: false
                    },
                )));
            }
        }
        if frame == 3 {
            let owner = left.simulation.interner.get("Host").unwrap();
            let record = encode_megamission_record(
                &left.simulation.substrate.entities,
                &left.simulation.session,
                &left.simulation.houses,
                owner,
                &Command::Move {
                    entity_id: actors[0],
                    target_rx: 12,
                    target_ry: 8,
                },
            )
            .unwrap();
            assert!(left.simulation.admit_native_command_record(record.clone()));
            assert!(right.simulation.admit_native_command_record(record));
        }
        assert!(prepare_fog_view_for(
            &left.simulation.interner,
            &mut left.simulation.fog,
            "Host"
        ));
        assert!(prepare_fog_view_for(
            &right.simulation.interner,
            &mut right.simulation.fog,
            "Guest"
        ));
        assert!(prepare_fog_view_for(
            &right.simulation.interner,
            &mut right.simulation.fog,
            "Guest"
        ));
        let a = left
            .advance_frame(&[], 33, TickLane::Ordinary, &mut FrameEffects::empty())
            .unwrap();
        let b = right
            .advance_frame(&[], 33, TickLane::Ordinary, &mut FrameEffects::empty())
            .unwrap();
        assert!(a.tick.frame_committed && b.tick.frame_committed);
        assert_eq!(
            a.tick.state_hash, b.tick.state_hash,
            "ordinary frame {frame}"
        );
        assert_eq!(
            left.simulation.fog.plane_digests(),
            right.simulation.fog.plane_digests(),
            "all human views at frame {frame}"
        );
    }
    let final_position = left.simulation.entities().get(actors[0]).unwrap().position;
    assert_ne!(
        (final_position.rx(), final_position.ry()),
        start,
        "real admitted Move must execute"
    );
}

#[test]
fn network_zero_sight_discovery_uses_each_human_admission_and_retains_shared_hash() {
    use crate::sim::world::UninitContext;
    let extra = "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSight=0\nOwner=Americans\nSpeed=4\nMovementZone=Normal\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n";
    let (mut left, _) = network_vision_perspective(0, 2, None, extra);
    let (mut right, _) = network_vision_perspective(1, 2, None, extra);
    let host = left.simulation.interner.get("Host").unwrap();
    let guest = left.simulation.interner.get("Guest").unwrap();
    let mut ids = Vec::new();
    for runtime in [&mut left, &mut right] {
        let id = runtime
            .simulation
            .spawn_object("E1", "Guest", 16, 16, 0, &runtime.resources.rules)
            .unwrap();
        assert!(!techno_discovered_by_viewer(
            &runtime.simulation.substrate.entities,
            &runtime.simulation.session,
            &runtime.simulation.houses,
            id,
            host
        ));
        assert!(!techno_discovered_by_viewer(
            &runtime.simulation.substrate.entities,
            &runtime.simulation.session,
            &runtime.simulation.houses,
            id,
            guest
        ));
        ids.push(id);
    }
    assert_eq!(ids[0], ids[1]);
    assert_eq!(left.simulation.state_hash(), right.simulation.state_hash());
    let unseen = left.simulation.state_hash();
    for viewer in [host, guest] {
        for runtime in [&mut left, &mut right] {
            let mut context = UninitContext::new(&runtime.resources.rules);
            assert!(
                runtime
                    .simulation
                    .discover_techno(ids[0], viewer, context.reborrow())
            );
            assert!(!runtime.simulation.discover_techno(ids[0], viewer, context));
            assert!(techno_discovered_by_viewer(
                &runtime.simulation.substrate.entities,
                &runtime.simulation.session,
                &runtime.simulation.houses,
                ids[0],
                viewer
            ));
        }
        assert_eq!(left.simulation.state_hash(), right.simulation.state_hash());
    }
    assert_ne!(
        left.simulation.state_hash(),
        unseen,
        "retained shared discovery is hashed"
    );
    assert!(left.simulation.houses[&guest].discovered_by_current_house());
    assert!(right.simulation.houses[&guest].discovered_by_current_house());
}

#[test]
fn network_two_human_destruct_keeps_full_frame_and_terminal_score_hashes_equal() {
    use crate::sim::house_state::HouseOutcomeKind;
    use crate::sim::world::{FrameEffects, TickLane};
    let (mut left, _) = network_hash_perspective(0);
    let (mut right, _) = network_hash_perspective(1);
    let host = left.simulation.interner.get("Host").unwrap();
    let guest = left.simulation.interner.get("Guest").unwrap();
    let mut finished = false;
    for frame in 0..600 {
        if frame == 30 {
            let record =
                encode_destruct_record(&left.simulation.session, &left.simulation.houses, guest)
                    .unwrap();
            assert!(left.simulation.admit_native_command_record(record.clone()));
            assert!(right.simulation.admit_native_command_record(record));
        }
        let a = left
            .advance_frame(&[], 33, TickLane::Ordinary, &mut FrameEffects::empty())
            .unwrap();
        let b = right
            .advance_frame(&[], 33, TickLane::Ordinary, &mut FrameEffects::empty())
            .unwrap();
        assert_eq!(a.tick.tick, b.tick.tick, "frame {frame}");
        assert_eq!(
            a.tick.frame_committed, b.tick.frame_committed,
            "frame {frame}"
        );
        assert_eq!(
            a.tick.state_hash,
            b.tick.state_hash,
            "frame {frame}: {:?} / {:?}",
            left.simulation.state_hash_owners(),
            right.simulation.state_hash_owners()
        );
        assert_eq!(
            left.simulation.fog.plane_digests(),
            right.simulation.fog.plane_digests(),
            "frame {frame}"
        );
        if left.simulation.terminal_score_snapshot().is_some()
            || right.simulation.terminal_score_snapshot().is_some()
        {
            assert_eq!(
                left.simulation.terminal_score_snapshot(),
                right.simulation.terminal_score_snapshot()
            );
            assert_eq!(left.simulation.state_hash(), right.simulation.state_hash());
            assert_eq!(
                left.simulation.ready_outcome_for_owner(host).unwrap().kind,
                HouseOutcomeKind::Victory
            );
            assert_eq!(
                right
                    .simulation
                    .ready_outcome_for_owner(guest)
                    .unwrap()
                    .kind,
                HouseOutcomeKind::Defeat
            );
            finished = true;
            break;
        }
    }
    assert!(
        finished,
        "real DESTRUCT must reach the committed terminal score frame"
    );
}

#[test]
fn network_hash_omits_local_control_but_preserves_sight_fog_credits_and_timer() {
    let (mut left, _) = network_hash_perspective(0);
    let (mut right, _) = network_hash_perspective(1);
    let host = left.simulation.interner.get("Host").unwrap();
    let guest = left.simulation.interner.get("Guest").unwrap();
    // PlayerControl is this client's input/EVA selector. Initial sight
    // invalidation drives shared fog work and must still be detectable.
    left.simulation
        .houses
        .get_mut(&guest)
        .unwrap()
        .assign_player_control(true);
    assert_eq!(left.simulation.state_hash(), right.simulation.state_hash());
    assert!(
        left.simulation
            .houses
            .get_mut(&host)
            .unwrap()
            .take_initial_sight_refresh()
    );
    assert_ne!(left.simulation.state_hash(), right.simulation.state_hash());
    assert!(
        right
            .simulation
            .houses
            .get_mut(&host)
            .unwrap()
            .take_initial_sight_refresh()
    );
    assert_eq!(left.simulation.state_hash(), right.simulation.state_hash());
    left.simulation
        .houses
        .get_mut(&host)
        .unwrap()
        .economy_mut()
        .add_credits(1);
    assert_ne!(left.simulation.state_hash(), right.simulation.state_hash());
    right
        .simulation
        .houses
        .get_mut(&host)
        .unwrap()
        .economy_mut()
        .add_credits(1);
    assert_eq!(left.simulation.state_hash(), right.simulation.state_hash());
    let fog_before = left.simulation.fog.plane_digests();
    left.simulation
        .reveal_map_for_owner(host, &left.resources.rules);
    assert_ne!(left.simulation.fog.plane_digests(), fog_before);
    assert_ne!(left.simulation.state_hash(), right.simulation.state_hash());
    right
        .simulation
        .reveal_map_for_owner(host, &right.resources.rules);
    assert_eq!(left.simulation.state_hash(), right.simulation.state_hash());
    // AllowWin Tag destruction owns the same +298 timer as ToDie. Its
    // shared anchor remains detectable even with identical result flags.
    left.simulation
        .houses
        .get_mut(&host)
        .unwrap()
        .removed_allow_win_tag(0);
    right
        .simulation
        .houses
        .get_mut(&host)
        .unwrap()
        .removed_allow_win_tag(1);
    assert_ne!(left.simulation.state_hash(), right.simulation.state_hash());
}

#[test]
fn ordered_humans_keep_local_identity_after_color_sort_and_observer_viewpoint() {
    let mut session = one_player_battle_launch("multiplayer.map")
        .session()
        .clone();
    session.humans[0].name = "Host".into();
    session.humans[0].slot.color_index = 6;
    session.humans[0].slot.start_position = LaunchStartPosition::Position(0);
    let mut local = session.humans[0].clone();
    local.name = "Guest".into();
    local.raw_slot_index = Some(1);
    local.slot.color_index = 1;
    local.slot.start_position = LaunchStartPosition::Position(1);
    session.humans.push(local);
    let mut observer = session.humans[0].clone();
    observer.name = "Observer".into();
    observer.raw_slot_index = Some(2);
    observer.set_observer(true);
    observer.slot.color_index = 8;
    observer.slot.start_position = LaunchStartPosition::Auto;
    session.humans.push(observer);
    session.local_player_index = 1;

    assert!(session.house_roster_is_consistent());
    assert_eq!(session.required_start_count(), 2);
    assert_eq!(session.pre_fill_house_roster().created_house_count(), 5);
    let descriptor = MatchLaunchDescriptor::from_resolved(session.clone()).unwrap();
    let rules = techno_constructor_start_rules();
    let mut sim = Simulation::new();
    initialize_skirmish_launch_houses(&mut sim, &HouseRoster::default(), &rules, &descriptor);
    let guest = sim.interner.get("Guest").unwrap();
    let host = sim.interner.get("Host").unwrap();
    assert_eq!(sim.session.current_house(), Some(guest));
    assert_eq!(sim.houses.order()[0], guest);
    assert!(sim.houses[&guest].is_human() && sim.houses[&guest].player_control());
    assert!(sim.houses[&host].is_human() && !sim.houses[&host].player_control());
    let starts = [
        Waypoint {
            index: 0,
            rx: 20,
            ry: 20,
        },
        Waypoint {
            index: 1,
            rx: 40,
            ry: 40,
        },
    ];
    let map = prefix_map_with_starts(&starts);
    let full_prefix =
        prepare_stock_offline_scenario_prefix_plan(&descriptor, &map, &map.waypoints, 73)
            .expect("ordered multi-human launch enters the real pre-Fill prefix");
    assert_eq!(full_prefix.first_house_timers.len(), 5);
    assert_eq!(full_prefix.second_house_timers.len(), 5);
    assert_eq!(full_prefix.projection.assignment.placements.len(), 3);
    let mut rng = SimRng::new(73);
    let before = rng.logical_state();
    let assigned = native_assign_launch_starts(&session, &starts, &mut rng);
    assert_eq!(assigned.start_table, vec![Some(1), Some(0)]);
    assert_eq!(
        assigned.placements,
        vec![(0, starts[1]), (1, starts[0]), (2, starts[0])]
    );
    assert_eq!(
        rng.logical_state(),
        before,
        "observer shares an occupied view without a draw"
    );
    let mut unresolved_remote = session;
    unresolved_remote.humans[0].slot.country_random = true;
    assert!(MatchLaunchDescriptor::from_resolved(unresolved_remote).is_err());
}

use crate::map::resolved_terrain::ResolvedTerrainCell;
use crate::rules::ini_parser::IniFile;
use crate::sim::world::encode_destruct_record;
use crate::sim::world::encode_megamission_record;
use crate::sim::world::prepare_fog_view_for;
use crate::sim::world::rng_state;
use crate::sim::world::techno_discovered_by_viewer;

fn descriptor(seed: u32) -> ScenarioDescriptor {
    ScenarioDescriptor {
        seed,
        ..ScenarioDescriptor::default()
    }
}

fn one_player_battle_launch(selected_map_file: &str) -> MatchLaunchDescriptor {
    MatchLaunchDescriptor::from_resolved(crate::headless_scenario::battle_session(
        selected_map_file,
        &[],
    ))
    .expect("one-player Battle fixture is fully resolved")
}

fn prefix_map_with_starts(starts: &[Waypoint]) -> MapFile {
    MapFile {
        header: crate::map::map_file::MapHeader {
            theater: "TEMPERATE".to_string(),
            fill: "Clear".to_string(),
            level: 0,
            width: 44,
            height: 52,
            local_left: 2,
            local_top: 5,
            local_width: 40,
            local_height: 40,
        },
        basic: Default::default(),
        ranking: Default::default(),
        preview: Default::default(),
        cells: Vec::new(),
        iso_map_pack_lookups: Vec::new(),
        entities: Vec::new(),
        overlays: Vec::new(),
        authored_overlay_packs: crate::map::map_file::AuthoredOverlayPackSlot::empty(),
        smudges: Vec::new(),
        terrain_objects: Vec::new(),
        waypoints: starts
            .iter()
            .copied()
            .map(|start| (start.index, start))
            .collect(),
        tags: Default::default(),
        triggers: Default::default(),
        events: Default::default(),
        actions: Default::default(),
        local_variables: Default::default(),
        special_flags: Default::default(),
        ini: IniFile::from_str(""),
    }
}

fn one_start_prefix_map(start: Waypoint) -> MapFile {
    prefix_map_with_starts(&[start])
}

#[test]
fn shell_allocated_country_is_readmitted_against_post_reset_process_rules() {
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    let root = "[Countries]\n0=Alpha\n[Alpha]\nName=Alpha\n[Orphan]\nName=Orphan\n";
    for replacement in [None, Some("Replacement")] {
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            IniFile::from_str(root),
            None,
            IniFile::empty(),
            std::sync::Arc::default(),
            Default::default(),
        )
        .unwrap();
        let index =
            owner.read_multiplayer_country(&IniFile::from_str("[MultiPlayer]\nSide=Orphan\n"), -1);
        assert_eq!(index, 1);
        owner.refresh_multiplayer_country_bodies();
        let mut shell_rules = RuleSet::from_ini(&IniFile::from_str(root)).unwrap();
        owner.project_multiplayer_countries(&mut shell_rules);
        let mut launch = one_player_battle_launch("country-reset.map");
        launch.session.local_slot_mut().country = LaunchCountry::from_country_index(index as u32);
        launch.validate_countries(&shell_rules).unwrap();
        let mut map = one_start_prefix_map(Waypoint {
            index: 0,
            rx: 40,
            ry: 40,
        });
        if let Some(name) = replacement {
            map.ini = IniFile::from_str(&format!("[Countries]\n1={name}\n[{name}]\nName={name}\n"));
        }
        let plan = prepare_stock_offline_scenario_prefix_plan(&launch, &map, &map.waypoints, 1234)
            .unwrap();
        let (rules, _, _, receipt) = owner
            .load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), &map.ini)
            .unwrap()
            .into_parts();
        assert!(rules.country_index("Orphan").is_none());
        let admitted = plan.bind_native_rules_receipt(receipt, &launch, &rules);
        if replacement.is_none() {
            assert!(matches!(
                admitted,
                Err(PreFillScenarioPrefixPlanError::MissingLaunchCountry { index: 1 })
            ));
            continue;
        }
        let (mut sim, _) = ScenarioBootstrapRng::new(1234)
            .into_stock_offline_staged_simulation(
                &crate::sim::scenario_session::ScenarioDescriptor {
                    seed: 1234,
                    ..Default::default()
                },
                admitted.unwrap(),
            )
            .unwrap();
        initialize_skirmish_launch_houses(&mut sim, &HouseRoster::default(), &rules, &launch);
        let house = sim
            .houses
            .get(&sim.session.current_house().unwrap())
            .unwrap();
        assert_eq!(
            house.country().map(|id| sim.interner.resolve(id)),
            Some("Replacement")
        );
    }
}

fn techno_constructor_start_rules() -> RuleSet {
    RuleSet::from_ini(&launch_fixture_ini(
        "[InfantryTypes]\n\n\
         [VehicleTypes]\n0=MTNK\n1=HTNK\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n\n\
         [MTNK]\nStrength=300\nSpeed=6\nCost=100\nTechLevel=1\nOwner=Americans\nAllowedToStartInMultiplayer=yes\n\n\
         [HTNK]\nStrength=400\nSpeed=5\nCost=100\nTechLevel=1\nOwner=Americans\nAllowedToStartInMultiplayer=yes\n",
    ))
    .expect("starting-object constructor rules")
}

fn techno_constructor_flat_start_terrain(size: u16) -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(size, size, |rx, ry| ResolvedTerrainCell {
        speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
        base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
        ..crate::map::resolved_terrain::test_tiberium_cell(rx, ry)
    })
}

fn techno_constructor_start_sim(seed: u64, size: u16) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    sim.session.set_map_width_for_test(size);
    sim.session.set_map_height_for_test(size);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: i32::from(size),
        off_fc: 0,
        off_100: 0,
        off_104: i32::from(size),
        off_108: i32::from(size),
    }));
    sim
}

/// Retail starts sit outside `[Map] Size=`: Dustbowl's Size is 70x76 and
/// its starts are at rx 70 and 79. Start bounds and the session's cell
/// extent therefore come from the Resize cell array, which must hold every
/// authored start without the fallback clamp moving it.
#[test]
fn retail_dustbowl_starts_need_the_cell_array_not_the_size_rect() {
    let Some((root, _assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let map = crate::map::map_file::load_from_path(&root.join("Dustbowl.mmx"))
        .expect("retail Dustbowl.mmx parses");
    let bounds = NativeStartBounds::from_map_header(&map.header).expect("valid Size=");
    let starts = crate::map::waypoints::multiplayer_start_waypoints(&map.waypoints);
    assert!(!starts.is_empty());
    for start in &starts {
        assert_eq!(
            bounds.clamp(i32::from(start.rx), i32::from(start.ry)),
            (start.rx, start.ry),
            "start {}",
            start.index
        );
    }
    assert!(
        starts
            .iter()
            .any(|start| u32::from(start.rx) >= map.header.width
                || u32::from(start.ry) >= map.header.height),
        "some authored start lies outside the Size= rect"
    );
}

#[test]
fn scenario_prefix_runs_two_identical_house_passes_before_fill() {
    use crate::skirmish_launch::{
        AiDifficulty, PreFillAiHouseSlot, PreFillHouseRoster, PreFillHumanHouse, SkirmishAiSlot,
    };

    let seed = (0..100_000u32)
        .find(|seed| {
            let mut rng = SimRng::new(u64::from(*seed));
            let before = rng.logical_state().index_a;
            let _ = rng
                .next_range_u32_inclusive(HOUSE_CONSTRUCTOR_TIMER_MIN, HOUSE_CONSTRUCTOR_TIMER_MAX);
            (rng.logical_state().index_a - before).rem_euclid(250) > 1
        })
        .expect("the native ranged domain has a rejection seed");
    let roster = PreFillHouseRoster::new(
        vec![
            PreFillHumanHouse {
                priority: 4,
                source_order: 1,
                observer: false,
            },
            PreFillHumanHouse {
                priority: -7,
                source_order: 0,
                observer: true,
            },
        ],
        vec![
            PreFillAiHouseSlot {
                slot_index: 3,
                valid: true,
            },
            PreFillAiHouseSlot {
                slot_index: 1,
                valid: false,
            },
            PreFillAiHouseSlot {
                slot_index: 0,
                valid: true,
            },
        ],
    );
    assert_eq!(roster.human_nodes()[0].priority, -7);
    assert_eq!(
        roster
            .ai_slots()
            .iter()
            .map(|slot| slot.slot_index)
            .collect::<Vec<_>>(),
        vec![0, 1, 3]
    );
    assert_eq!(roster.nonobserver_house_count(), 3);
    assert_eq!(roster.created_house_count(), 6);

    let mut session = one_player_battle_launch("prefix-roster.mmx")
        .session()
        .clone();
    session.local_slot_mut().start_position = LaunchStartPosition::Position(0);
    session.opponents = (0..2)
        .map(|index| SkirmishAiSlot {
            raw_slot_index: (index + 1) as u8,
            country: LaunchCountry::Russia,
            country_random: false,
            color_index: index + 1,
            color_random: false,
            start_position: LaunchStartPosition::Position(index + 1),
            team: LaunchTeam::None,
            difficulty: AiDifficulty::Easy,
        })
        .collect();
    session.ai_player_count = session.opponents.len() as i32;
    session.set_recorded_house_roster_for_test(roster);
    let launch = MatchLaunchDescriptor::from_resolved(session).unwrap();
    let starts = [
        Waypoint {
            index: 0,
            rx: 30,
            ry: 30,
        },
        Waypoint {
            index: 1,
            rx: 40,
            ry: 40,
        },
        Waypoint {
            index: 2,
            rx: 50,
            ry: 50,
        },
    ];
    let map = prefix_map_with_starts(&starts);
    let plan =
        prepare_stock_offline_scenario_prefix_plan(&launch, &map, &map.waypoints, seed).unwrap();

    let native_plan =
        prepare_stock_offline_scenario_prefix_plan(&launch, &map, &map.waypoints, seed).unwrap();
    let mut native_rules =
        crate::rules::process_owner::NativeRulesProcessOwner::from_cold_start_sources(
            IniFile::from_str(CONTROLLED_STOCK_COUNTRIES),
            None,
            IniFile::from_bytes(b"").unwrap(),
            std::sync::Arc::default(),
            Default::default(),
        )
        .unwrap();
    let native_load = native_rules
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(None),
            &map.ini,
        )
        .unwrap();
    let (rules, _, _, receipt) = native_load.into_parts();
    let early_count = receipt.pre_reset().event_count() as u32;
    let first_super_count = receipt.pre_reset().allocated_super_weapon_type_count() as u32;
    let rebuilt_count = receipt.post_reset().event_count() as u32;
    let final_super_count = receipt.post_reset().allocated_super_weapon_type_count() as u32;
    let bound_native = native_plan
        .bind_native_rules_receipt(receipt, &launch, &rules)
        .unwrap();
    let native_checkpoints = bound_native.native_ids.checkpoints();
    let resize_count = map
        .header
        .height
        .wrapping_mul(map.header.width.wrapping_mul(2).wrapping_sub(1))
        .wrapping_add(1);
    assert_eq!(
        native_checkpoints.after_early_types,
        1_000_000 + early_count
    );
    assert_eq!(
        native_checkpoints.after_first_house_generation,
        native_checkpoints
            .after_early_types
            .wrapping_add(6 * (1 + first_super_count)),
        "observer, both valid AI rows, ordinary human, Neutral, and Special all construct"
    );
    assert_eq!(
        native_checkpoints.after_first_resize,
        native_checkpoints
            .after_first_house_generation
            .wrapping_add(resize_count),
        "the first native Cell generation uses [Map] Size and includes the dummy"
    );
    assert_eq!(
        native_checkpoints.after_rebuilt_types,
        native_checkpoints
            .after_first_resize
            .wrapping_add(rebuilt_count)
    );
    assert_eq!(
        native_checkpoints.after_final_house_generation,
        native_checkpoints
            .after_rebuilt_types
            .wrapping_add(6 * (1 + final_super_count))
    );
    assert_eq!(
        native_checkpoints.after_final_resize,
        native_checkpoints
            .after_final_house_generation
            .wrapping_add(resize_count),
        "the same live Cell identities reconstruct in the second Resize generation"
    );

    let mut reference = SimRng::new(u64::from(seed));
    let first_timers: Vec<_> = (0..6)
        .map(|_| {
            reference
                .next_range_u32_inclusive(HOUSE_CONSTRUCTOR_TIMER_MIN, HOUSE_CONSTRUCTOR_TIMER_MAX)
        })
        .collect();
    let after_first = reference.logical_state();
    let second_timers: Vec<_> = (0..6)
        .map(|_| {
            reference
                .next_range_u32_inclusive(HOUSE_CONSTRUCTOR_TIMER_MIN, HOUSE_CONSTRUCTOR_TIMER_MAX)
        })
        .collect();
    let checkpoints = plan.rng_checkpoints();
    assert_eq!(plan.first_house_timers(), first_timers);
    assert_eq!(plan.second_house_timers(), second_timers);
    assert_eq!(checkpoints.after_first_house_pass, after_first);
    assert_eq!(checkpoints.after_first_gather, after_first);
    assert_eq!(
        checkpoints.after_second_gather_and_chooser, after_first,
        "complete explicit starts make both callbacks draw-free"
    );
    assert_eq!(
        checkpoints.after_zero_draw_reset,
        checkpoints.after_second_gather_and_chooser
    );
    assert_eq!(
        checkpoints.after_second_house_pass,
        reference.logical_state()
    );

    let mut owner = ScenarioBootstrapRng::new(seed);
    owner.install_pre_fill_scenario_prefix_plan(plan).unwrap();
    let sim = owner.into_simulation(&descriptor(seed));
    assert!(
        sim.houses.is_empty(),
        "prefix emulation retains no disposable first-pass House state"
    );
}

#[test]
fn scenario_prefix_declared_thirty_starts_preserves_two_player_start29() {
    let mut source = String::from(
        "[Basic]\nMaxPlayers=30\n[Map]\nSize=0,0,64,64\nLocalSize=0,0,64,64\n[Waypoints]\n",
    );
    for index in 0..30 {
        source.push_str(&format!("{index}={}\n", 30030 + index));
    }
    source.push_str("[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n");
    let map = MapFile::from_bytes(source.as_bytes()).unwrap();
    let mut session = one_player_battle_launch("THIRTY.MAP").session().clone();
    session.humans[0].slot.start_position = LaunchStartPosition::Position(0);
    let mut guest = session.humans[0].clone();
    guest.name = "Guest".into();
    guest.raw_slot_index = Some(1);
    guest.slot.color_index = 1;
    guest.slot.start_position = LaunchStartPosition::Position(29);
    session.humans.push(guest);

    let launch = MatchLaunchDescriptor::from_resolved(session).unwrap();
    let plan =
        prepare_stock_offline_scenario_prefix_plan(&launch, &map, &map.waypoints, 17).unwrap();
    assert_eq!(plan.first_gathered_starts().len(), 30);
    assert_eq!(plan.final_gathered_starts().len(), 30);
    assert_eq!(plan.assignment().placements[1].1, map.waypoints[&29]);
    assert_eq!(
        plan.rng_checkpoints().after_first_house_pass,
        plan.rng_checkpoints().after_second_gather_and_chooser
    );
}

#[test]
fn map_houses_take_a_ui_name_key_or_keep_the_type_name() {
    use crate::sim::house_state::HouseUiName;
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[Houses]\n0=Allies\n1=Soviets\n\
         [Allies]\nUIName=Name:AlliedHouse\n[Soviets]\nUIName=\n",
    );
    let roster = crate::map::houses::parse_house_roster(&ini, &[], None);
    let mut sim = Simulation::new();
    initialize_map_roster_houses(
        &mut sim,
        &roster,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        Some(&ini),
    );
    let name = |house: &str| {
        let id = sim.interner.get(house).unwrap();
        sim.houses[&id].ui_name().clone()
    };
    assert_eq!(name("Allies"), HouseUiName::Csf("Name:AlliedHouse".into()));
    assert_eq!(name("Soviets"), HouseUiName::TypeName);
}

#[test]
fn launch_houses_take_each_humans_handle_and_computer_ui_names() {
    use crate::sim::house_state::HouseUiName;
    // CreateHouses 688092..6880A4: each human its own node's handle (at
    // most 20 wide chars), even a duplicate; 688252..688270: computers
    // TXT_COMPUTER. Owner keys stay distinct.
    let mut session = one_player_battle_launch("names.mmx").session().clone();
    session.humans[0].name = "Twentyone-characters".to_string() + "X";
    let mut peer = session.humans[0].clone();
    peer.raw_slot_index = Some(1);
    peer.slot.color_index = 1;
    peer.name = "Remote".to_string();
    let mut twin = peer.clone();
    twin.raw_slot_index = Some(2);
    twin.slot.color_index = 2;
    session.humans.push(peer);
    session.humans.push(twin);

    let launch = MatchLaunchDescriptor::from_resolved(session).unwrap();
    let mut sim = Simulation::new();
    initialize_skirmish_launch_houses(
        &mut sim,
        &HouseRoster::default(),
        &techno_constructor_start_rules(),
        &launch,
    );
    let names: Vec<_> = normalized_launch_slots(launch.session())
        .iter()
        .map(|slot| {
            let owner = sim.interner.get(&slot.owner_name).unwrap();
            (
                slot.owner_name.clone(),
                sim.houses[&owner].ui_name().clone(),
            )
        })
        .collect();
    assert_eq!(
        names[0].1,
        HouseUiName::Handle("Twentyone-characters".into())
    );
    assert_eq!(
        names[1],
        ("Remote".into(), HouseUiName::Handle("Remote".into()))
    );
    assert_eq!(names[2].1, HouseUiName::Handle("Remote".into()));
    assert_ne!(names[2].0, "Remote");
    assert!(
        names[3..]
            .iter()
            .all(|(_, name)| *name == HouseUiName::Computer)
    );
    assert_eq!(
        HouseUiName::bounded("\u{1F600}".repeat(11).as_str())
            .chars()
            .count(),
        10
    );
}

#[test]
fn staged_simulation_owns_fill_and_generated_replay_without_reconstruction() {
    use crate::map::construction_trace::{RmgConstructionPhase, RmgConstructionTrace};

    let seed = 0x51C0_1005;
    let mut reference = SimRng::new(u64::from(seed));
    let owner = ScenarioBootstrapRng::new(seed);
    let mut sim = owner.into_simulation(&descriptor(seed));
    // This isolated RNG fixture omits the full native Rules prefix.
    *sim.native_unique_ids =
        Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
    sim.session.set_binary_frame_for_test(77);
    let retained_handle = sim.substrate.allocate_stable_id();

    {
        let (mut scenario_fill, variant_main) =
            terrain_load_draws(&mut sim.scenario_rng, &mut sim.main_rng);
        assert_eq!(
            scenario_fill.next_range_u32_inclusive(5, 17),
            reference.next_range_u32_inclusive(5, 17),
        );
        let _ = variant_main.next_u32();
    }

    let mut trace = RmgConstructionTrace::default();
    trace.push_emitted(
        RmgConstructionPhase::BridgeRepairHut,
        "CABHUT".to_string(),
        0,
        (10, 11),
    );
    let expected_word = (reference.next_u32() & 0xFFFF) as u16;
    let bindings = replay_staged_generated_construction_trace(
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &trace,
    )
    .expect("staged owner replays the accepted constructor event");

    assert_eq!(
        bindings
            .entry(0)
            .expect("emitted constructor binding")
            .techno_ctor_random_word,
        expected_word,
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng).scenario,
        reference.logical_state()
    );
    assert_eq!(sim.session.binary_frame(), 77);
    assert_eq!(retained_handle, 1);
    assert_eq!(sim.substrate.allocate_stable_id(), 2);
}

/// Two humans then two AIs, in the House order CreateHouses builds.
fn quick_coop_session(
    humans: [LaunchStartPosition; 2],
    ais: [LaunchStartPosition; 2],
) -> SkirmishLaunchSession {
    let mut session = one_player_battle_launch("quick-coop.map").session().clone();
    let mut partner = session.humans[0].clone();
    partner.raw_slot_index = Some(1);
    partner.name = "Partner".to_string();
    partner.slot.color_index = 1;
    session.humans.push(partner);
    for (human, start) in session.humans.iter_mut().zip(humans) {
        human.slot.start_position = start;
    }
    session.opponents = ais
        .into_iter()
        .enumerate()
        .map(
            |(index, start_position)| crate::skirmish_launch::SkirmishAiSlot {
                raw_slot_index: index as u8 + 2,
                country: LaunchCountry::Russia,
                country_random: false,
                color_index: index as u8 + 2,
                color_random: false,
                start_position,
                team: LaunchTeam::None,
                difficulty: crate::skirmish_launch::AiDifficulty::Easy,
            },
        )
        .collect();
    session.ai_player_count = 2;
    use crate::skirmish_launch::{PreFillAiHouseSlot, PreFillHouseRoster, PreFillHumanHouse};
    session.set_recorded_house_roster_for_test(PreFillHouseRoster::new(
        (0..2)
            .map(|order| PreFillHumanHouse {
                priority: i32::from(order),
                source_order: order,
                observer: false,
            })
            .collect(),
        (0..8)
            .map(|slot_index| PreFillAiHouseSlot {
                slot_index,
                valid: matches!(slot_index, 2 | 3),
            })
            .collect(),
    ));
    session
}

/// Starts on one row at x = 10, 20, 40, 80, 100.
fn quick_coop_row() -> Vec<Waypoint> {
    [10, 20, 40, 80, 100]
        .into_iter()
        .enumerate()
        .map(|(index, rx)| Waypoint {
            index: index as u32,
            rx,
            ry: 10,
        })
        .collect()
}

fn quick_coop_assign(session: &SkirmishLaunchSession, rng: &mut SimRng) -> Vec<(u16, usize)> {
    let starts = quick_coop_row();
    let preassignment = native_preassign_launch_start_table(session, starts.len());
    let assignment =
        native_assign_quick_coop_starts_from_preassignment(session, &starts, &preassignment, rng)
            .unwrap();
    assignment
        .placements
        .iter()
        .map(|(slot, start)| (start.rx, *slot))
        .collect()
}

#[test]
fn quick_coop_starts_seat_humans_first_and_ignore_preset_ai_starts() {
    use LaunchStartPosition::{Auto, Position};
    // Human A keeps preset start 2. With 2 and AI 1's preset 4 used,
    // human B takes the farthest free start (x 10). AI 1 then picks as
    // if it had no preset: farthest from 10, 40 and 100 is x 80. AI 2
    // takes the last free start.
    let session = quick_coop_session([Position(2), Auto], [Position(4), Auto]);
    let mut rng = SimRng::new(0x5EE9);
    let before = rng.state();
    let mut placements = quick_coop_assign(&session, &mut rng);
    placements.sort_by_key(|(_, slot)| *slot);
    assert_eq!(placements, vec![(40, 0), (10, 1), (80, 2), (20, 3)]);
    assert_eq!(rng.state(), before, "no picker branch here draws");

    let starts = quick_coop_row();
    let preassignment = native_preassign_launch_start_table(&session, starts.len());
    let assignment = native_assign_quick_coop_starts_from_preassignment(
        &session,
        &starts,
        &preassignment,
        &mut rng,
    )
    .unwrap();
    assert_eq!(
        assignment.start_table,
        vec![Some(1), Some(3), Some(0), Some(2), Some(2)]
    );
}

/// Online play: seated players deploy their own MCVs through the deploy key's
/// DEPLOY record and the self-click Unload record, and every peer agrees,
/// when colour order moves senders off lobby places, when an observer's
/// House comes before a player's, and for the second player on a shared
/// start. Each seat runs the checks its client's producer runs.
mod online_mcv_deploy {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::command::Command;
    use crate::sim::runtime::{SimResources, SimRuntime};
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::{FrameEffects, TickLane};
    use crate::skirmish_launch::LaunchStartPosition;

    #[derive(Clone, Copy, Debug)]
    enum Producer {
        DeployKey,
        SelfClick,
    }

    #[derive(Clone, Copy)]
    struct Seat {
        name: &'static str,
        color: u8,
        start: Option<u8>,
        observer: bool,
    }

    const SPOTS: [(u16, u16); 4] = [(6, 6), (22, 6), (6, 22), (22, 22)];

    fn rules() -> RuleSet {
        let ini = launch_fixture_ini(
            "[InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=AMCV\n[BuildingTypes]\n0=YARD\n[AMCV]\nStrength=1000\nSpeed=5\nROT=5\nSight=4\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nDeploysInto=YARD\n[YARD]\nStrength=1000\nConstructionYard=yes\nDeployFacing=4\n[Unload]\nRate=0.016\n[Clear]\nBuildable=yes\n",
        );
        RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str("[YARD]\nFoundation=4x3\n"),
        )
        .unwrap()
    }

    /// One peer's world: `local` is this process's human. Returns each
    /// House's MCV, in seat order.
    fn perspective(local: usize, seats: &[Seat]) -> (SimRuntime, Vec<(String, u64)>) {
        let rules = rules();
        let mut session = one_player_battle_launch("shared-world.map")
            .session()
            .clone();
        let template = session.humans[0].clone();
        session.humans = seats
            .iter()
            .enumerate()
            .map(|(index, seat)| {
                let mut human = template.clone();
                human.name = seat.name.into();
                human.raw_slot_index = Some(index as u8);
                human.set_observer(seat.observer);
                human.slot.color_index = seat.color;
                human.slot.start_position = seat
                    .start
                    .map_or(LaunchStartPosition::Auto, LaunchStartPosition::Position);
                human
            })
            .collect();
        session.local_player_index = local;
        session.options.short_game = false;
        session.options.bases = false;
        session.options.unit_count = 0;
        let launch = MatchLaunchDescriptor::from_resolved(session).unwrap();
        let mut sim = Simulation::with_seed(91);
        sim.session.set_game_mode(ScenarioGameMode::Wol);
        sim.session.install_network_timing(10);
        initialize_skirmish_launch_houses(&mut sim, &HouseRoster::default(), &rules, &launch);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        *sim.fog = crate::sim::vision::FogState::new(32, 32);
        let mut mcvs = Vec::new();
        for seat in seats {
            let Some(id) = sim.interner.get(seat.name) else {
                continue;
            };
            if seat.observer || !sim.houses.contains_key(&id) {
                continue;
            }
            let (x, y) = SPOTS[mcvs.len()];
            let mcv = sim
                .spawn_object("AMCV", seat.name, x, y, 0, &rules)
                .unwrap();
            mcvs.push((seat.name.to_string(), mcv));
        }
        sim.finalize_scenario_post_map(crate::sim::scenario_post_map::ScenarioPostMapInput {
            map_width: 32,
            map_height: 32,
            fill_silos: false,
            rules: &rules,
            overlay_registry: rules.overlay_registry(),
            house_roster: &HouseRoster::default(),
            construction_rules: sim.session.rule_policy(),
            skirmish_session: Some(&launch),
            campaign_map: None,
            stage_home_global: None,
        })
        .unwrap();
        sim.hash_state_every(std::num::NonZeroU64::MIN);
        (
            SimRuntime {
                simulation: sim,
                resources: std::sync::Arc::new(SimResources::new(rules)),
            },
            mcvs,
        )
    }

    fn yards_of(sim: &Simulation) -> Vec<String> {
        let mut owners: Vec<String> = sim
            .entities()
            .values()
            .filter(|e| !e.death.is_dying() && sim.interner.resolve(e.type_ref()) == "YARD")
            .map(|e| sim.interner.resolve(e.owner()).to_string())
            .collect();
        owners.sort();
        owners
    }

    /// Each `deployers` human, on its own peer, makes the order the client
    /// would make for its House's MCV; every peer, an observer's too,
    /// receives every record.
    fn run(seats: &[Seat], deployers: &[usize], producer: Producer) {
        let mut peers: Vec<_> = (0..seats.len())
            .map(|index| (index, perspective(index, seats)))
            .collect();
        let mcvs = peers[0].1.1.clone();
        for (_, (_, other)) in &peers {
            assert_eq!(*other, mcvs, "every peer builds the same MCVs");
        }
        let rules = rules();
        let mut records = Vec::new();
        let mut expected = Vec::new();
        for &deployer in deployers {
            let (_, (runtime, _)) = peers
                .iter()
                .find(|(index, _)| *index == deployer)
                .expect("deployer peer");
            let sim = &runtime.simulation;
            let control = sim.control_projection();
            let owner = control
                .local_command_house()
                .unwrap_or_else(|| panic!("{} has no command House", seats[deployer].name));
            let owner_name = sim.interner.resolve(owner).to_string();
            let &(_, mcv) = mcvs
                .iter()
                .find(|(name, _)| *name == owner_name)
                .unwrap_or_else(|| panic!("{owner_name} has no MCV"));
            let who = format!("{} ({owner_name}) {producer:?}", seats[deployer].name);
            assert!(
                sim.can_deploy_slash_unload(mcv, &rules),
                "{who}: CanDeploySlashUnload"
            );
            let record = match producer {
                // The deploy key's walk (`deploy_key_commands`): controllable
                // or active, then the encoded DEPLOY record's admission.
                Producer::DeployKey => {
                    assert!(
                        sim.local_techno_controllable_with(&control, mcv, &rules)
                            || sim.local_techno_is_active_with(&control, mcv, &rules),
                        "{who}: controllable"
                    );
                    let record = sim
                        .encode_deploy_record(owner, mcv)
                        .unwrap_or_else(|| panic!("{who}: no record"));
                    assert!(
                        sim.can_issue_local_command(
                            &Command::SynchronizedRecord {
                                record: record.clone()
                            },
                            &rules
                        ),
                        "{who}: can_issue_local_command"
                    );
                    record
                }
                // Self-click (`self_action`): owned actor and a clear site,
                // then the order's admission before it is encoded.
                Producer::SelfClick => {
                    let mcv_owner = sim.entities().get(mcv).unwrap().owner();
                    assert!(
                        control.can_order_from(mcv_owner, owner),
                        "{who}: can_order_from"
                    );
                    assert!(
                        !sim.unit_self_deploy_site_refused(
                            mcv,
                            &rules,
                            Some(rules.overlay_registry())
                        ),
                        "{who}: self-click NoDeploy"
                    );
                    let order = Command::DeployMcv { entity_id: mcv };
                    assert!(
                        sim.can_issue_local_command(&order, &rules),
                        "{who}: can_issue_local_command"
                    );
                    sim.encode_megamission_record(owner, &order)
                        .unwrap_or_else(|| panic!("{who}: no record"))
                }
            };
            records.push(record);
            expected.push(owner_name);
        }
        expected.sort();
        for (_, (runtime, _)) in &mut peers {
            for record in &records {
                assert!(
                    runtime
                        .simulation
                        .admit_native_command_record(record.clone())
                );
            }
        }
        for frame in 0..300 {
            let mut hashes = Vec::new();
            for (index, (runtime, _)) in &mut peers {
                let view = seats[*index].name;
                let current = runtime
                    .simulation
                    .session
                    .current_house()
                    .map(|house| runtime.simulation.interner.resolve(house).to_string())
                    .unwrap_or_else(|| view.to_string());
                let _ = prepare_fog_view_for(
                    &runtime.simulation.interner,
                    &mut runtime.simulation.fog,
                    &current,
                );
                let step = runtime
                    .advance_frame(&[], 33, TickLane::Ordinary, &mut FrameEffects::empty())
                    .unwrap();
                assert!(step.tick.frame_committed && step.tick.state_hash.is_some());
                hashes.push(step.tick.state_hash);
            }
            assert!(
                hashes.windows(2).all(|pair| pair[0] == pair[1]),
                "peers differ at frame {frame}: {hashes:?}"
            );
        }
        for (index, (runtime, _)) in &peers {
            assert_eq!(
                yards_of(&runtime.simulation),
                expected,
                "{producer:?}: yards on {}'s peer",
                seats[*index].name
            );
        }
    }

    fn four_reversed_colours() -> [Seat; 4] {
        // Colours run against lobby order, so House order (sorted by colour)
        // and each player's sender differ from their lobby place.
        [
            Seat {
                name: "Host",
                color: 6,
                start: None,
                observer: false,
            },
            Seat {
                name: "Guest",
                color: 4,
                start: None,
                observer: false,
            },
            Seat {
                name: "Third",
                color: 2,
                start: None,
                observer: false,
            },
            Seat {
                name: "Fourth",
                color: 0,
                start: None,
                observer: false,
            },
        ]
    }

    /// Control: the harness must refuse a seat's deploy of another seat's
    /// MCV through either record, so the passing runs below prove
    /// admission, not a no-op check.
    #[test]
    fn a_seat_cannot_deploy_another_seats_mcv() {
        foreign_deploy_is_refused(Producer::DeployKey);
        foreign_deploy_is_refused(Producer::SelfClick);
    }

    fn foreign_deploy_is_refused(producer: Producer) {
        let seats = four_reversed_colours();
        let (mut host, mcvs) = perspective(0, &seats);
        let sim = &host.simulation;
        let owner = sim.control_projection().local_command_house().unwrap();
        let owner_name = sim.interner.resolve(owner).to_string();
        // The sender byte is the colour-sorted House index, not the lobby place.
        let houses: Vec<String> = sim
            .houses
            .order()
            .iter()
            .map(|house| sim.interner.resolve(*house).to_string())
            .collect();
        assert_eq!(&houses[..4], ["Fourth", "Third", "Guest", "Host"]);
        let &(_, foreign) = mcvs.iter().find(|(name, _)| *name != owner_name).unwrap();
        let record = match producer {
            Producer::DeployKey => sim.encode_deploy_record(owner, foreign),
            Producer::SelfClick => {
                sim.encode_megamission_record(owner, &Command::DeployMcv { entity_id: foreign })
            }
        }
        .unwrap();
        assert_eq!(record.house_id(), 3, "Host sends as House 3");
        assert!(host.simulation.admit_native_command_record(record));
        for _ in 0..300 {
            let _ =
                prepare_fog_view_for(&host.simulation.interner, &mut host.simulation.fog, "Host");
            host.advance_frame(&[], 33, TickLane::Ordinary, &mut FrameEffects::empty())
                .unwrap();
        }
        assert!(yards_of(&host.simulation).is_empty(), "{producer:?}");
    }

    #[test]
    fn every_seat_deploys_its_mcv_with_the_deploy_key() {
        run(&four_reversed_colours(), &[0, 1, 2, 3], Producer::DeployKey);
    }

    #[test]
    fn every_seat_deploys_its_mcv_by_self_click() {
        run(&four_reversed_colours(), &[0, 1, 2, 3], Producer::SelfClick);
    }

    #[test]
    fn seats_after_an_observer_deploy_their_mcvs() {
        // The observer's colour (8) sorts before Host's extra colour 9, so
        // Host's House and sender come after the observer's.
        let seats = [
            Seat {
                name: "Host",
                color: 9,
                start: None,
                observer: false,
            },
            Seat {
                name: "Watcher",
                color: 8,
                start: None,
                observer: true,
            },
            Seat {
                name: "Guest",
                color: 1,
                start: None,
                observer: false,
            },
            Seat {
                name: "Third",
                color: 0,
                start: None,
                observer: false,
            },
        ];
        let (host, _) = perspective(0, &seats);
        let sim = &host.simulation;
        let index = |name| sim.houses.index_of(sim.interner.get(name).unwrap());
        assert_eq!(index("Watcher"), Some(2));
        assert_eq!(index("Host"), Some(3));
        run(&seats, &[0, 2, 3], Producer::DeployKey);
        run(&seats, &[0, 2, 3], Producer::SelfClick);
    }

    #[test]
    fn the_second_player_on_a_shared_start_deploys_its_mcv() {
        let seats = [
            Seat {
                name: "Host",
                color: 0,
                start: Some(0),
                observer: false,
            },
            Seat {
                name: "Guest",
                color: 2,
                start: Some(1),
                observer: false,
            },
            Seat {
                name: "Mate",
                color: 1,
                start: Some(0),
                observer: false,
            },
        ];
        // Senders follow colour: Host 0, Mate 1, Guest 2. Mate shares Host's
        // House (0) and has none of its own; Guest, who shares nothing, has
        // House 1 but sends as 2. Only the shared-House table maps them.
        let (mate, mcvs) = perspective(2, &seats);
        let sim = &mate.simulation;
        assert!(
            sim.interner
                .get("Mate")
                .is_none_or(|id| !sim.houses.contains_key(&id))
        );
        assert_eq!(mcvs.len(), 2);
        let owner = sim.control_projection().local_command_house().unwrap();
        assert_eq!(sim.interner.resolve(owner), "Host");
        assert_eq!(sim.houses.index_of(owner), Some(0));
        let record = sim.encode_deploy_record(owner, mcvs[0].1).unwrap();
        assert_eq!(record.house_id(), 1, "Mate sends as its own source");
        let (guest, mcvs) = perspective(1, &seats);
        let sim = &guest.simulation;
        let owner = sim.control_projection().local_command_house().unwrap();
        assert_eq!(sim.interner.resolve(owner), "Guest");
        assert_eq!(sim.houses.index_of(owner), Some(1));
        let record = sim.encode_deploy_record(owner, mcvs[1].1).unwrap();
        assert_eq!(record.house_id(), 2, "Guest sends as its own source");
        // Mate and Guest deploy.
        run(&seats, &[2, 1], Producer::DeployKey);
        run(&seats, &[2, 1], Producer::SelfClick);
    }
}
