//! Native deployment/Stop receivers and separate Unit/MCV regressions.

#![cfg(test)]

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::command::Command;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::authority::mission_host_promote;
use crate::sim::shield::ShieldState;
use crate::sim::world::can_undeploy_building_runtime;
use crate::sim::world::{SimSoundEvent, Simulation};

#[path = "ground_transport_deploy_tests.rs"]
mod ground_transport_deploy_tests;

const MCV_ART: &str = "[GACNST]\nFoundation=4x3\n\
    [GAPOWR]\nFoundation=1x1\n[YAREFN]\nFoundation=2x2\n\
    [GAREFN]\nFoundation=2x2\n[GAPILE]\nFoundation=2x2\n\
    [GAWEAP]\nFoundation=3x2\n[GAAIRC]\nFoundation=2x2\n[GATECH]\nFoundation=2x2\n";

fn make_recalc_mcv_rules(vector_values: &str) -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&recalc_mcv_text(vector_values)),
        &IniFile::from_str(MCV_ART),
    )
    .expect("Recalc deploy fixture")
}

/// An MCV and its construction yard both bind `TestShield`; the deploy must
/// carry the MCV's shield points to the building (`SyncShieldToAnother`).
fn make_shield_mcv_rules() -> RuleSet {
    let text = format!(
        "{}\n\
         [ShieldTypes]\n0=TestShield\n\
         [TestShield]\nStrength=100\nInitialStrength=100\n",
        recalc_mcv_text("0,0,0")
            .replace(
                "[AMCV]\nStrength=450\nSpeed=5\nDeploysInto=GACNST\n",
                "[AMCV]\nStrength=450\nSpeed=5\nDeploysInto=GACNST\nShieldType=TestShield\n",
            )
            .replace(
                "[GACNST]\nOwner=Americans\n",
                "[GACNST]\nOwner=Americans\nShieldType=TestShield\n",
            )
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &IniFile::from_str(MCV_ART),
    )
    .expect("Shield deploy fixture")
}

fn recalc_mcv_text(vector_values: &str) -> String {
    format!(
        "[General]\n\
         HarvesterUnit=HARV\n\
         AISlaveMinerNumber={vector_values}\n\
         AIExtraRefineries={vector_values}\n\
         AlliedBaseDefenseCounts={vector_values}\n\
         SovietBaseDefenseCounts={vector_values}\n\
         ThirdBaseDefenseCounts={vector_values}\n\
         [AI]\n\
         BuildConst=GACNST\nBuildPower=GAPOWR\nBuildRefinery=GAREFN\n\
         BuildBarracks=GAPILE\nBuildWeapons=GAWEAP\nBuildRadar=GAAIRC\nBuildTech=GATECH\n\
         [Countries]\n0=Americans\n[Sides]\nAllied=Americans\n[Americans]\nSide=Allied\n\
         [InfantryTypes]\n\
         [VehicleTypes]\n0=AMCV\n1=HARV\n2=SMIN\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=GACNST\n1=GAPOWR\n2=GAREFN\n3=GAPILE\n4=GAWEAP\n5=GAAIRC\n6=GATECH\n7=YAREFN\n\
         [AMCV]\nStrength=450\nSpeed=5\nDeploysInto=GACNST\n\
         [HARV]\nOwner=Americans\nStrength=100\nSpeed=5\n\
         [SMIN]\nOwner=Americans\nStrength=100\nSpeed=5\nDeploysInto=YAREFN\n\
         [GACNST]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\nStrength=1000\nConstructionYard=yes\n\
         [GAPOWR]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\nStrength=750\n\
         [GAREFN]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\nStrength=1000\n\
         [GAPILE]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\nStrength=500\n\
         [GAWEAP]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\nStrength=1000\n\
         [GAAIRC]\nOwner=Americans\nAIBuildThis=no\nStrength=600\n\
         [GATECH]\nOwner=Americans\nAIBuildThis=no\nStrength=500\n\
         [YAREFN]\nOwner=Americans\nStrength=1000\n\
         [Clear]\nBuildable=yes\n"
    )
}

fn spawn_infantry(sim: &mut Simulation, type_str: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    let owner_id = sim.interner.intern(owner);
    let type_id = sim.interner.intern(type_str);
    let id = sim.next_stable_object_id();
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id() + 1);
    let e = GameEntity::new_at_frame_zero_for_test(
        id,
        rx,
        ry,
        0,
        0,
        owner_id,
        Health::new(125),
        type_id,
        EntityCategory::Infantry,
        0,
        5,
        false,
    );
    // A directly-inserted GameEntity keeps the constructed `in_limbo` byte;
    // production spawns clear it through Reveal, and order admission reads it.
    sim.substrate.entities.insert_pair(e);
    sim.substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    id
}

/// A Simulation on the shared flat arena, whose ground a Construction Yard
/// may stand on.
fn deploy_sim(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    sim
}

