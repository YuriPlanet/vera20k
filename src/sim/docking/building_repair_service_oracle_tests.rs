//! Original repair-depot executable comparisons.
//!
//! Corpus: tools/spatial_oracle/building_repair.depot_service.{json,md}.
//! The selected retail strings pass through the production Rules/ART reader.
//! Unit737430→Foot4D8FB0→Techno6F4AB0 radio1C and Building MissionAI5B3060
//! →Guard4496B0/Repair44B780 are replayed through their canonical owners.
//! Coordinates, contacts and the stopped Drive are declared scene inputs;
//! these tests do not prove naturally occurring Guard arrival or animation.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::pathfinding::PathGrid;
use crate::sim::radio::{self, RadioMessage, RadioPayload};
use crate::sim::rng::SimRng;
use crate::sim::stage::StageClass;
use crate::sim::timer::CdTimer;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::{ObjectAiCtx, Simulation};
use crate::util::fixed_math::SimFixed;

#[path = "building_repair_waiter_oracle_tests.rs"]
mod waiter_oracle_tests;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/building_repair.depot_service.json")
}

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn little_double(text: &str) -> u64 {
    assert_eq!(text.len(), 16);
    u64::from_le_bytes(std::array::from_fn(|n| {
        u8::from_str_radix(&text[n * 2..n * 2 + 2], 16).unwrap()
    }))
}

fn sections_text(sections: &Value) -> String {
    let mut text = String::new();
    for (section, keys) in sections.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, raw) in keys.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", raw.as_str().unwrap()));
        }
    }
    text
}

const REGISTRIES: &str = "[VehicleTypes]\n0=MTNK\n1=HTNK\n\
    [BuildingTypes]\n0=GADEPT\n1=NADEPT\n";

fn stock_rules(golden: &Value, case: &Value) -> RuleSet {
    let layers = golden["inputs"]["layers"].as_array().unwrap();
    // The native controls supply already-admitted actors on clear ground.
    // Their selected-key packet excludes LandType reads; this synthetic
    // construction prior does not certify retail map/Unlimbo admission.
    let mut stack = RulesLayerStack::new(crate::sim::arena_fixture::clear_ground_ini(&format!(
        "{REGISTRIES}{}\n",
        sections_text(&layers[0]["selected"]),
    )));
    for layer in &layers[1..] {
        if layer["absent"] == true {
            continue;
        }
        let kind = match layer["file"].as_str().unwrap() {
            "LANGRULE.INI" => RulesLayerKind::LangRule,
            "MPBattleMD.ini" => RulesLayerKind::GameMode,
            "XMP03T4.MAP" => RulesLayerKind::Scenario,
            other => panic!("unknown physical layer {other}"),
        };
        stack.push(kind, IniFile::from_str(&sections_text(&layer["selected"])));
    }
    let mut control = String::from("[General]\n");
    if let Some(step) = case["step"].as_i64() {
        control.push_str(&format!("RepairStep={step}\n"));
    }
    if let Some(bits) = case["percent_bits"].as_str() {
        // The executable controls supply only these exactly representable
        // native parser inputs. A decimal .15 would take a different %f path.
        let raw = match little_double(bits) {
            0x3fd0_0000_0000_0000 => "25%",
            0x3fc3_3333_3333_3333 => "15%",
            0xbfc3_3333_3333_3333 => "-15%",
            0 => "0",
            other => panic!("unrepresented percentage bits {other:016x}"),
        };
        control.push_str(&format!("RepairPercent={raw}\n"));
    }
    let unit = case["unit"].as_str().unwrap_or("HTNK");
    let building = case["building"].as_str().unwrap_or("NADEPT");
    // The native scene supplies Drive4AF540 independently of the selected
    // retail keys. Put that prerequisite in this reached unit section:
    // repeated sections in one physical INI use the first section only.
    // The production Foot constructor also installs Drive at Speed=0.
    control.push_str(&format!(
        "[{unit}]\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n"
    ));
    for (field, key) in [("cost", "Cost"), ("strength", "Strength")] {
        if let Some(value) = case[field].as_i64() {
            control.push_str(&format!("{key}={value}\n"));
        }
    }
    if let Some(value) = case["manual_reload"].as_bool() {
        control.push_str(&format!(
            "ManualReload={}\n",
            if value { "yes" } else { "no" }
        ));
    }
    control.push_str(&format!("[{building}]\n"));
    for (field, key) in [
        ("unit_repair", "UnitRepair"),
        ("unit_reload", "UnitReload"),
        ("bunker", "Bunker"),
        ("dock_unload", "DockUnload"),
    ] {
        if let Some(value) = case[field].as_bool() {
            control.push_str(&format!("{key}={}\n", if value { "yes" } else { "no" }));
        }
    }
    if let Some(value) = case["stupid_guard_mode"].as_bool() {
        control.push_str(&format!(
            "HasStupidGuardMode={}\n",
            if value { "yes" } else { "no" }
        ));
    }
    stack.push(RulesLayerKind::Scenario, IniFile::from_str(&control));
    let art = IniFile::from_str(&sections_text(&golden["inputs"]["art"]["selected"]));
    let mut rules =
        RuleSet::from_processed_rules(&stack.process_with_fixed_art(&art).unwrap()).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules
}

