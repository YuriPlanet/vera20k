//! Replay of `tools/spatial_oracle/building_sale.json`'s `crew`, `refund` and
//! `ai_sale` rows against the sale's Rust owners: Sell's stage 1
//! (`production::sell_stage_one`: the survivor count, the absorbed
//! passengers, the garrison and the crew in `sim::crew_survival`, then the
//! sounds), the sale's credit (`production::type_refund`, `full`
//! clear) and the computer's low-credit sale
//! (`production::update_repair_and_power`).
//! The `route` rows are replayed by `sim::building_construction` against the
//! visit model, and here through the frame.
//!
//! The crew rows run on the slave_manager scene (`slave_manager_oracle_tests`:
//! the harvest_field world with a 2x2 YAREFN at NW (12, 12)) with the row's
//! type keys, the owner's side and the captured byte. The oracle's absorbed
//! passengers are prepared objects that drew nothing, so the Scenario RNG is
//! seeded after the Rust ones are constructed. The oracle's type does not
//! undeploy, so the scene's YAREFN loses `UndeploysInto=`. Each Scatter's
//! setter and first Walk Process run natively in the oracle (its heads and raw
//! spot bits steer the next crewman's placement and search); the oracle
//! answers only `Find_Path` with the one-step route to the neighbouring cell.
//!
//! Compared per crew row: the survivor count; each crewman's and passenger's
//! type, coordinate, NavCom and queued mission, in construction order (a
//! crewman whose cell had no free spot is deleted and leaves nothing); the
//! sounds at the building's Location; Sell's stage and `+0x6DD`; the Scenario
//! RNG cursors.
//!
//! Not compared: the OVER_OUT broadcast and Select, which the oracle answers
//! (VERA's selection does not lapse at a sale); the current mission, which
//! the oracle's answered FootClass::Unlimbo (`0x004D7170`) leaves unwritten
//! (TechnoClass::Unlimbo's Guard, `0x006F6E2A`, is the Unlimbo owner's); the
//! rows in `SKIPPED`.

use super::refinery_dock_oracle_tests::scene;
use super::slave_manager_oracle_tests::{SlaveScene, row_scene_edited};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::crew_survival::building_survivor_count;
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::production;
use crate::sim::rng::SimRng;
use crate::sim::trigger_runtime::attach_object_trigger_tag;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::object_has_trigger_tag;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use serde_json::{Value, json};

/// Rows whose inputs a live sale cannot reach or VERA cannot express.
const SKIPPED: &[&str] = &[
    // NoSurvivor (`+0x6E0`) is written only by DestructionEffects: a
    // building on sale is alive.
    "c_no_survivor",
    "c_absorbed_no_survivor",
    // A country without `Side=` (HouseType `+0xBC == -1`): `side_index`
    // cannot express it (`crew_survival`'s residual; no stock country).
    "c_sideless_country",
];

/// The oracle's sound indices: `[AudioVisual] SellSound=` and the row's
/// `PackupSound=`.
const SOUNDS: [(i64, &str); 2] = [(41, "OracleSellSound"), (9, "OraclePackupSound")];

const WALK: &str = "{4A582744-9839-11D1-B709-00A024DDAFD1}";

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/building_sale.json")
}

fn skipped(row: &Value) -> bool {
    SKIPPED.contains(&row["input"]["name"].as_str().unwrap())
}