/// `UnitClass::Deploy` reaches Computer_Paranoid through `0x00505180`
/// (`0x007398D9`, `0x005051AF`), after the base center and before the
/// Recalc: a computer MCV's deploy allies the computer houses against the
/// human.
#[test]
fn a_computer_mcv_deploy_turns_the_computers_paranoid() {
    let mut rules = make_recalc_mcv_rules("0,0,0");
    rules.general.allies_allowed = true;
    let mut sim = deploy_sim(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    // Every house is of the fixture's one country, which `[Sides]` lists as
    // Allied: a type outside every list would answer Find_Index's -1 for a
    // ruleset without a `Civilian` side, and Can_Ally refuses that house.
    let americans = sim.interner.intern("Americans");
    for (owner, human) in [("Player", true), ("Americans", false), ("Computer2", false)] {
        let id = sim.interner.intern(owner);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                id,
                0,
                Some(americans),
                human,
                5000,
                10,
            ));
    }
    let mcv = sim
        .spawn_object("AMCV", "Americans", 20, 22, 128, &rules)
        .expect("spawn MCV");
    assert!(sim.house_alliances.as_map().is_empty());
    assert!(sim.deploy_mcv(
        mcv,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let allies = |name: &str| sim.house_alliances.as_map()[&name.to_ascii_uppercase()].clone();
    assert!(allies("Americans").contains("COMPUTER2"));
    assert!(allies("Computer2").contains("AMERICANS"));
    let player = sim.interner.get("Player").unwrap();
    for computer in ["Americans", "Computer2"] {
        let id = sim.interner.get(computer).unwrap();
        assert_eq!(sim.houses[&id].enemy_house(), Some(player), "{computer}");
    }
}

/// Phobos `[General] GatherWhenMCVDeploy=no` skips only the native call at
/// `0x00739926`: the yard still deploys and every earlier write stays.
#[test]
fn gather_when_mcv_deploy_no_leaves_the_ground_force_alone() {
    use crate::sim::mission::{MissionId, MissionType};

    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::HouseDifficulty;

    for (profile, general, gathers) in [
        (AiProfile::Original, "", true),
        (AiProfile::Original, "GatherWhenMCVDeploy=no\n", false),
        (AiProfile::Adaptive, "", false),
        (AiProfile::Vera, "", false),
        (AiProfile::Adaptive, "GatherWhenMCVDeploy=yes\n", true),
        (AiProfile::Adaptive, "GatherWhenMCVDeploy=no\n", false),
    ] {
        let text = recalc_mcv_text("0,0,0")
            .replacen("[General]\n", &format!("[General]\n{general}"), 1)
            .replace("[InfantryTypes]\n", "[InfantryTypes]\n0=E1\n")
            + "[E1]\nStrength=125\nSpeed=4\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n";
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&text),
            &IniFile::from_str(MCV_ART),
        )
        .expect("deploy regroup fixture");
        assert_eq!(rules.phobos(), !general.is_empty(), "{general}");
        let mut sim = deploy_sim(&rules);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        add_house(&mut sim, "Americans", false);
        let owner = sim.interner.get("Americans").unwrap();
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(profile, &rules, 0, 0);
        assert_eq!(
            house.commander_controls_units(&rules),
            profile != AiProfile::Original
        );
        let mcv = sim
            .spawn_object("AMCV", "Americans", 20, 22, 128, &rules)
            .expect("spawn MCV");
        let forces = [
            sim.spawn_object("HARV", "Americans", 8, 26, 0, &rules)
                .expect("spawn tank"),
            sim.spawn_object("E1", "Americans", 9, 27, 0, &rules)
                .expect("spawn infantry"),
        ];
        for id in forces {
            sim.substrate
                .entities
                .get_mut(id)
                .expect("ground force")
                .set_archive_target(Some(TargetKind::Cell(8, 26)));
        }
        assert!(sim.deploy_mcv(
            mcv,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
        let ordered = |id| {
            let mission = sim
                .substrate
                .entities
                .mission(id)
                .expect("ground force");
            mission.current() == MissionId::from_known(MissionType::Move)
                || mission.queued() == MissionId::from_known(MissionType::Move)
        };
        for id in forces {
            let entity = sim.substrate.entities.get(id).expect("ground force");
            if gathers {
                assert!(
                    entity.navigation.nav_com().is_some(),
                    "{general}: destination"
                );
                assert_eq!(entity.archive_target(), None, "{general}: archive");
                assert!(ordered(id), "{general}: Move");
            } else {
                assert_eq!(
                    entity.archive_target(),
                    Some(TargetKind::Cell(8, 26)),
                    "{general}: archive kept"
                );
                assert!(entity.navigation.nav_com().is_none(), "{general}: nav_com");
                assert!(!ordered(id), "{general}: no Move");
            }
        }
    }
}

/// Phobos `AISetBaseCenter=no` (`0x7398D9..0x73992B`): a computer MCV deploy
/// that leaves the house with more than one Construction Yard skips the
/// base-center write, the `RefreshBuildOptionsAfterDeploy` rerun and the
/// `GatherWhenMCVDeploy` hook. The default writes the deployed yard's cell.
#[test]
fn ai_set_base_center_no_keeps_the_old_center_after_a_second_yard() {
    for (set_center, writes) in [(false, false), (true, true)] {
        let mut rules = make_recalc_mcv_rules("0,0,0");
        rules.set_phobos_for_test(true);
        rules.general.ai_set_base_center = set_center;
        let mut sim = deploy_sim(&rules);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        add_house(&mut sim, "Americans", false);
        let owner = sim.interner.intern("Americans");
        let first_yard = sim
            .spawn_object("GACNST", "Americans", 10, 10, 0, &rules)
            .expect("spawn the first yard");
        let mcv = sim
            .spawn_object("AMCV", "Americans", 20, 22, 128, &rules)
            .expect("spawn MCV");
        assert!(sim.deploy_mcv(
            mcv,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
        let gacnst = sim.interner.intern("GACNST");
        let deployed = sim
            .substrate
            .entities
            .iter_sorted()
            .find(|(id, entity)| {
                *id != first_yard && entity.owner() == owner && entity.type_ref() == gacnst
            })
            .map(|(id, _)| id)
            .expect("the deployed yard");
        let yard = sim.substrate.entities.get(deployed).expect("deployed yard");
        let yard_cell = (yard.position.rx(), yard.position.ry());
        if writes {
            assert_eq!(sim.houses[&owner].base_center(), Some(yard_cell));
        } else {
            assert_ne!(sim.houses[&owner].base_center(), Some(yard_cell));
        }
    }
}

#[test]
fn an_mcv_deploy_moves_the_shield_onto_the_building() {
    let rules = make_shield_mcv_rules();
    let mut sim = deploy_sim(&rules);
    add_house(&mut sim, "Player", true);
    let mcv = sim
        .spawn_object("AMCV", "Player", 20, 22, 128, &rules)
        .expect("spawn MCV");
    sim.substrate
        .entities
        .get_mut(mcv)
        .expect("MCV")
        .seldom
        .shield = Some(Box::new(ShieldState::new("TestShield".to_owned(), 40, 100)));
    assert!(sim.deploy_mcv(
        mcv,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let building = sim
        .substrate
        .entities
        .values_of_category(EntityCategory::Structure)
        .next()
        .expect("deployed construction yard");
    assert_eq!(
        building.seldom.shield.as_ref().map(|shield| shield.hp()),
        Some(40),
        "the constructor's full shield must be replaced by the MCV's points"
    );
}

fn add_house(sim: &mut Simulation, owner: &str, is_human: bool) {
    let owner_id = sim.interner.intern(owner);
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner_id,
            0,
            Some(owner_id),
            is_human,
            5000,
            10,
        ));
}

#[test]
fn mcv_redeploy_option_does_not_gate_non_conyard_undeploys_into() {
    let ini = IniFile::from_str(
        "\
[InfantryTypes]
[VehicleTypes]
0=SMIN
[AircraftTypes]
[BuildingTypes]
0=YAREFN
[SMIN]
Strength=2000
Speed=3
[YAREFN]
Strength=1000
UndeploysInto=SMIN
",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(MCV_ART))
        .expect("rules");
    let mut sim = Simulation::new();
    add_house(&mut sim, "Americans", true);
    let refinery = sim
        .spawn_object("YAREFN", "Americans", 19, 21, 0, &rules)
        .expect("spawn refinery");
    sim.session.game_options_mut_for_test().mcv_redeploy = false;

    assert!(can_undeploy_building_runtime(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        refinery,
        false,
        &rules
    ));
}

/// Reproduce only the prior state declared by an original execution row. These
/// authored Type/ART records represent supplied native memory, not retail tuning.
/// The tests exercise the production readers; expected outputs stay in native JSON.
fn native_deploy_rules(input: &serde_json::Value) -> RuleSet {
    let type_name = input["type_id"].as_str().unwrap_or("E1");
    let delays = input["delays"].as_array().map_or_else(
        || "15,25,100".to_owned(),
        |values| {
            values
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",")
        },
    );
    let weapon_keys = if input["weapon_present"].as_bool().unwrap_or(true) {
        "Primary=SUPPLIED0\nSecondary=SUPPLIED1\n"
    } else {
        ""
    };
    let idle_keys = input["idle_action_frequency"]
        .as_f64()
        .map(|frequency| format!("[AudioVisual]\nIdleActionFrequency={frequency}\n"))
        .unwrap_or_default();
    // Ares 3.0 tests IsDesolator where the stock deploy shim tests
    // ImmuneToRadiation (hooks 0x5215F9/0x52138C); a type other than DESO
    // authors it from the row's immune bit so the executions keep their gate.
    let desolator = if crate::rules::ares_switch::ares_way() && type_name != "DESO" {
        format!("IsDesolator={}\n", input["immune"].as_i64().unwrap_or(0))
    } else {
        String::new()
    };
    let ini = IniFile::from_str(&format!(
        "{idle_keys}[General]\nAIAutoDeployFrameDelay={delays}\n\
         [Guard]\nRate=0.1\n[Sticky]\nRate=0.1\n[Area Guard]\nRate=0.1\n[Move]\nRate=0.1\n\
         [AI]\nBlockagePathDelay={}\n[InfantryTypes]\n0={type_name}\n\
         [{type_name}]\nStrength=100\nSpeed=4\n\
         Locomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n\
         Deployer={}\nDeployedCrushable={}\nDeployFire={}\nUndeployDelay={}\nImmuneToRadiation={}\n\
         SprayAttack={}\nDeploySound=GIDeploy\nUndeploySound=GIUndeploy\n\
         {desolator}{weapon_keys}\n\
         [SUPPLIED0]\nAreaFire={}\n[SUPPLIED1]\nAreaFire={}\n",
        input["blockage_path_delay"].as_i64().unwrap_or(0),
        input["deployer"].as_i64().unwrap_or(1),
        input["crushable"].as_i64().unwrap_or(0),
        input["deploy_fire"].as_i64().unwrap_or(1),
        input["undeploy_delay"].as_i64().unwrap_or(-1),
        input["immune"].as_i64().unwrap_or(0),
        input["spray_attack"].as_i64().unwrap_or(0),
        i32::from(
            input["area_fire"].as_i64().unwrap_or(0) != 0
                && input["area_slot"].as_i64().unwrap_or(1) == 0
        ),
        i32::from(
            input["area_fire"].as_i64().unwrap_or(0) != 0
                && input["area_slot"].as_i64().unwrap_or(1) == 1
        ),
    ));
    let mut counts = [input["count"].as_i64().unwrap_or(6) as i32; 42];
    for record in input["counts"].as_array().into_iter().flatten() {
        counts[record[0].as_u64().unwrap() as usize] = record[1].as_i64().unwrap() as i32;
    }
    let mut text = format!("[{type_name}]\nSequence=SuppliedSequence\n[SuppliedSequence]\n");
    for (name, count) in crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES
        .iter()
        .zip(counts)
    {
        text.push_str(&format!("{name}=100,{count},6\n"));
    }
    let art = IniFile::from_str(&text);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn native_coord(value: &serde_json::Value) -> Option<crate::sim::components::DriveCoord> {
    let xyz = value.as_array().unwrap();
    let coord = crate::sim::components::DriveCoord {
        x: xyz[0].as_i64().unwrap() as i32,
        y: xyz[1].as_i64().unwrap() as i32,
        z: xyz[2].as_i64().unwrap() as i32,
    };
    (coord.x != 0 || coord.y != 0 || coord.z != 0).then_some(coord)
}

/// Transport a supplied DWORD coordinate into cell origin plus fixed offset.
/// The wide WORD-wrap control exceeds a subcell fixed-point value's range;
/// its full coordinate remains representable with the existing u16 origin.
fn supplied_world_position(
    position: &mut crate::sim::components::Position,
    xyz: &serde_json::Value,
) {
    use crate::util::fixed_math::SimFixed;
    let x = xyz[0].as_i64().unwrap() as i32;
    let y = xyz[1].as_i64().unwrap() as i32;
    position.set_rx_for_test((x / 256).clamp(0, i32::from(u16::MAX)) as u16);
    position.set_ry_for_test((y / 256).clamp(0, i32::from(u16::MAX)) as u16);
    position.set_sub_x_for_test(SimFixed::from_num(x - i32::from(position.rx()) * 256));
    position.set_sub_y_for_test(SimFixed::from_num(y - i32::from(position.ry()) * 256));
    position.set_exact_z_leptons_for_test(Some(xyz[2].as_i64().unwrap() as i32));
}

pub(crate) fn native_deploy_fixture(row: &serde_json::Value) -> (Simulation, RuleSet, u64) {
    use crate::sim::mission::MissionId;
    use crate::util::fixed_math::SimFixed;
    let input = &row["input"];
    let before = &row["before"];
    let rules = native_deploy_rules(input);
    let mut sim = Simulation::with_seed(31);
    sim.mapgen_rng = crate::sim::rng::SimRng::new(31);
    sim.session
        .set_binary_frame_for_test(input["now"].as_i64().unwrap_or(100) as u32);
    sim.session.game_options_mut_for_test().game_speed =
        input["game_speed_index"].as_i64().unwrap_or(0) as i32;
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
            input["game_mode_nonzero"].as_bool().unwrap_or(false),
        ),
    );
    let owner = sim.interner.intern("Americans");
    let human = input["human"].as_i64().unwrap_or(0) != 0;
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, human, 0, 10,
        ));
    sim.houses.get_mut(&owner).unwrap().set_difficulty(
        crate::sim::house_state::HouseDifficulty::from_native(
            input["difficulty"].as_i64().unwrap_or(1) as i32,
        )
        .unwrap(),
        &rules.general,
        Default::default(),
        sim.session.rule_policy(),
        0,
        0,
    );
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(32, 32, |x, y| {
        crate::map::resolved_terrain::test_tiberium_cell(x, y)
    }));
    let id = spawn_infantry(
        &mut sim,
        input["type_id"].as_str().unwrap_or("E1"),
        "Americans",
        10,
        10,
    );
    sim.substrate
        .mission_assign_exact(
            id,
            MissionId::from_raw(input["mission"].as_i64().unwrap_or(5) as i32),
            input["mission_start"].as_i64().unwrap_or(0) as u32,
        )
        .unwrap();
    let (actor, health) = sim.substrate.entities.get_mut_with_health(id).unwrap();
    health.set_for_test(input["health"].as_i64().unwrap_or(100) as i32);
    actor.position.set_sub_x_for_test(SimFixed::from_num(128));
    actor.position.set_sub_y_for_test(SimFixed::from_num(128));
    actor.position.set_exact_z_leptons_for_test(Some(0));
    if input["position"].is_array() {
        supplied_world_position(&mut actor.position, &input["position"]);
    }
    actor
        .infantry
        .as_mut()
        .unwrap()
        .set_is_prone_for_test(before["prone"] != 0);
    if before["idle_timer"].is_array() {
        actor
            .infantry
            .as_mut()
            .unwrap()
            .set_idle_action_timer_for_test(crate::sim::mission::MissionTimer::armed(
                before["idle_timer"][0].as_i64().unwrap() as u32,
                before["idle_timer"][1].as_i64().unwrap() as u32,
            ));
    }
    actor.set_falling_down_for_test(input["falling"].as_i64().unwrap_or(0) != 0);
    actor
        .mission_leaf
        .set_infantry_doing_verified(before["doing"].as_i64().unwrap() as i32)
        .unwrap();
    actor
        .mission_leaf
        .set_infantry_pending_deploy(before["pending"].as_u64().unwrap() as u8);
    actor
        .mission_leaf
        .set_foot_firing_sequence(before["firing"].as_u64().unwrap_or(0) as u8);
    actor.set_infantry_deploy_crush_immunity(before["crush"].as_u64().unwrap() as u8);
    let mut loco = crate::sim::movement::locomotor::LocomotorState::from_object_type(
        rules
            .object(input["type_id"].as_str().unwrap_or("E1"))
            .unwrap(),
        0,
    );
    // Supplied raw prior bytes are independent: a retained destination need
    // not have moving34 set, and motion36 can survive a paid-head release.
    // MoveTo would invent a transition instead of transporting the fixture.
    loco.set_runtime_payload_for_test(
        crate::sim::movement::locomotion::piggyback::LocomotorRuntimePayload::Walk(
            crate::sim::movement::locomotion::piggyback::WalkRuntime::for_test(
                native_coord(&before["head"]),
                native_coord(&before["destination"]),
                before["moving"] != 0,
                before["motion"] != 0,
            ),
        ),
    );
    actor.locomotor = Some(loco);
    if before["nav"].as_i64().unwrap_or(0) != 0 {
        actor
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(11, 10)));
    }
    if before["target"].as_i64().unwrap_or(0) != 0 {
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .unwrap()
            .set_for_test(Some(TargetKind::Cell(10, 10)));
    }
    sim.substrate.entities.install_native_stage_fixture(
        id,
        crate::sim::stage::StageClass::from_native_fixture(
            before["frame"].as_i64().unwrap() as i32,
            before["changed"].as_u64().unwrap() as u8,
            crate::sim::timer::CdTimer::from_raw(
                before["stage"][0].as_i64().unwrap() as i32,
                before["stage"][1].as_i64().unwrap() as i32,
            ),
            before["stage"][2].as_i64().unwrap() as i32,
            before["stage"][3].as_i64().unwrap() as i32,
        ),
    );
    sim.substrate
        .entities
        .passive_scan_mut_for_test(id)
        .unwrap()
        .set_passive_scan_timer_for_test(crate::sim::mission::MissionTimer::armed(
            before["reload"][0].as_i64().unwrap() as u32,
            before["reload"][1].as_i64().unwrap() as u32,
        ));
    if input["archive"].is_array() {
        let post = spawn_infantry(&mut sim, "E1", "Americans", 0, 0);
        let entity = sim.substrate.entities.get_mut(post).unwrap();
        supplied_world_position(&mut entity.position, &input["archive"]);
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_archive_target(Some(TargetKind::Entity(post)));
    }
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        row["rng_before"].as_str().unwrap()
    );
    (sim, rules, id)
}