struct Scene {
    sim: Simulation,
    rules: RuleSet,
    tank: u64,
    depot: u64,
    other: Option<u64>,
}

impl Scene {
    fn name(&self, id: Option<u64>) -> Value {
        match id {
            None => Value::Null,
            Some(id) if id == self.tank => json!("miner"),
            Some(id) if id == self.depot => json!("refinery"),
            Some(id) if Some(id) == self.other => json!("other"),
            Some(id) => panic!("unrepresented pointer {id}"),
        }
    }

    fn nav(&self, nav: Option<NavTargetRef>) -> Value {
        match nav {
            None => Value::Null,
            Some(NavTargetRef::Deck { .. }) => panic!("unexpected deck in native fixture"),
            Some(NavTargetRef::Cell { rx, ry }) => json!([rx, ry]),
            Some(NavTargetRef::Object { id }) => self.name(Some(id)),
        }
    }

    fn snapshot(&self) -> Value {
        let (unit, unit_hot) = self.sim.substrate.entities.get_with_hot(self.tank).unwrap();
        let (building, building_hot) = self
            .sim
            .substrate
            .entities
            .get_with_hot(self.depot)
            .unwrap();
        let unit_status = unit_hot.status();
        let unit_mission = unit_hot.mission();
        let building_mission = building_hot.mission();
        let house = &self.sim.houses[&unit.owner()];
        let stage = building
            .mission_leaf
            .as_building()
            .unwrap()
            .repair_progress();
        let raw_stage = serde_json::to_value(stage).unwrap();
        let rng = self.sim.scenario_rng.logical_view();
        let archive = unit.archive_target().map(NavTargetRef::from);
        let at = crate::sim::movement::ground_pose::object_get_coords(
            unit,
            unit_status.on_bridge(),
            self.sim.map.resolved_terrain.as_ref(),
        );
        let destination = unit
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .and_then(|drive| drive.destination())
            .map_or_else(|| json!([0, 0, 0]), |at| json!([at.x, at.y, at.z]));
        json!({
            "frame": self.sim.session.binary_frame(),
            "unit_coordinate": [at.x,at.y,at.z],
            "health": unit_hot.health().current(),
            "estimate": self.sim.substrate.entities.estimated_health(unit.stable_id()).unwrap().get(),
            "balance": house.economy().credits(),
            "spent": house.economy().spent_credits(),
            "unit_mission": unit_mission.current().raw(),
            "unit_queued": unit_mission.queued().raw(),
            "unit_nav": self.nav(unit.navigation.nav_com()),
            "unit_nav_aux": self.nav(unit.navigation.nav_com_aux()),
            "unit_archive": self.nav(archive),
            "pending_entry": self.name(unit.pending_entry()),
            "unit_contacts": (0..unit.seldom.radio_contacts.capacity()).map(|n| self.name(unit.seldom.radio_contacts.slot(n))).collect::<Vec<_>>(),
            "building_contacts": (0..building.seldom.radio_contacts.capacity()).map(|n| self.name(building.seldom.radio_contacts.slot(n))).collect::<Vec<_>>(),
            "unit_tether": u8::from(unit.seldom.tether.partner().is_some()),
            "building_tether": u8::from(building.seldom.tether.partner().is_some()),
            "building_mission": building_mission.current().raw(),
            "building_queued": building_mission.queued().raw(),
            "status": building_mission.handler_state(),
            "dispatch_words": [building_mission.dispatch_timer().start_frame(),building_mission.dispatch_timer().delay()],
            "stage": [json!(stage.value()),raw_stage["changed"].clone(),json!(stage.timer().start_frame()),json!(stage.timer().duration()),json!(stage.rate()),raw_stage["increment"].clone()],
            "repairing": building.building_ready_latch(),
            "locomotor_powered": u8::from(unit.locomotor.as_ref().unwrap().is_powered()),
            "locomotor_destination": destination,
            "scenario_rng": {"disabled":rng.disabled,"index_a":rng.index_a,"index_b":rng.index_b,"state":rng.words}
        })
    }