/// The oracle's crew types (Strength 125, Walk, MovementZone Infantry;
/// ENGINEER's `Engineer=`), the `[General]` crews, divisors and
/// RefundPercent, `SellSound=`, and the row's YAREFN keys: Cost, Crewed,
/// Factory (a yard's `+0xEB8`), PackupSound, InfantryAbsorb, Foundation and
/// a weapon for IsArmed.
fn edit_rules(input: &Value, text: &mut String, art: &mut IniFile) {
    *text = text.replacen(
        "0=SLAV\n",
        "0=SLAV\n1=E1\n2=E2\n3=INIT\n4=CTECH\n5=ENGINEER\n",
        1,
    );
    *text = text.replacen(
        "[General]\n",
        "[General]\nAlliedCrew=E1\nSovietCrew=E2\nThirdCrew=INIT\nTechnician=CTECH\n\
         Engineer=ENGINEER\nAlliedSurvivorDivisor=500\nSovietSurvivorDivisor=250\n\
         ThirdSurvivorDivisor=750\nRefundPercent=50%\n",
        1,
    );
    *text = text.replacen("UndeploysInto=SMIN\n", "", 1);
    let mut keys = format!(
        "Cost={}\nCrewed={}\n",
        input["cost"],
        if input["crewed"] == false {
            "no"
        } else {
            "yes"
        }
    );
    if input["yard"] == true {
        keys.push_str("Factory=BuildingType\n");
    }
    if input["packup_sound"].is_number() {
        keys.push_str(&format!("PackupSound={}\n", SOUNDS[1].1));
    }
    if input["passengers"].is_array() {
        keys.push_str("InfantryAbsorb=yes\n");
    }
    if input["foundation"] == 9 {
        art.merge(&IniFile::from_str("[YAREFN]\nFoundation=3x3Refinery\n"));
    }
    if input["armed"] == true {
        keys.push_str("Primary=OracleGun\n");
    }
    *text = text.replacen("[YAREFN]\n", &format!("[YAREFN]\n{keys}"), 1);
    for name in ["E1", "E2", "INIT", "CTECH", "ENGINEER"] {
        text.push_str(&format!(
            "[{name}]\nStrength=125\nSpeed=4\nMovementZone=Infantry\nLocomotor={WALK}\n{}",
            if name == "ENGINEER" {
                "Engineer=yes\n"
            } else {
                ""
            }
        ));
    }
    *text = text.replacen(
        "[AudioVisual]\n",
        &format!("[AudioVisual]\nSellSound={}\n", SOUNDS[0].1),
        1,
    );
    text.push_str("[OracleGun]\nDamage=10\nROF=10\nRange=5\nWarhead=KILLWH\n");
}