/// Compare original outputs directly. No Rust predicate or timer/RNG calculation
/// supplies an expected value; ignored native stack residue104 stays outside state.
pub(crate) fn assert_native_deploy_state(sim: &Simulation, id: u64, row: &serde_json::Value) {
    let expected = &row["after"];
    let name = row["input"].to_string();
    let actor = sim.substrate.entities.get(id).unwrap();
    let leaf = actor.mission_leaf.as_infantry().unwrap();
    assert_eq!(
        leaf.doing(),
        expected["doing"].as_i64().unwrap() as i32,
        "{name}: Doing"
    );
    assert_eq!(
        leaf.pending_deploy(),
        expected["pending"].as_u64().unwrap() as u8,
        "{name}: pending6E4"
    );
    assert_eq!(
        actor.native_crush_immunity(),
        expected["crush"].as_u64().unwrap() as u8,
        "{name}: crush2A4"
    );
    assert_eq!(
        actor.infantry.as_ref().unwrap().is_prone(),
        expected["prone"] != 0,
        "{name}: prone6DB"
    );
    let stage = sim.substrate.entities.stage(id).unwrap();
    if expected["idle_timer"].is_array() {
        let timer = actor.infantry.as_ref().unwrap().idle_action_timer();
        assert_eq!(
            serde_json::json!([timer.start_frame() as i32, timer.duration() as i32]),
            expected["idle_timer"],
            "{name}: IdleActionTimer168/170"
        );
    }
    assert_eq!(
        stage.value(),
        expected["frame"].as_i64().unwrap() as i32,
        "{name}: Stage"
    );
    let stage_json = serde_json::to_value(stage).unwrap();
    assert_eq!(
        stage_json["changed"], expected["changed"],
        "{name}: changedFC"
    );
    assert_eq!(
        serde_json::json!([
            stage.timer().start_frame(),
            stage.timer().duration(),
            stage.rate(),
            stage_json["increment"]
        ]),
        expected["stage"],
        "{name}: retained clock",
    );
    let passive_scan = sim.substrate.entities.passive_scan(id).unwrap();
    assert_eq!(
        serde_json::json!([
            passive_scan.timer().start_frame() as i32,
            passive_scan.timer().duration() as i32
        ]),
        expected["reload"],
        "{name}: passive targeting timer180/188",
    );
    let loco = actor.locomotor.as_ref().unwrap();
    assert_eq!(
        loco.walk_destination(),
        native_coord(&expected["destination"]),
        "{name}: Walk destination"
    );
    assert_eq!(
        loco.step_head(),
        native_coord(&expected["head"]),
        "{name}: retained paid head"
    );
    assert_eq!(
        loco.walk_is_moving(),
        Some(expected["moving"] != 0),
        "{name}: Walk moving34"
    );
    assert_eq!(
        loco.walk_animation_moving(),
        Some(expected["motion"] != 0),
        "{name}: Walk motion36"
    );
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        row["rng_after"].as_str().unwrap(),
        "{name}: full Scenario RNG"
    );
    if row["rng_streams_after"].is_object() {
        assert_eq!(
            sim.main_rng.native_state_hex(),
            row["rng_streams_after"]["main"].as_str().unwrap(),
            "{name}: full Main RNG"
        );
        assert_eq!(
            sim.mapgen_rng.native_state_hex(),
            row["rng_streams_after"]["mapgen"].as_str().unwrap(),
            "{name}: full MapGen RNG"
        );
    }
    if expected["mission"].is_number() {
        let actor_mission = sim.substrate.entities.mission(actor.stable_id()).unwrap();
        assert_eq!(
            actor_mission.current().raw(),
            expected["mission"].as_i64().unwrap() as i32,
            "{name}: Assign Guard"
        );
        assert_eq!(
            actor_mission.queued().raw(),
            expected["queued"].as_i64().unwrap() as i32,
            "{name}: queued mission"
        );
        assert_eq!(
            actor_mission.suspended().raw(),
            expected["suspended"].as_i64().unwrap() as i32,
            "{name}: suspended mission"
        );
        assert_eq!(
            actor_mission.handler_state(),
            expected["handler_state"].as_u64().unwrap() as u32,
            "{name}: handler state"
        );
        assert_eq!(
            actor_mission.mission_start_frame() as i32,
            expected["mission_start"].as_i64().unwrap() as i32,
            "{name}: assignment frame"
        );
        assert_eq!(
            actor.navigation.nav_com().is_some(),
            expected["nav"] != 0,
            "{name}: NavCom"
        );
        assert_eq!(
            actor.archive_target().is_some(),
            expected["archive"] != 0,
            "{name}: archive identity retained"
        );
        let target = sim.substrate.entities.attack_target_of(id);
        assert_eq!(
            target,
            (expected["target"] != 0).then_some(TargetKind::Cell(10, 10)),
            "{name}: Cell target"
        );
        assert_eq!(
            leaf.firing_sequence_latch(),
            expected["firing"].as_u64().unwrap() as u8,
            "{name}: firing68D"
        );
    }
    let native_sounds = row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|&event| event["address"] == "007509E0")
        .map(|event| event["sound"].as_u64().unwrap())
        .map(|sound| match sound {
            101 => "GIDeploy",
            102 => "GIUndeploy",
            other => panic!("unknown supplied sound {other}"),
        })
        .collect::<Vec<_>>();
    let sounds = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::EntityDeployed {
                deploy_sound_id, ..
            } => Some(sim.interner.resolve(*deploy_sound_id)),
            SimSoundEvent::EntityUndeployed {
                undeploy_sound_id, ..
            } => Some(sim.interner.resolve(*undeploy_sound_id)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sounds, native_sounds,
        "{name}: admitted native sound requests"
    );
    assert!(actor.mission_leaf.as_unit().is_none());
}