    fn compare(&self, native: &Value, context: &str) {
        for (field, value) in self.snapshot().as_object().unwrap() {
            assert_eq!(value, &native[field], "{context}: {field}");
        }
    }

    fn visit_depot(&mut self) {
        // This corpus executes MissionAI5B3060, excluding the Building AI
        // UpdateAnimation prefix. Use that same production dispatch seam.
        super::dispatch(
            &mut self.sim,
            self.depot,
            &self.rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
    }
}

fn scene(golden: &Value, row: &Value) -> Scene {
    let case = &row["input"];
    let before = &row["before"];
    let rules = stock_rules(golden, case);
    assert_eq!(
        rules
            .object(row["unit"].as_str().unwrap())
            .unwrap()
            .locomotor,
        LocomotorKind::Drive,
        "the bounded native scene supplies a stopped Drive"
    );
    let mut sim = Simulation::new();
    sim.session
        .set_binary_frame_for_test(int(&before["frame"]) as u32);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    // The shared native source fixture supplies Map+F4/F8=16 and final
    // LocalSize [-16,-16,64,64] over its 32x32 allocated CellClass grid.
    // Unit's production Unlimbo requires this mode-one playfield authority.
    let local = case["map_local_size"]
        .as_array()
        .map_or([-16, -16, 64, 64], |v| std::array::from_fn(|i| int(&v[i])));
    let bounds = crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
        16, local[0], local[1], local[2], local[3],
    );
    sim.playfield_bounds = Some(bounds);
    sim.playfield_size_height = Some(16);
    sim.session.set_map_width_for_test(16);
    sim.session.set_map_height_for_test(16);
    let mut terrain = test_flat_ground_grid(32);
    if let Some(level) = case["terrain_level"].as_u64() {
        for y in 0..32 {
            for x in 0..32 {
                terrain.cell_mut_for_test(x, y).unwrap().level = level as u8;
            }
        }
    }
    let path = PathGrid::from_resolved_terrain(&terrain);
    sim.map.zone_grid = Some(
        crate::sim::pathfinding::zone_map::ZoneGrid::build_with_native_map_context(
            &path,
            &terrain,
            &[],
            Some((16, 16)),
            Some(bounds),
        )
        .into(),
    );
    sim.map.path_grid = Some(Arc::new(path));
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain,
    );
    // Native scenes supply an existing human House and empty storage before
    // either Techno is constructed. Install that same membership prerequisite.
    let owner = sim.interner.intern("Russians");
    let mut house = crate::sim::house_state::HouseState::new(owner, 1, None, true, 0, 0);
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    sim.houses.register(house);
    let depot = sim
        .spawn_object(
            row["building"].as_str().unwrap(),
            "Russians",
            6,
            9,
            0,
            &rules,
        )
        .expect("native depot type and supplied map admit the depot");
    let tank = sim
        .spawn_object(row["unit"].as_str().unwrap(), "Russians", 10, 10, 0, &rules)
        .expect("native unit type and supplied map admit the tank");
    let other = (before["unit_nav_aux"] == "other"
        || before["pending_entry"] == "other"
        || before["unit_contacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "other")
        || before["building_contacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "other"))
    .then(|| {
        sim.spawn_object(
            row["building"].as_str().unwrap(),
            "Russians",
            20,
            20,
            0,
            &rules,
        )
        .expect("native auxiliary target has an admitted supplied cell")
    });
    if let Some(cell) = row["raw_current_cell"].as_array() {
        // The original destination controls supply already-admitted actors
        // and then this raw current-cell prior. In high_bridge_current_cell,
        // bit100 at8,10 lies inside the depot's6,9 3x3 foundation and must not
        // be misused as an input to a new Building CanPlaceAt transaction.
        let mut terrain = sim.map.resolved_terrain.take().unwrap();
        let identity = terrain.native_cell_identity((int(&cell[0]) as i16, int(&cell[1]) as i16));
        terrain
            .write_native_cell_flags(identity, row["raw_current_flags"].as_u64().unwrap() as u32);
        install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
            terrain,
        );
    }
    if case["spatial_startup"] == true {
        // The native waiter scene has admitted fields but only the depot
        // is CellPUT-marked. Remove constructor-added tank/placeholder lists
        // through Mark's existing owner before supplying their exact poses.
        sim.remove_entity_occupancy(tank);
        if let Some(other) = other {
            sim.remove_entity_occupancy(other);
            if before["building_contacts"][0] == "other" {
                sim.substrate
                    .entities
                    .get_mut(other)
                    .unwrap()
                    .mark_live_contact_with(depot);
            }
        }
    }
    for (id, current, queued, status) in [
        (tank, "unit_mission", "unit_queued", 0),
        (
            depot,
            "building_mission",
            "building_queued",
            int(&before["status"]),
        ),
    ] {
        let mission = sim.substrate.entities.mission_mut_for_test(id).unwrap();
        mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_raw(int(&before[current])),
            suspended: MissionId::NONE,
            queued: MissionId::from_raw(int(&before[queued])),
            movement_bypass_latch: 0,
            handler_state: status as u32,
            mission_start_frame: int(&before["frame"]) as u32,
            ai_counter: 0,
            dispatch_timer: if id == tank && row["unit_dispatch_before"].is_array() {
                MissionDispatchTimer::from_raw(
                    int(&row["unit_dispatch_before"][0]),
                    int(&row["unit_dispatch_before"][1]),
                )
            } else {
                MissionDispatchTimer::from_raw(-1, 0)
            },
        });
    }
    for (id, peer, contacts, tether) in [
        (tank, depot, "unit_contacts", "unit_tether"),
        (depot, tank, "building_contacts", "building_tether"),
    ] {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.seldom.radio_contacts.clear_all();
        entity
            .seldom
            .radio_contacts
            .set_capacity(before[contacts].as_array().unwrap().len());
        for value in before[contacts].as_array().unwrap() {
            let target = match value.as_str() {
                Some("miner") => Some(tank),
                Some("refinery") => Some(depot),
                Some("other") => other,
                None => None,
                Some(value) => panic!("unrepresented contact {value}"),
            };
            if let Some(target) = target {
                entity.seldom.radio_contacts.insert(target);
            }
        }
        entity
            .seldom
            .tether
            .set_for_test((int(&before[tether]) != 0).then_some(peer));
    }
    {
        let (unit, mut unit_hot) = sim.substrate.entities.hot_slot_mut_for_test(tank).unwrap();
        if let Some(in_playfield) = case["unit_in_playfield"].as_bool() {
            assert_eq!(
                unit_hot.status().in_playfield(),
                in_playfield,
                "admitted native membership"
            );
        }
        if row["foot_before"].is_object() {
            let foot = &row["foot_before"];
            let path = unit.navigation.path_runtime_mut();
            path.set_movement_timer_for_test(CdTimer::from_raw(
                int(&foot["movement_timer"][0]),
                int(&foot["movement_timer"][1]),
            ));
            path.set_blocked_timer_for_test(CdTimer::from_raw(
                int(&foot["blocked_timer"][0]),
                int(&foot["blocked_timer"][1]),
            ));
            path.set_retries_left_for_test(foot["retries_left"].as_u64().unwrap() as u32);
            path.set_path_blocked_for_test(foot["path_blocked"].as_bool().unwrap());
            assert_eq!(
                unit_hot.status().in_playfield(),
                foot["in_playfield"].as_bool().unwrap()
            );
            assert_eq!(
                unit.is_mission_only(),
                foot["mission_only"].as_bool().unwrap()
            );
            assert_eq!(
                unit.navigation.nav_queue().len(),
                int(&foot["nav_queue_count"]) as usize
            );
        }
        unit_hot.health_mut().set_for_test(int(&before["health"]));
        let at = &before["unit_coordinate"];
        unit.position.set_rx_for_test((int(&at[0]) / 256) as u16);
        unit.position.set_ry_for_test((int(&at[1]) / 256) as u16);
        unit.position
            .set_sub_x_for_test(SimFixed::from_num(int(&at[0]) % 256));
        unit.position
            .set_sub_y_for_test(SimFixed::from_num(int(&at[1]) % 256));
        unit.position
            .set_exact_z_leptons_for_test(Some(int(&at[2])));
        unit.navigation
            .set_nav_com_for_test(if let Some(cell) = before["unit_nav"].as_array() {
                Some(NavTargetRef::cell(
                    int(&cell[0]) as u16,
                    int(&cell[1]) as u16,
                ))
            } else {
                before["unit_nav"]
                    .is_string()
                    .then_some(NavTargetRef::Object { id: depot })
            });
        unit.navigation.set_nav_com_aux_for_test(
            (before["unit_nav_aux"] == "other")
                .then(|| NavTargetRef::Object { id: other.unwrap() }),
        );
        unit.set_pending_entry(match before["pending_entry"].as_str() {
            Some("other") => other,
            Some("refinery") => Some(depot),
            None => None,
            Some(value) => panic!("unrepresented pending entry {value}"),
        });
        let destination = &before["locomotor_destination"];
        let at = DriveCoord {
            x: int(&destination[0]),
            y: int(&destination[1]),
            z: int(&destination[2]),
        };
        {
            let loco = unit.locomotor.as_mut().unwrap();
            assert!(loco.ensure_installed_track_state());
            assert!(loco.store_track_destination(
                crate::sim::movement::track_process::TrackFamily::Drive,
                (at != DriveCoord { x: 0, y: 0, z: 0 }).then_some(at)
            ));
        };
        if int(&before["locomotor_powered"]) == 0 {
            unit.locomotor.as_mut().unwrap().power_off();
        } else {
            unit.locomotor.as_mut().unwrap().power_on();
        }
    }
    *sim.substrate
        .entities
        .estimated_health_mut_for_test(tank)
        .unwrap() = EstimatedHealth::from_raw(int(&before["estimate"]));
    {
        let building = sim.substrate.entities.get_mut(depot).unwrap();
        building
            .mission_leaf
            .set_building_ready_latch(int(&before["repairing"]) as u8);
        let stage = &before["stage"];
        building
            .mission_leaf
            .install_building_repair_progress_fixture(StageClass::from_native_fixture(
                int(&stage[0]),
                int(&stage[1]) as u8,
                CdTimer::from_raw(int(&stage[2]), int(&stage[3])),
                int(&stage[4]),
                int(&stage[5]),
            ));
        if let Some(rally) = case["rally"].as_array() {
            building.set_archive_target(Some(TargetKind::Cell(
                int(&rally[0]) as u16,
                int(&rally[1]) as u16,
            )));
        }
    }
    let owner = sim.substrate.entities.get(tank).unwrap().owner();
    let house = sim.houses.get_mut(&owner).unwrap();
    house
        .economy_mut()
        .set_credits_for_test(int(&before["balance"]));
    house
        .economy_mut()
        .set_spent_for_test(int(&before["spent"]));
    sim.scenario_rng = if let Some(hex) = row["rng_before"]["scenario"].as_str() {
        SimRng::from_native_state_hex_for_test(hex)
    } else {
        SimRng::new(case["seed"].as_u64().unwrap_or(1))
    };
    Scene {
        sim,
        rules,
        tank,
        depot,
        other,
    }
}