/// The row's scene: its seed, owner and type keys, the building on Sell's
/// stage 1 (Selling current, `+0xBC` = 1), its passengers loaded, and the
/// Scenario RNG seeded last. Returns the passengers in list order.
fn crew_scene(input: &Value) -> (SlaveScene, Vec<u64>) {
    let seed = input["seed"].as_u64().unwrap_or(1);
    let scene_input = json!({
        "name": input["name"],
        "manager_state": 0,
        "nodes": [],
        "ore": [],
        "seed": seed,
        "human": input["human"].as_bool().unwrap_or(true),
    });
    let mut s = row_scene_edited(&scene_input, |text, art| edit_rules(input, text, art));
    let refinery = s.refinery;
    let rules = &s.scene.rules;
    let sim = &mut s.scene.sim;
    let owner = sim.substrate.entities.get(refinery).unwrap().owner();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_side_index_for_test(input["side"].as_i64().unwrap() as i32);
    sim.substrate
        .entities
        .set_selected_for_test(refinery, input["selected"] == true);
    {
        let building = sim.substrate.entities.get_mut(refinery).unwrap();
        building
            .building
            .has_been_captured
            .set_for_test(input["captured"] == true);
    }
    let mut passengers = Vec::new();
    if let Some(names) = input["passengers"].as_array() {
        sim.substrate.entities.set_passenger_role_for_test(
            refinery,
            PassengerRole::transport(PassengerCargo::new(5, 0.0)),
        );
        for name in names {
            let id = sim
                .construct_object_limbo_at_height(
                    name.as_str().unwrap(),
                    "Americans",
                    10,
                    10,
                    0,
                    0,
                    rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("absorbed infantry");
            sim.substrate.entities.set_passenger_role_for_test(
                id,
                PassengerRole::inside_for_test(refinery, false),
            );
            passengers.push(id);
        }
        // AddPassenger prepends: the list's head is the first passenger.
        for &id in passengers.iter().rev() {
            sim.substrate
                .entities
                .passenger_role_mut_for_test(refinery)
                .unwrap()
                .cargo_mut()
                .unwrap()
                .board_forced_chain(&[(id, 1.0)]);
        }
    }
    production::begin_selling(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        rules,
        refinery,
        crate::sim::building_construction::BuildingDown::commenced(0, false),
    );
    let (building, mut hot) = sim
        .substrate
        .entities
        .hot_slot_mut_for_test(refinery)
        .unwrap();
    assert!(building.building_down(hot.mission()), "the sale commenced");
    hot.mission_mut().set_handler_state(1);
    sim.scenario_rng = SimRng::new(seed);
    sim.sound_events.clear_for_test();
    (s, passengers)
}

fn compare_infantry(s: &SlaveScene, id: u64, expected: &Value, context: &str) {
    let sim = &s.scene.sim;
    let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
    let status = hot.status();
    assert_eq!(
        sim.interner.resolve(entity.type_ref()),
        expected["type"].as_str().unwrap(),
        "{context}: type"
    );
    assert_eq!(
        sim.interner.resolve(entity.owner()) == "Americans",
        expected["owner"].as_bool().unwrap(),
        "{context}: owner"
    );
    assert_eq!(
        u64::from(status.in_limbo()),
        expected["limbo"].as_u64().unwrap(),
        "{context}: limbo"
    );
    let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    assert_eq!(
        json!([coord.x, coord.y, coord.z]),
        expected["coord"],
        "{context}: coordinate"
    );
    let nav = match entity.navigation.nav_com() {
        Some(NavTargetRef::Cell { rx, ry }) => json!([rx, ry]),
        None => Value::Null,
        Some(other) => panic!("{context}: NavCom {other:?}"),
    };
    assert_eq!(nav, expected["nav"], "{context}: NavCom");
    assert_eq!(
        hot.mission().queued().raw() as i64,
        expected["queued"].as_i64().unwrap(),
        "{context}: queued"
    );
}

/// Sell's stage 1 (`0x0044A2EE..0x0044A8DE`) on each row's building.
#[test]
#[ignore = "slow; CI runs it"]
fn sale_stage_one_matches_the_original_survivors_and_sounds() {
    // Stock oracle; Ares replaces Building and Techno GetCrew (44EB10, 707D20).
    if crate::rules::ares_switch::ares_way() {
        return;
    }
    let corpus = corpus();
    let rows: Vec<&Value> = corpus["crew"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| !skipped(row))
        .collect();
    for row in &rows {
        replay_crew_row(row);
    }
    assert_eq!(rows.len(), 23);
}

fn replay_crew_row(row: &Value) {
    let input = &row["input"];
    let context = input["name"].as_str().unwrap();
    let (mut s, passengers) = crew_scene(input);
    let refinery = s.refinery;
    let rules = &s.scene.rules;
    let sim = &mut s.scene.sim;
    assert_eq!(
        i64::from(building_survivor_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            rules,
            refinery
        )),
        row["survivors"].as_i64().unwrap(),
        "{context}: How_Many_Survivors"
    );
    let before = sim.substrate.entities.keys_sorted();
    production::sell_stage_one(
        sim,
        rules,
        Some(super::harvest_field_oracle_tests::registry()),
        refinery,
        &mut crate::sim::world::FrameEffects::default(),
    );

    // The crew in construction order; a deleted crewman left nothing.
    let crew: Vec<u64> = sim
        .substrate
        .entities
        .keys_sorted()
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect();
    let expected = &row["infantry"];
    let placed: Vec<&str> = expected
        .as_object()
        .unwrap()
        .iter()
        .filter(|(name, state)| name.starts_with("crew") && state["limbo"] == 0)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(crew.len(), placed.len(), "{context}: crew on the map");
    for (id, name) in crew.iter().zip(&placed) {
        compare_infantry(&s, *id, &expected[*name], &format!("{context} {name}"));
    }
    for (index, id) in passengers.iter().enumerate() {
        let name = format!("passenger{index}");
        compare_infantry(&s, *id, &expected[&name], &format!("{context} {name}"));
    }

    let sim = &s.scene.sim;
    let owner = sim.interner.get("Americans").unwrap();
    let played: Vec<Value> = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::VocAt {
                sound_id,
                audible_to,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => {
                let index = SOUNDS
                    .iter()
                    .find(|(_, name)| *name == sound_id.name_in(&rules))
                    .map(|(index, _)| *index)?;
                assert_eq!(*audible_to, Some([owner, owner]), "{context}: the owner's");
                Some(json!([
                    index,
                    [
                        i32::from(*rx) * 256 + sub_x.to_num::<i32>(),
                        i32::from(*ry) * 256 + sub_y.to_num::<i32>(),
                        world_z_leptons
                    ]
                ]))
            }
            _ => None,
        })
        .collect();
    // IsHumanPlayer (the app's gate) admits the owner's player only.
    if input["player"] != false {
        let native: Vec<Value> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event[0] == "play_at")
            .map(|event| json!([event[1], event[2]]))
            .collect();
        assert_eq!(played, native, "{context}: sounds");
    }

    let (building, building_hot) = sim.substrate.entities.get_with_hot(refinery).unwrap();
    assert_eq!(
        i64::from(building_hot.mission().handler_state()),
        row["building"]["status"].as_i64().unwrap(),
        "{context}: Sell's stage"
    );
    assert_eq!(
        u64::from(building.building_ready_latch()),
        row["building"]["done"].as_u64().unwrap(),
        "{context}: +0x6DD"
    );
    assert_eq!(
        sim.substrate
            .entities
            .passenger_role(refinery)
            .cargo()
            .map_or(0, |cargo| i64::from(cargo.count())),
        row["building"]["passengers"].as_i64().unwrap(),
        "{context}: passengers left"
    );
    let view = sim.scenario_rng.logical_view();
    assert_eq!(
        json!([view.index_a, view.index_b]),
        row["random_indices"]["after"],
        "{context}: Scenario RNG cursors"
    );
}