/// The current native Guard producer's ordinary stationary case, reached
/// through VERA's actual Infantry AI and mission dispatcher. Before the
/// producer is connected, Guard runs its Foot idle continuation instead.
#[test]
fn guard_auto_deploy_reaches_the_native_action_from_infantry_ai() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_deploy_action.json",
    ))
    .unwrap();
    let row = corpus
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["input"]["kind"] == "guard"
                && row["input"]["moving"] == 0
                && row["input"]["pending"] == 0
        })
        .unwrap();
    let (mut sim, rules, id) = native_deploy_fixture(row);
    sim.object_ai_visit_one(id, Some(&rules), &mut Default::default());
    let actor = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        actor.mission_leaf.as_infantry().unwrap().doing(),
        row["after"]["doing"].as_i64().unwrap() as i32,
        "Guard must reach the original automatic Deploy action",
    );
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::EntityDeployed { .. }]
    ));
    assert!(actor.mission_leaf.as_unit().is_none());
}

#[test]
#[ignore = "slow; CI runs it"]
fn walk_stop_and_pending_callback_match_original_deployment_rows() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_deploy_action.json",
    ))
    .unwrap();
    let mut compared = 0;
    for row in corpus
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| matches!(row["input"]["kind"].as_str(), Some("stop" | "callback")))
    {
        let (mut sim, rules, id) = native_deploy_fixture(row);
        let untouched = (sim.main_rng.logical_state(), sim.mapgen_rng.logical_state());
        if row["input"]["kind"] == "stop" {
            sim.walk_stop_moving(id, &rules).unwrap();
        } else {
            sim.infantry_pending_deploy_stop_callback(id, &rules)
                .unwrap();
        }
        assert_native_deploy_state(&sim, id, row);
        assert_eq!(
            (sim.main_rng.logical_state(), sim.mapgen_rng.logical_state()),
            untouched
        );
        compared += 1;
    }
    assert_eq!(compared, 196);
}