#[test]
fn native_retail_inputs_reach_production_rules_and_art() {
    let golden = corpus();
    let rules = stock_rules(&golden, &json!({}));
    let inputs = &golden["inputs"]["after"];
    assert_eq!(rules.general.repair_step, int(&inputs["repair_step"]));
    for (value, field) in [
        (rules.general.repair_percent, "repair_percent_bits"),
        (rules.general.unit_repair_rate, "unit_repair_rate_bits"),
        (rules.general.condition_yellow, "condition_yellow_bits"),
    ] {
        assert_eq!(
            value.to_bits(),
            little_double(inputs[field].as_str().unwrap()),
            "{field}"
        );
    }
    for (name, expected) in inputs["units"].as_object().unwrap() {
        let unit = rules.object(name).unwrap();
        assert_eq!(unit.strength, int(&expected["strength"]));
        assert_eq!(unit.cost, int(&expected["cost"]));
        assert_eq!(unit.manual_reload, expected["manual_reload"] == 1);
        assert_eq!(unit.harvester, expected["harvester"] == 1);
        assert_eq!(unit.weeder, expected["weeder"] == 1);
        assert_eq!(unit.movement_zone as i32, int(&expected["movement_zone"]));
    }
    for (name, expected) in inputs["buildings"].as_object().unwrap() {
        let building = rules.object(name).unwrap();
        assert_eq!(building.strength, int(&expected["strength"]));
        assert_eq!(building.cost, int(&expected["cost"]));
        assert_eq!(building.unit_repair, expected["unit_repair"] == 1);
        assert_eq!(
            building.has_stupid_guard_mode,
            expected["stupid_guard_mode"] == 1
        );
        assert_eq!(building.number_of_docks, int(&expected["number_of_docks"]));
        if let Some(offsets) =
            golden["inputs"]["art"]["docking_offsets"][name]["offsets"].as_array()
        {
            for (slot, expected) in offsets.iter().enumerate() {
                // ART installation omits an entirely unauthored zero array.
                // The dock-coordinate owner reads that representation as the
                // native constructor's zero offset (GADEPT), not a new pad.
                assert_eq!(
                    building
                        .pads
                        .get(slot)
                        .map_or((0, 0, 0), |pad| pad.lepton_offset),
                    (int(&expected[0]), int(&expected[1]), int(&expected[2])),
                    "{name}: installed docking offset"
                );
            }
        }
    }
    for row in golden["mission"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["name"] == "state1_paid")
    {
        assert_eq!(
            rules.mission_control.rate_frames(MissionType::Repair),
            int(&row["steps"][0]["returned_eax"])
        );
    }
}

