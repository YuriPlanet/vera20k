//! Native519948 interior controls, through the production PerCell prefix.
//! The cached physical cell/object lists and mission state are supplied. This
//! does not execute Walk/PerCell2 entry, attached Tags or the repair suffix.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::occupancy::CellListInsertion;
use crate::sim::world::sim_construction::resolve_type_handles;
use serde_json::Value;

const INFANTRY: u64 = 70;
const HUT: u64 = 71;
const OTHER: u64 = 72;

fn identity(value: &Value) -> Option<u64> {
    match value.as_str() {
        Some("hut") => Some(HUT),
        Some("other") => Some(OTHER),
        None if value.is_null() => None,
        _ => panic!("unknown native object identity: {value}"),
    }
}

fn fixture(input: &Value, other_flags: &str) -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[InfantryTypes]\n0=ENGINEER\n[VehicleTypes]\n0=TRUCK\n\
         [BuildingTypes]\n0=CABHUT\n1=OTHER\n\
         [ENGINEER]\nEngineer=yes\nStrength=75\nSpeed=4\n\
         [TRUCK]\nStrength=100\nSpeed=4\n\
         [CABHUT]\nBridgeRepairHut=yes\nFoundation=1x1\nStrength=100\n\
         [OTHER]\nFoundation=1x1\nStrength=100\n{other_flags}\n"
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    for (id, name, owner, category) in [
        (INFANTRY, "ENGINEER", "Americans", EntityCategory::Infantry),
        (HUT, "CABHUT", "Neutral", EntityCategory::Structure),
        (OTHER, "OTHER", "Neutral", EntityCategory::Structure),
    ] {
        let mut entity = GameEntity::test_default(id, name, owner, 10, 10);
        entity.set_owner_for_test(sim.intern(owner));
        entity.set_type_ref_for_test(sim.intern(name));
        entity.set_category_for_test(category);
        sim.substrate.entities.insert(entity);
    }
    let (infantry, mission) = sim
        .substrate
        .entities
        .get_mut_with_mission(INFANTRY)
        .unwrap();
    mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(input["current"].as_i64().unwrap() as i32),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(input["queued"].as_i64().unwrap() as i32),
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    infantry
        .navigation
        .set_nav_com_for_test(identity(&input["nav_com"]).map(NavTargetRef::object));
    sim.substrate
        .entities
        .attack_target_mut_for_test(INFANTRY)
        .unwrap()
        .set_for_test(identity(&input["attack_target"]).map(|id| TargetKind::Entity(id)));
    let ground = input["ground_list"]
        .as_array()
        .map(|members| {
            members
                .iter()
                .map(|value| identity(value).unwrap())
                .collect()
        })
        .unwrap_or_else(|| vec![HUT]);
    for id in ground {
        sim.substrate.occupancy.add(
            10,
            10,
            id,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
    }
    if let Some(id) = identity(&input["upper_head"]) {
        sim.substrate.occupancy.add(
            10,
            10,
            id,
            MovementLayer::Bridge,
            None,
            CellListInsertion::AppendBuilding,
        );
    }
    (sim, rules)
}

#[test]
fn ordinary_per_cell_prefix_matches_original_effective_mission_and_ground_target() {
    let rows: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/engineer_repair_admission.json",
    ))
    .unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 22);
    let mut compared = 0;
    let mut inactive_controls = Vec::new();
    for row in rows.as_array().unwrap() {
        let input = &row["input"];
        let output = &row["output"];
        if input["object_iteration_enabled"] == false {
            // A8E9A0=false is retained native evidence, not represented by
            // current Simulation/OccupancyGrid. MainTick55D360..55D371 gates
            // active-frame entry on this flag; teardown queries remain a
            // separate lifecycle boundary. Never manufacture state to pass it.
            inactive_controls.push(input["name"].as_str().unwrap());
            continue;
        }
        let (sim, rules) = fixture(input, "");
        let (infantry, infantry_hot) = sim.substrate.entities.get_with_hot(INFANTRY).unwrap();
        let mission_before = infantry_hot.mission();
        let rng_before = (
            sim.scenario_rng.logical_state(),
            sim.main_rng.logical_state(),
            sim.mapgen_rng.logical_state(),
        );
        let actual = infantry_per_cell_building_admission(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            infantry,
            &rules,
        );
        let expected = match output["outcome"].as_str().unwrap() {
            "mission_not_admitted" => InfantryPerCellBuildingAdmission::MissionNotAdmitted,
            "no_matching_first_ground_building" => {
                InfantryPerCellBuildingAdmission::NoMatchingGroundBuilding
            }
            "admitted_to_engineer_type_gate" => InfantryPerCellBuildingAdmission::GroundBuilding(
                identity(&output["retained_building"]).unwrap(),
            ),
            other => panic!("unexpected native boundary {other}"),
        };
        assert_eq!(actual, expected, "{input}");
        assert_eq!(
            sim.substrate.entities.mission(INFANTRY).unwrap(),
            mission_before,
            "{input}"
        );
        assert_eq!(
            (
                sim.scenario_rng.logical_state(),
                sim.main_rng.logical_state(),
                sim.mapgen_rng.logical_state()
            ),
            rng_before,
            "{input}"
        );
        compared += 1;
    }
    assert_eq!(compared, 21);
    assert_eq!(inactive_controls, ["object_iteration_disabled"]);
}

#[test]
fn one_cell_undeploy_navcom_stays_at_the_separate_conversion_boundary() {
    let input = serde_json::json!({
        "current": 8, "queued": -1, "nav_com": "other", "attack_target": "hut"
    });
    let (mut sim, rules) = fixture(&input, "UndeploysInto=TRUCK");
    assert!(rules.object("OTHER").unwrap().is_1x1_with_undeploy());
    // +14 bit1 is Techno RTTI. Cell marking must not bypass Building+80.
    sim.substrate
        .entities
        .status_mut_for_test(OTHER)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(false);
    assert_eq!(
        infantry_per_cell_building_admission(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.substrate.entities.get(INFANTRY).unwrap(),
            &rules
        ),
        InfantryPerCellBuildingAdmission::UndeployBuilding
    );
    assert!(
        !sim.infantry_per_cell_building_entry(
            INFANTRY,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        )
        .unwrap()
        .bridge_state_changed
    );
    assert!(sim.substrate.entities.contains(INFANTRY));
    assert!(sim.sound_events.is_empty());
    assert_eq!(
        sim.substrate
            .entities
            .get(INFANTRY)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::object(OTHER))
    );
}