#[test]
fn deploy_completion_keeps_suffix_effects_when_next_action_refuses() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_deploy_action.json",
    ))
    .unwrap();
    let mut compared = 0;
    for row in corpus
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["kind"] == "completion")
    {
        let (mut sim, rules, id) = native_deploy_fixture(row);
        assert!(
            !sim.infantry_sequencer(id, &rules, &mut crate::sim::world::FrameEffects::default()),
            "deployment does not UnInit"
        );
        assert_native_deploy_state(&sim, id, row);
        compared += 1;
    }
    assert_eq!(compared, 64);
}

#[test]
fn passive_scan_shortening_matches_original_signed_timer_and_rng_controls() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_deploy_action.json",
    ))
    .unwrap();
    let mut compared = 0;
    for row in corpus
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["kind"] == "reload")
    {
        let (mut sim, _rules, id) = native_deploy_fixture(row);
        // Historical packet label "map_editor" supplies A8E7AC, the shared
        // nesting counter. Exercise its real owner rather than a second
        // Boolean decision passed to the timer leaf.
        if row["input"]["map_editor"].as_u64().unwrap() != 0 {
            sim.with_object_placement_scope(|sim| sim.shorten_passive_scan_timer(id));
        } else {
            sim.shorten_passive_scan_timer(id);
        }
        assert_native_deploy_state(&sim, id, row);
        compared += 1;
    }
    assert_eq!(compared, 14);
}