/// The sale's credit (`TechnoClass vt+0x2BC` = `0x0070ADA0` ->
/// `TechnoTypeClass::GetRefund 0x00711F60`, `full` clear) over cost, owner
/// and game mode.
#[test]
fn sale_refund_matches_the_original() {
    let corpus = corpus();
    let mut compared = 0;
    for row in corpus["refund"].as_array().unwrap() {
        let input = &row["input"];
        let context = input["name"].as_str().unwrap();
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nRefundPercent=50%\n[BuildingTypes]\n0=YAREFN\n\
             [YAREFN]\nCost={}\nStrength=2000\n",
            input["cost"]
        )))
        .unwrap();
        let owner = crate::sim::intern::test_intern("Americans");
        let mut house = HouseState::new(owner, 0, None, true, 0, 10);
        house.set_is_human_for_test(input["human"].as_bool().unwrap());
        house.set_player_control_for_test(input["player_control"] == true);
        let policy = crate::sim::scenario_session::ScenarioGameMode::from_game_mode(
            input["game_mode"].as_i64().unwrap() as i32,
        )
        .stock_rule_policy(None);
        assert_eq!(
            i64::from(production::type_refund(
                &rules,
                rules.object("YAREFN").unwrap(),
                &house,
                &crate::rules::ruleset::HouseCostFactors {
                    country: [crate::util::native_x87::NativeF32Bits::ONE; 5],
                    factory_plant: [crate::util::native_x87::NativeF32Bits::ONE; 5],
                    restricted_factory_plant: crate::util::native_x87::NativeF32Bits::ONE,
                },
                policy,
                false,
            )),
            row["refund"].as_i64().unwrap(),
            "{context}"
        );
        compared += 1;
    }
    assert_eq!(compared, 34);
}