#[test]
fn native_reader_defaults_exact_case_and_missing_key_retention() {
    let golden = corpus();
    for row in golden["input_controls"].as_array().unwrap() {
        let mut stack = RulesLayerStack::new(IniFile::from_str(&format!(
            "{REGISTRIES}{}",
            row["source"].as_str().unwrap(),
        )));
        for layer in &row["layers"].as_array().unwrap()[1..] {
            stack.push(
                RulesLayerKind::Scenario,
                IniFile::from_str(&sections_text(&layer["selected"])),
            );
        }
        let rules = RuleSet::from_rules_layers(&stack).unwrap();
        let expected = &row["after"];
        assert_eq!(
            rules.general.repair_step,
            int(&expected["repair_step"]),
            "{} step",
            row["name"]
        );
        for (value, field) in [
            (rules.general.repair_percent, "repair_percent_bits"),
            (rules.general.unit_repair_rate, "unit_repair_rate_bits"),
        ] {
            assert_eq!(
                value.to_bits(),
                little_double(expected[field].as_str().unwrap()),
                "{} {field}",
                row["name"]
            );
        }
        let unit = rules.object("HTNK").unwrap();
        assert_eq!(unit.cost, int(&expected["units"]["HTNK"]["cost"]));
        assert_eq!(unit.strength, int(&expected["units"]["HTNK"]["strength"]));
        assert_eq!(
            unit.manual_reload,
            expected["units"]["HTNK"]["manual_reload"] == 1
        );
        let depot = rules.object("NADEPT").unwrap();
        assert_eq!(
            depot.unit_repair,
            expected["buildings"]["NADEPT"]["unit_repair"] == 1
        );
        assert_eq!(
            depot.has_stupid_guard_mode,
            expected["buildings"]["NADEPT"]["stupid_guard_mode"] == 1
        );
    }
}