#[test]
fn infantry_unload_full_original_handler_matches52_supplied_controls() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_mission_unload.json",
    ))
    .unwrap();
    // The second pass plays Fix Original Gameplay Bugs, which returns 1 on
    // the deployed arm without Ares.
    for (fix, row) in [false, true]
        .into_iter()
        .flat_map(|fix| corpus.as_array().unwrap().iter().map(move |row| (fix, row)))
    {
        let (mut sim, mut rules, id) = native_deploy_fixture(row);
        rules.general.fix_original_bugs = fix;
        assert_eq!(
            sim.main_rng.native_state_hex(),
            row["rng_streams_before"]["main"].as_str().unwrap()
        );
        assert_eq!(
            sim.mapgen_rng.native_state_hex(),
            row["rng_streams_before"]["mapgen"].as_str().unwrap()
        );
        let result = sim
            .infantry_mission_unload(id, &rules, &mut crate::sim::world::FrameEffects::default())
            .unwrap();
        // Ares InfantryClass_Mi_Unload_Undeploy (1005CD20, hook 0x51F716):
        // a Deployer's deployed arm (Doing 27..30) returns 1, not 450.
        let input = &row["input"];
        let deployed_arm = input["kind"] == "unload"
            && input["deployer"].as_i64().unwrap_or(1) != 0
            && (27..=30).contains(&input["doing"].as_i64().unwrap_or(-1));
        let expected = if rules.undeploy_resumes_promptly() && deployed_arm {
            1
        } else {
            row["return_eax"].as_u64().unwrap() as u32
        };
        assert_eq!(result as u32, expected, "{}: native return", row["input"]);
        assert_native_deploy_state(&sim, id, row);
    }
    assert_eq!(corpus.as_array().unwrap().len(), 52);
}