/// The `route` rows through the frame (`advance_tick`), on the refinery dock
/// scene's second refinery (a Guard miner, no contacts): the order, made
/// between frames, stands for the next frame's event (the row's frame 0);
/// from the frame after, the building's LogicVector visit
/// (`Simulation::visit_building_down`) runs Sell: its stage and `+0x6DD`
/// after each frame, and the frame whose stage-2 visit finds `+0x6DD`
/// announces the sale (`StructureSold`; the scene's type costs nothing, so
/// the refund is the `refund` rows') and removes the building; a repeated
/// order is made before its frame. The
/// tethered row and Sell_Back's refusal are replayed against the visit model
/// and `production::sell_back`'s tests only.
#[test]
fn sales_through_the_frame_visit_on_the_original_frames() {
    let overlay = crate::sim::tiberium::test_support::overlay_registry();
    let mut compared = 0;
    for row in corpus()["route"].as_array().unwrap() {
        let input = &row["input"];
        if input["buildup"] == false || input["tether_until"].is_number() {
            continue;
        }
        let name = input["name"].as_str().unwrap();
        let control: Vec<i32> = input["control"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_i64().unwrap() as i32)
            .collect();
        let mut s = scene(&json!({ "mission": "guard" }));
        let building = s.other;
        s.rules
            .set_buildup_control_for_test("GAREFN", [control[0], control[1], control[2]]);
        let sold = |s: &super::refinery_dock_oracle_tests::Scene| {
            s.sim
                .sound_events
                .iter()
                .filter(|event| matches!(event, SimSoundEvent::StructureSold { .. }))
                .count()
        };
        let sale_order = crate::sim::command::CommandEnvelope::new(
            s.sim.substrate.entities.get(building).unwrap().owner(),
            s.sim.session.tick() + 1,
            crate::sim::command::Command::SellBuilding {
                entity_id: building,
            },
        );
        let mut completed = false;
        for (index, frame) in std::iter::once(&row["order"])
            .chain(row["frames"].as_array().unwrap())
            .enumerate()
        {
            let now = frame["frame"].as_i64().unwrap_or(0);
            let context = format!("{name} frame {now}");
            if input["sell_again_at"].as_i64() == Some(now) {
                assert!(production::sell_back(
                    &mut s.sim,
                    &s.rules,
                    building,
                    production::SellOrder::Player,
                    Some(overlay),
                    &mut crate::sim::world::FrameEffects::default()
                ));
            }
            let grid = path_grid_snapshot(&s.sim.map.path_grid);
            let commands = if index == 0 {
                std::slice::from_ref(&sale_order)
            } else {
                &[]
            };
            let tick =
                s.sim
                    .advance_tick(commands, Some(&s.rules), grid.as_deref(), Some(overlay), 67);
            if index == 0 {
                assert_eq!(
                    tick.executed_commands, 1,
                    "{context}: native SELL event tail"
                );
            }
            if frame["converts"] == true {
                assert!(
                    s.sim.substrate.entities.get(building).is_none(),
                    "{context}: sold"
                );
                assert_eq!(sold(&s), 1, "{context}: announced");
                completed = true;
                break;
            }
            let (entity, entity_hot) = s
                .sim
                .substrate
                .entities
                .get_with_hot(building)
                .expect(&context);
            assert_eq!(
                i64::from(entity_hot.mission().handler_state()),
                frame["status"].as_i64().unwrap(),
                "{context}: Sell stage"
            );
            assert_eq!(
                u64::from(entity.building_ready_latch()),
                frame["done"].as_u64().unwrap_or(0),
                "{context}: +0x6DD"
            );
            assert_eq!(sold(&s), 0, "{context}: not yet sold");
        }
        assert!(completed, "{name}: the row completes");
        compared += 1;
    }
    assert_eq!(compared, 8);
}