#[test]
fn native_unit_type_repair_getters_match_signed_controls() {
    let golden = corpus();
    for row in golden["unit_cost"].as_array().unwrap() {
        let rules = stock_rules(&golden, &row["input"]);
        let object = rules.object(row["unit"].as_str().unwrap()).unwrap();
        let steps = row["steps"].as_array().unwrap();
        assert_eq!(
            rules.type_cost(object) as u32,
            steps[0]["returned_eax"].as_u64().unwrap() as u32,
            "{} base cost",
            row["input"]["name"]
        );
        assert_eq!(
            crate::sim::production::repair_step_cost(&rules, object) as u32,
            steps[1]["returned_eax"].as_u64().unwrap() as u32,
            "{} repair cost",
            row["input"]["name"]
        );
        assert_eq!(
            rules.general.repair_step as u32,
            steps[2]["returned_eax"].as_u64().unwrap() as u32,
            "{} heal",
            row["input"]["name"]
        );
    }
}

#[test]
fn native_category_getter_keeps_unit_cost_free_of_building_deductions() {
    let golden = corpus();
    for row in golden["category_cost"].as_array().unwrap() {
        let case = &row["input"];
        let text = format!(
            "[VehicleTypes]\n0=FREE\n[BuildingTypes]\n0=TYPE\n\
             [AircraftTypes]\n0=PAD0\n1=PAD1\n\
             [General]\nRepairStep=8\nRepairPercent=15%\nPadAircraft=PAD0,PAD1\nSeparateAircraft={}\n\
             [TYPE]\nCost={}\nStrength={}\n{}\
             [FREE]\nCost={}\n[PAD0]\nCost=1000\nDock={}\n[PAD1]\nCost=1200\n",
            if case["separate_aircraft"] == false {
                "no"
            } else {
                "yes"
            },
            int(&case["cost"]),
            int(&case["strength"]),
            if case["free_unit"].is_number() {
                "FreeUnit=FREE\n"
            } else {
                ""
            },
            case["free_unit"].as_i64().unwrap_or(0),
            if case["pad_dock"] == true { "TYPE" } else { "" },
        );
        let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
        let building = rules.object("TYPE").unwrap();
        assert_eq!(rules.type_cost(building), int(&row["building_cost"]));
        assert_eq!(
            crate::sim::production::repair_step_cost(&rules, building),
            int(&row["building_repair_cost"])
        );
        // Same supplied type fields, separately supplied actual category;
        // this is the native control's changed instance vtable prerequisite.
        let mut unit = building.clone();
        unit.category = crate::rules::object_type::ObjectCategory::Vehicle;
        assert_eq!(rules.type_cost(&unit), int(&row["unit_cost"]));
        assert_eq!(
            crate::sim::production::repair_step_cost(&rules, &unit),
            int(&row["unit_repair_cost"])
        );
    }
}