#[test]
fn synchronized_deploy_queues_unload_before_handler_action_and_sound() {
    use crate::sim::mission::{MissionId, MissionType};

    let row: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_mission_unload.json",
    ))
    .unwrap();
    let (mut sim, rules, id) = native_deploy_fixture(&row[0]);
    let before_mission = sim.substrate.entities.mission(id).unwrap();
    let before_stage = serde_json::to_value(sim.substrate.entities.stage(id).unwrap()).unwrap();
    assert_eq!(before_mission.current().known(), Some(MissionType::Enter));
    assert!(sim.apply_command(
        "Americans",
        &Command::ToggleInfantryDeploy { entity_id: id },
        Some(&rules),
    ));
    let (actor, actor_hot) = sim.substrate.entities.get_with_hot(id).unwrap();
    let actor_mission = actor_hot.mission();
    // Event4C73B4 pushes commenceNow0 before Queue4C73B9. This fixture
    // starts on Enter; publication queues Unload without promoting it.
    assert_eq!(actor_mission.current(), before_mission.current());
    assert_eq!(actor_mission.queued().known(), Some(MissionType::Unload));
    assert_eq!(actor_mission.effective().known(), Some(MissionType::Enter));
    assert_eq!(
        actor_mission.handler_state(),
        before_mission.handler_state()
    );
    assert_eq!(
        actor_mission.mission_start_frame(),
        before_mission.mission_start_frame()
    );
    assert_eq!(
        actor_mission.dispatch_timer(),
        before_mission.dispatch_timer()
    );
    assert_eq!(actor.mission_leaf.as_infantry().unwrap().doing(), 0);
    assert_eq!(
        serde_json::to_value(sim.substrate.entities.stage(id).unwrap()).unwrap(),
        before_stage
    );
    assert!(actor.navigation.nav_com().is_none());
    let locomotor = actor.locomotor.as_ref().unwrap();
    assert!(locomotor.walk_destination().is_none());
    assert_eq!(locomotor.walk_is_moving(), Some(false));
    assert!(actor.mission_leaf.as_unit().is_none());
    assert!(sim.sound_events.is_empty());
    // InfantryAI51BF03's Ready/Commence position promotes the stopped
    // actor's queue before dispatch may visit Mission_Unload51F6E0.
    let now = sim.session.binary_frame();
    mission_host_promote(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.substrate.miners,
        &sim.interner,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        id,
        now,
        &rules,
    );
    let (actor, actor_hot) = sim.substrate.entities.get_with_hot(id).unwrap();
    assert_eq!(actor_hot.mission().current().known(), Some(MissionType::Unload));
    assert_eq!(actor_hot.mission().queued(), MissionId::NONE);
    assert_eq!(actor.mission_leaf.as_infantry().unwrap().doing(), 0);
    assert!(sim.sound_events.is_empty());
    // The supplied native-body fixture is directly inserted. Register it
    // through the existing Logic owner before exercising the master frame.
    assert!(sim.register_live_object(id));
    // Visit the production AI dispatcher after command publication/promotion.
    // The native-compared handler must be connected here, not only callable
    // by its isolated corpus test.
    sim.advance_tick(&[], Some(&rules), None, None, 66);
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .mission_leaf
            .as_infantry()
            .unwrap()
            .doing(),
        27
    );
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::EntityDeployed { .. }]
    ));
}

fn event9_toggle_fixture() -> (Simulation, RuleSet, u64) {
    use crate::sim::mission::{MissionId, MissionType};

    let text = recalc_mcv_text("0,0,0")
        .replace("[InfantryTypes]\n", "[InfantryTypes]\n0=GI\n")
        .replace(
            "[GAWEAP]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\nStrength=1000\n",
            "[GAWEAP]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\nStrength=1000\nWeaponsFactory=yes\n",
        )
        + "[GI]\nOwner=Americans\nStrength=125\nSpeed=4\nDeployer=yes\n\
           Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n";
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &IniFile::from_str(MCV_ART),
    )
    .expect("Event9 toggle fixture");
    let mut sim = deploy_sim(&rules);
    add_house(&mut sim, "Americans", true);
    let id = spawn_infantry(&mut sim, "GI", "Americans", 10, 10);
    sim.substrate
        .mission_assign_exact(id, MissionId::from_known(MissionType::Guard), 0)
        .unwrap();
    (sim, rules, id)
}