/// The computer's low-credit sale (`production::update_repair_and_power`,
/// whose sale arm runs before its repair step) against the `ai_sale` rows,
/// for one building of a computer house: the Scenario RNG cursors before and
/// after (the row's draws) and whether the building took Sell_Back's
/// computer order. A row that stopped at the computer's auto-repair start
/// (`0x004506B2`) takes no sale in either; the building is not AI-repairable,
/// so that start draws nothing (`building_repair_oracle_tests` replays it).
/// The row supplies the native current and queued missions directly; no
/// separate buildup flag substitutes for the Construction selector.
#[test]
fn the_computers_low_credit_sale_matches_the_original_admission() {
    let mission = |name: &Value| match name.as_str().unwrap_or("none") {
        "guard" => MissionId::from_known(MissionType::Guard),
        "selling" => MissionId::from_known(MissionType::Selling),
        "construction" => MissionId::from_known(MissionType::Construction),
        "none" => MissionId::NONE,
        other => panic!("mission {other}"),
    };
    let mut compared = 0;
    for row in corpus()["ai_sale"].as_array().unwrap() {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let int = |key: &str| input[key].as_i64().unwrap() as i32;
        let flag = |key: &str| if input[key] == true { "yes" } else { "no" };
        let mut text = format!(
            "[General]\nFixtureOnly=1\n[AI]\nCreditReserve={}\n\
             [IQ]\nRepairSell={}\nSellBack={}\n[AudioVisual]\nConditionRed=25%\n\
             [InfantryTypes]\n[VehicleTypes]\n0=AMCV\n[AircraftTypes]\n\
             [BuildingTypes]\n0=YAREFN\n[AMCV]\nStrength=1000\n\
             [YAREFN]\nStrength={}\nClickRepairable={}\nRepairable={}\n",
            int("credit_reserve"),
            int("repair_sell"),
            int("sell_back"),
            int("strength"),
            flag("click_repairable"),
            flag("repairable"),
        );
        if input["undeploys"] == true {
            text.push_str("UndeploysInto=AMCV\n");
        }
        if input["yard"] == true {
            text.push_str("Factory=BuildingType\n");
        }
        let art = IniFile::from_str(&format!(
            "[YAREFN]\nFoundation={}\n",
            if int("foundation") == 0 { "1x1" } else { "2x2" },
        ));
        let mut rules =
            RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&text), &art).unwrap();
        rules.set_buildup_control_for_test("YAREFN", [0, 25, 2]);
        let mut sim = crate::sim::world::Simulation::new();
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                int("game_mode") != 0,
            ),
        );
        let owner = sim.interner.intern("AI");
        let mut house = HouseState::new(owner, 0, None, false, int("balance"), int("tech_level"));
        house.set_current_iq_for_test(int("current_iq"));
        house.set_authored_iq_for_test(int("authored_iq"));
        sim.houses.register(house);
        let kind = sim.interner.intern("YAREFN");
        let (mut building, mut hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            12,
            12,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(int("health")),
            kind,
            crate::map::entities::EntityCategory::Structure,
            0,
            5,
            false,
        );
        building
            .seldom
            .ai_sell_repair
            .set_was_attacked_by_enemy_for_test(input["attacked"] == true);
        building
            .seldom
            .ai_sell_repair
            .set_ai_sellable_for_test(input["ai_sellable"] == true);
        let install_up = input["mission"] == "construction" || input["queued"] == "construction";
        hot.mission_mut_for_test()
            .apply_test_fixture(MissionTestFixture {
                current: mission(&input["mission"]),
                suspended: MissionId::NONE,
                queued: mission(&input["queued"]),
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        let selling_before = hot.mission().effective().known() == Some(MissionType::Selling);
        sim.substrate.entities.insert_pair((building, hot));
        {
            let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
            status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
            status.set_in_playfield_for_test(true);
        }
        if install_up {
            let now = sim.session.binary_frame() as i32;
            sim.substrate.entities.install_building_up_for_test(
                1,
                crate::sim::components::BuildingUp::completing_in_ticks(2, now),
                now,
            );
        }
        sim.add_entity_occupancy(1);
        if input["tag"] == true {
            // The native row supplies nonnull Object+34. Construct its
            // attachment through the existing map/Tag owner, including a
            // disabled Trigger:4507D7 tests only the raw pointer presence.
            let map = crate::map::map_file::MapFile::from_bytes(
                b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
                  [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
                  [Basic]\nNewINIFormat=4\n\
                  [Triggers]\nSALE_KEEP=AI,<none>,keep,1,1,1,1,0\n\
                  [Tags]\nSALE_KEEP_TAG=2,keep,SALE_KEEP\n\
                  [Events]\nSALE_KEEP=1,0,0,0\n\
                  [Actions]\nSALE_KEEP=1,0,0,0,0,0,0,0,A\n",
            )
            .unwrap();
            initialize_trigger_definitions(
                &sim.session,
                &mut sim.trigger_runtime,
                &map,
                &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
                None,
                None,
                None,
            );
            attach_object_trigger_tag(
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.trigger_runtime,
                1,
                Some("SALE_KEEP_TAG"),
            );
            assert!(
                object_has_trigger_tag(&sim.trigger_runtime, 1),
                "{name}: actual attachment"
            );
        }
        sim.scenario_rng = SimRng::new(input["seed"].as_u64().unwrap_or(1));
        let cursors = |sim: &crate::sim::world::Simulation| {
            let view = sim.scenario_rng.logical_view();
            json!([view.index_a, view.index_b])
        };
        assert_eq!(
            cursors(&sim),
            row["random_indices"]["before"],
            "{name}: seeded"
        );
        sim.update_repair_and_power(
            &rules,
            1,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            cursors(&sim),
            row["random_indices"]["after"],
            "{name}: draws"
        );
        let selling = sim
            .substrate
            .entities
            .mission(1)
            .unwrap()
            .effective()
            .known()
            == Some(MissionType::Selling);
        assert_eq!(
            selling && !selling_before,
            row["sell_back"] == json!([1]),
            "{name}: Sell_Back(1)"
        );
        compared += 1;
    }
    assert_eq!(compared, 26);
}