#[test]
fn native_repair_no_contact_uses_the_original_readiness_gate() {
    let golden = corpus();
    let rows = golden["repair_fallback"].as_array().unwrap();
    let mut compared = 0;
    for row in rows.iter().filter(|row| row["input"]["linked"] == false) {
        let name = row["input"]["name"].as_str().unwrap();
        let mut scene = scene(&golden, row);
        scene.compare(&row["before"], name);
        scene.visit_depot();
        scene.compare(&row["steps"][0]["after"], name);
        compared += 1;
    }
    // State0 Queue44C6EA preserves +6DD; state1 explicitly writes it at
    // 44C18E. Each executes with both supplied ready-byte states.
    assert_eq!(compared, 4);
}

#[test]
fn native_ready_prerequisites_use_the_building_commence_owner() {
    let golden = corpus();
    for row in golden["prerequisites"].as_array().unwrap() {
        let mut scene = scene(&golden, row);
        let name = row["input"]["name"].as_str().unwrap();
        scene.compare(&row["before"], name);
        for step in row["steps"].as_array().unwrap() {
            match step["entry"].as_str().unwrap() {
                "0x5b3060" => scene.visit_depot(),
                "0x43ff91" => super::ready_commence(
                    &scene.sim.session,
                    &mut scene.sim.substrate,
                    scene.depot,
                    false,
                ),
                "0x43c2d0" => {
                    let reply = radio::receive_radio(
                        &mut scene.sim,
                        scene.depot,
                        Some(scene.tank),
                        RadioMessage::DockNow,
                        RadioPayload::default(),
                        &scene.rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    );
                    assert_eq!(
                        u64::from(reply.code()),
                        step["returned_eax"].as_u64().unwrap(),
                        "{name}: DockNow response"
                    );
                }
                other => panic!("unrepresented readiness entry {other}"),
            }
            scene.compare(&step["after"], name);
        }
    }
}