/// Event9 DEPLOY (`0x004C76D7..0x004C7818`) ignores a flat-cell projection
/// into another cell, Construction/Selling missions and a WeaponsFactory cell
/// before it queues Unload. `ToggleInfantryDeploy` shares that receiver.
#[test]
fn toggle_infantry_deploy_applies_event9_click_and_mission_gates() {
    use crate::map::resolved_terrain::ResolvedTerrainCell;
    use crate::sim::mission::{MissionId, MissionType};

    let toggle = |id| Command::ToggleInfantryDeploy { entity_id: id };

    let (mut sim, rules, id) = event9_toggle_fixture();
    assert!(sim.apply_command("Americans", &toggle(id), Some(&rules)));
    assert_eq!(
        sim.entities().mission(id).unwrap().queued().known(),
        Some(MissionType::Unload),
        "positive control"
    );

    for mission in [MissionType::Construction, MissionType::Selling] {
        let (mut sim, rules, id) = event9_toggle_fixture();
        sim.substrate
            .mission_assign_exact(id, MissionId::from_known(mission), 0)
            .unwrap();
        assert!(
            !sim.apply_command("Americans", &toggle(id), Some(&rules)),
            "{mission:?}"
        );
        assert_eq!(
            sim.entities().mission(id).unwrap().queued().known(),
            None,
            "{mission:?}"
        );
    }

    let (mut sim, rules, id) = event9_toggle_fixture();
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 10, 10, 0, &rules)
        .expect("WeaponsFactory fixture");
    assert_eq!(
        sim.substrate.occupancy.first_building_on_layer(
            10,
            10,
            crate::sim::movement::locomotor::MovementLayer::Ground
        ),
        Some(factory),
        "factory occupancy fixture"
    );
    assert!(!sim.apply_command("Americans", &toggle(id), Some(&rules)));
    assert_eq!(sim.entities().mission(id).unwrap().queued().known(), None);

    let (mut sim, rules, id) = event9_toggle_fixture();
    let terrain = crate::map::resolved_terrain::test_grid(32, 32, |rx, ry| {
        let mut cell = ResolvedTerrainCell::clear_for_test(rx, ry);
        if (rx, ry) == (11, 11) {
            cell.level = 4;
        }
        cell
    });
    sim.install_resolved_terrain_for_new_map(terrain);
    assert!(
        crate::sim::movement::ground_pose::event_hidden_flat_cell(
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
            id,
        ),
        "projection fixture"
    );
    assert!(!sim.apply_command("Americans", &toggle(id), Some(&rules)));
    assert_eq!(sim.entities().mission(id).unwrap().queued().known(), None);
}

/// The DEPLOY receiver refuses an aircraft (`0x004C777E`) and no other class.
/// CanDeploySlashUnload is the sender's test (`0x00730C74`): a plain vehicle
/// that fails it drops its destination and target and queues Unload, but only
/// in a recorded match.
#[test]
fn a_recorded_deploy_stops_a_plain_vehicle_and_refuses_an_aircraft() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::{MissionId, MissionType};

    let text = recalc_mcv_text("0,0,0").replace("[AircraftTypes]\n", "")
        + "[AircraftTypes]\n0=HELI\n[HELI]\nOwner=Americans\nStrength=100\nSpeed=10\n";
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &IniFile::from_str(MCV_ART),
    )
    .expect("DEPLOY receiver fixture");
    for (type_id, recorded, accepted) in [
        ("HARV", false, false),
        ("HARV", true, true),
        ("HELI", true, false),
    ] {
        rules.set_recording_for_test(recorded.then(|| {
            crate::rules::recording_rules::RecordingRules::new(
                crate::rules::cncnet_client::CncnetClient::V9_5_3,
            )
        }));
        let mut sim = deploy_sim(&rules);
        add_house(&mut sim, "Americans", true);
        let id = sim
            .spawn_object(type_id, "Americans", 10, 10, 0, &rules)
            .unwrap();
        let foe = sim
            .spawn_object("HARV", "Americans", 14, 10, 0, &rules)
            .unwrap();
        sim.substrate
            .mission_assign_exact(id, MissionId::from_known(MissionType::Guard), 0)
            .unwrap();
        let destination = NavTargetRef::cell(16, 10);
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(destination));
        assert!(crate::sim::combat::install_entity_attack_target_for_test(
            &mut sim.substrate.entities,
            id,
            foe,
        ));
        assert!(
            !sim.can_deploy_slash_unload(id, &rules),
            "{type_id}: the deploy key does not send for it"
        );

        let order = Command::DeployMcv { entity_id: id };
        assert_eq!(
            sim.apply_command("Americans", &order, Some(&rules)),
            accepted,
            "{type_id}"
        );
        assert_eq!(
            sim.entities().get(id).unwrap().navigation.nav_com(),
            (!accepted).then_some(destination),
            "{type_id}"
        );
        assert_eq!(
            sim.substrate.entities.attack_target_of(id),
            (!accepted).then_some(TargetKind::Entity(foe)),
            "{type_id}"
        );
        assert_eq!(
            sim.entities().mission(id).unwrap().queued().known(),
            accepted.then_some(MissionType::Unload),
            "{type_id}"
        );
    }
}