#[test]
fn independent_repair_progress_contributes_to_state_hash() {
    let golden = corpus();
    let row = golden["histories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "paid_complete")
        .unwrap();
    let mut scene = scene(&golden, row);
    for frame in 200..=279 {
        scene.sim.session.set_binary_frame_for_test(frame);
        scene.visit_depot();
    }
    let progress = *scene
        .sim
        .substrate
        .entities
        .get(scene.depot)
        .unwrap()
        .mission_leaf
        .as_building()
        .unwrap()
        .repair_progress();
    let raw = serde_json::to_value(progress).unwrap();
    let original_hash = scene.sim.state_hash();
    scene
        .sim
        .substrate
        .entities
        .get_mut(scene.depot)
        .unwrap()
        .mission_leaf
        .install_building_repair_progress_fixture(StageClass::from_native_fixture(
            progress.value().wrapping_add(1),
            int(&raw["changed"]) as u8,
            progress.timer(),
            progress.rate(),
            int(&raw["increment"]),
        ));
    assert_ne!(
        scene.sim.state_hash(),
        original_hash,
        "only repair progress changes this future repair boundary"
    );
    scene
        .sim
        .substrate
        .entities
        .get_mut(scene.depot)
        .unwrap()
        .mission_leaf
        .install_building_repair_progress_fixture(progress);
    assert_eq!(
        scene.sim.state_hash(),
        original_hash,
        "restoring the sole changed field restores the hash"
    );
}
