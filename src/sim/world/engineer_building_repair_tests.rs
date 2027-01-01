//! Original519630/701410 ordinary Engineer building-entry comparisons.
//!
//! engineer_repair_joined executes the original command delivery and Walk
//! arrival on the pinned active-retail image. Like that witness, these controls
//! supply an admitted Building, settled House/RNG state, and an already-paid
//! Walk head. They exercise the production command, Walk, PerCell, repair,
//! ownership and deferred-destruction owners; full travel/loader/audio-device
//! composition is covered separately by context_order_retail_engineer_tests.

use super::{EngineerBuildingAction, SimSoundEvent, Simulation, entry_test_fixture};
use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_art::set_building_damage_state;
use crate::sim::combat::Health;
use crate::sim::command::Command;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::house_state::{HouseState, MatchStatistics};
use crate::sim::intern::InternedId;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionCom, MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::run_walk_boundary;
use crate::sim::movement::{ground_pose, locomotor::MovementLayer};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::power_system::PowerState;
use crate::sim::rng::{SimRng, trace_draws};
use serde_json::{Value, json};

fn corpus() -> &'static Value {
    let native = crate::test_fixture::json("tools/spatial_oracle/engineer_repair_joined.json");
    assert_eq!(native["source"], "unicorn/gamemd.exe");
    native
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("native signed scalar")).unwrap()
}

fn coord(value: &Value) -> DriveCoord {
    DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    }
}

fn install_rng(sim: &mut Simulation, native: &Value) {
    sim.main_rng = SimRng::from_native_state_hex_for_test(native["main"].as_str().unwrap());
    sim.mapgen_rng = SimRng::from_native_state_hex_for_test(native["mapgen"].as_str().unwrap());
    sim.scenario_rng = SimRng::from_native_state_hex_for_test(native["scenario"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, native: &Value, boundary: &str) {
    for (name, rng) in [
        ("main", sim.main_rng.native_state_hex()),
        ("mapgen", sim.mapgen_rng.native_state_hex()),
        ("scenario", sim.scenario_rng.native_state_hex()),
    ] {
        // Do not dump the 250-word buffers on a failed comparison.
        assert!(
            rng == native[name].as_str().unwrap(),
            "{boundary}: full {name} logical state differs"
        );
    }
}

fn install_mission(entity: &mut GameEntity, mission: &mut MissionCom, native: &Value) {
    mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(int(&native["current_mission"])),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(int(&native["queued_mission"])),
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        // CdTimer's middle storage dword is not its duration.
        dispatch_timer: MissionDispatchTimer::from_raw(
            int(&native["mission_timer"][0]),
            int(&native["mission_timer"][2]),
        ),
    });
    entity
        .mission_leaf
        .set_infantry_doing_verified(int(&native["doing"]))
        .unwrap();
}

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    registry: OverlayTypeRegistry,
    building: u64,
    native_building: i32,
    engineers: Vec<u64>,
    houses: Vec<(i32, InternedId)>,
}

impl Fixture {
    fn new(route: &Value, native: &Value, threshold: &str) -> Self {
        // Exact stock ART input subset, read by the production ART reader.
        // Foundation is deliberately absent from the rules layer.
        let art = IniFile::from_str(
            "[GAPOWR]\nFoundation=2x2\nActiveAnim=GAPOWR_A\n\
             ActiveAnimDamaged=GAPOWR_AD\nActiveAnimZAdjust=-32\n\
             ActiveAnimYSort=362\nActiveAnimPoweredSpecial=true\n\
             ActiveAnimPowered=false\n[GAPOWR_A]\nImage=GAPOWR_A\n\
             Normalized=yes\nNewTheater=yes\nLayer=ground\nStart=0\n\
             LoopStart=0\nLoopEnd=8\nLoopCount=-1\nRate=220\nDetailLevel=2\n\
             [GAPOWR_AD]\nImage=GAPOWR_A\nNormalized=yes\nLayer=ground\n\
             Start=8\nLoopStart=8\nLoopEnd=16\nLoopCount=-1\nRate=220\n\
             DetailLevel=2\n[ENGINEER]\nSequence=EngineerSequence\n\
             Crawls=yes\nRemapable=yes\nFireUp=2\n[EngineerSequence]\n\
             Ready=0,1,1\nGuard=0,1,1\nWalk=8,6,6\n",
        );
        let name = route["name"].as_str().unwrap();
        // The noncapturable row supplies a changed type flag after command
        // delivery. Installing it before the friendly repair command is
        // equivalent at that boundary: friendly repair never reads Capturable.
        let capture_scatter = native["routes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|route| route["name"] == "repair_order_enemy_owner_race")
            .unwrap()["arrivals"][0]["trace"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["kind"] == "scatter_original_mission_control")
            .unwrap()["scatter"]
            .clone();
        // MissionControl's constructor default is Scatter=yes. This original
        // captured control is a required read input, not a constructor default.
        let engineer_sight = native["engineer_layers"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find_map(|layer| layer["physical_keys"]["ENGINEER"]["Sight"].as_str())
            .unwrap();
        // Infantry51E0EF clears discovery41B for exactly Sight=0. Adopt the
        // recorded retail key so this fixture retains the original Engineer's
        // prior discovery through its paid Walk head.
        let extra = format!(
            "[General]\nEngineerCaptureLevel={threshold}\n\
             [Capture]\nScatter={}\n\
             [ENGINEER]\nSight={engineer_sight}\n\
             [AudioVisual]\nConditionYellow=50%\nBuildingRepairedSound=BuildingRepaired\n\
             [Animations]\n82=GAPOWR_A\n83=GAPOWR_AD\n\
             [BuildingTypes]\n0=GAPOWR\n1=CABHUT\n[GAPOWR]\n\
             Strength=750\nCost=800\nPower=200\nCapturable={}\nRepairable=yes\n",
            if capture_scatter == 1 { "yes" } else { "no" },
            if name == "enemy_noncapturable_consumes" {
                "no"
            } else {
                "yes"
            }
        );
        let (mut sim, mut rules, registry) =
            entry_test_fixture::fixture_with_rules_and_fixed_art(&extra, &art);
        // RuleSet's standalone ART fixture retains invalid sound IDs until
        // the process sound-binding owner runs. Supply the native fixture's
        // selected Voc catalog identities through that same production reader;
        // audio-device/sample progression is outside this comparison.
        let mut sounds = String::from("[SoundList]\n");
        for sound in native["selected_sound_inputs"].as_array().unwrap() {
            sounds.push_str(&format!(
                "{}={}\n",
                int(&sound["fixture_index"]),
                sound["name"].as_str().unwrap()
            ));
        }
        rules.bind_type_sound_references(
            &IniFile::from_str(&extra),
            &crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(&sounds)),
        );
        // The native packet also carries constructor inputs for other
        // buildings and debris. This bounded fixture installs only GAPOWR's
        // normal/damaged ART, so bind its native SHP counts alone.
        let mut bound_animations = 0;
        for animation in native["native_anim_inputs"].as_array().unwrap() {
            let name = animation["name"].as_str().unwrap();
            if art.section(name).is_none() {
                continue;
            }
            rules.bind_anim_frame_count_for_test(name, int(&animation["raw_shp_frame_count"]));
            bound_animations += 1;
        }
        assert_eq!(bound_animations, 2);
        let owner = sim.interner.intern("Americans");
        let mut houses = Vec::new();
        for (index, house) in route["arrivals"][0]["before"]["houses"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let id = if index == 0 {
                owner
            } else {
                sim.interner.intern("Second")
            };
            sim.houses
                .insert_for_test(HouseState::new(id, 0, None, index == 0, 5000, 10));
            houses.push((int(&house["pointer"]), id));
        }
        sim.session.set_current_house_for_test(Some(owner));
        // The reused native fixture supplies its game mode explicitly;
        // this is a caller prior, not a retail startup-default assertion.
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                int(&route["arrivals"][0]["before"]["game_mode"]) != 0,
            ),
        );
        if name == "allied_damaged" {
            sim.house_alliances_mut_for_test()
                .insert("AMERICANS".into(), ["SECOND".into()].into_iter().collect());
            sim.house_alliances_mut_for_test()
                .insert("SECOND".into(), ["AMERICANS".into()].into_iter().collect());
        }
        sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(999));
        let building = sim
            .spawn_object("GAPOWR", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let before = &route["arrivals"][0]["before"]["building"];
        {
            let (entity, mut hot) = sim
                .substrate
                .entities
                .hot_slot_mut_for_test(building)
                .unwrap();
            let (stage, mission) = hot.stage_and_mission_mut();
            entity.finish_building_construction_for_test(stage, mission);
            entity.position.put_location(coord(&before["position"]));
            hot.health_mut().set_for_test(int(&before["actual_hp"]));
            entity
                .building
                .repairing
                .set_for_test(before["paid_repair"] == 1);
            entity.sample_building_health_for_power(hot.health());
        }
        sim.substrate
            .entities
            .estimated_health_mut_for_test(building)
            .unwrap()
            .reset(int(&before["estimated_hp"]));
        set_building_anim_slot(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            building,
            3,
            true,
            false,
            0,
            &rules,
        )
        .unwrap();
        set_building_damage_state(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            building,
            true,
            &rules,
        );
        sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(1));
        let mut engineers = Vec::new();
        for (index, command) in route["commands"].as_array().unwrap().iter().enumerate() {
            let id = sim
                .spawn_object("ENGINEER", "Americans", 9, 10 + index as u16, 0, &rules)
                .unwrap();
            assert_eq!(
                command["action"],
                native["original_action_controls"]["own_damaged_action"]
            );
            assert_eq!(
                sim.engineer_building_action(id, building, &rules),
                Some(EngineerBuildingAction::Repair(true))
            );
            assert!(
                (sim.apply_command_with_overlays(
                    crate::sim::command::CommandSender::Player(None),
                    "Americans",
                    &Command::CaptureBuilding {
                        engineer_id: id,
                        target_building_id: building,
                    },
                    &rules,
                    Some(&registry),
                    &mut crate::sim::world::FrameEffects::default()
                ))
                .is_ok()
            );
            // The native command witness follows Event4C6CB0 with the
            // ordinary Mission5B3570 Commence receiver before its snapshot.
            sim.substrate.mission_commence_exact(id, 0).unwrap();
            let (entity, mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
            assert_eq!(
                mission.effective().raw(),
                int(&command["delivered_mission"])
            );
            assert_eq!(
                entity.navigation.nav_com(),
                Some(NavTargetRef::object(building))
            );
            install_mission(entity, mission, &route["before_arrivals"][index]["engineer"]);
            engineers.push(id);
        }
        let new_owner = houses
            .iter()
            .find(|(pointer, _)| *pointer == int(&before["owner"]))
            .unwrap()
            .1;
        if new_owner != owner {
            // Supply the native owner-race prior using the shared owner to
            // install coherent House/occupancy indexes, then restore the
            // witness's pre-arrival scalar statistics and paid repair state.
            sim.change_owner_with_rules(
                building,
                new_owner,
                &rules,
                Some(&registry),
                &mut crate::sim::world::FrameEffects::default(),
            );
            let (entity, mut hot) = sim
                .substrate
                .entities
                .hot_slot_mut_for_test(building)
                .unwrap();
            entity
                .building
                .repairing
                .set_for_test(before["paid_repair"] == 1);
            entity.building.has_been_captured.set_for_test(false);
            // The preceding fixture transfer is supplied setup, not this
            // arrival. Consume its identical idle request through the owner.
            let mission = hot.mission();
            entity.apply_queued_building_body(
                hot.stage_mut(),
                mission,
                0,
                sim.session.game_options(),
            );
        }
        if name == "enemy_selling_refusal" {
            sim.substrate
                .entities
                .mission_mut_for_test(building)
                .unwrap()
                .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Selling),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        } else if name == "enemy_warped_refusal" {
            let (entity, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(building)
                .unwrap();
            entity.set_temporal_for_test(
                status,
                crate::sim::temporal::TemporalState::warped_by_for_test(0xf001),
            );
        } else if name == "missing_physical_building" {
            for y in 10..12 {
                for x in 10..12 {
                    sim.substrate.occupancy.remove(x, y, building);
                }
            }
        } else if name == "different_first_physical_building" {
            // Native supplies a second physical Building outside its ordinary
            // class/UID registration. Give the cell list a real stable identity,
            // while excluding this prior-only object from the compared Houses.
            let other_owner = sim.interner.intern("UnregisteredPrior");
            let type_ref = sim.interner.intern("GAPOWR");
            let other = 90_000;
            let entity = GameEntity::new_at_frame_zero_for_test(
                other,
                10,
                10,
                0,
                0,
                other_owner,
                Health::new(374),
                type_ref,
                EntityCategory::Structure,
                0,
                5,
                false,
            );
            sim.substrate.entities.insert_pair(entity);
            {
                let status = sim.substrate.entities.status_mut_for_test(other).unwrap();
                status.lifecycle_mut_for_test().set_object_alive_for_test(true);
                status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
            }
            sim.substrate.occupancy.remove(10, 10, building);
            for id in [other, building] {
                sim.substrate.occupancy.add(
                    10,
                    10,
                    id,
                    MovementLayer::Ground,
                    None,
                    CellListInsertion::AppendBuilding,
                );
            }
        }
        for (prior, (_, id)) in route["arrivals"][0]["before"]["houses"]
            .as_array()
            .unwrap()
            .iter()
            .zip(&houses)
        {
            let house = sim.houses.get_mut(id).unwrap();
            house.set_stats_for_test(MatchStatistics::from_totals_for_test(0, 0, 0, 0, 0));
            house.economy_mut().set_score_for_test(0);
            // Restore only the supplied pre-arrival House1F4 through the
            // existing persistence representation; arrival writes stay with
            // the shared discovery owner and are compared below.
            let mut house = serde_json::to_value(&sim.houses[id]).unwrap();
            house["discovered_by_current_house"] =
                json!(prior["first_current_viewer_discovery_1f4"] == 1);
            sim.houses
                .replace_for_test(serde_json::from_value(house).unwrap());
            let mut state = serde_json::to_value(PowerState::default()).unwrap();
            state["total_output"] = prior["power"].clone();
            state["total_drain"] = prior["drain"].clone();
            state["power_dirty"] = json!(prior["dirty"][0] == 1);
            state["radar_dirty"] = json!(prior["dirty"][1] == 1);
            sim.power_states
                .map_mut_for_test()
                .insert(*id, serde_json::from_value(state).unwrap());
        }
        // The native witness supplies constructor-cleared discovery history
        // for its admitted Building. Restore that prior after installing the
        // coherent ownership indexes, never after the compared arrival.
        let history = &before["discovery"];
        let discovery = &mut sim
            .substrate
            .entities
            .get_mut(building)
            .unwrap()
            .seldom
            .discovery;
        discovery.set_owned_by_current_house_for_test(history["owned_by_current_house"] == 1);
        discovery
            .set_discovered_by_current_house_for_test(history["discovered_by_current_house"] == 1);
        discovery.set_discovered_by_other_house_for_test(history["discovered_by_other_house"] == 1);
        sim.sound_events.clear_for_test();
        Self {
            sim,
            rules,
            registry,
            building,
            native_building: int(&route["commands"][0]["delivered_destination"]),
            engineers,
            houses,
        }
    }

    fn assert_building(&self, native: &Value, boundary: &str) {
        let (entity, core) = self
            .sim
            .substrate
            .entities
            .get_with_core(self.building)
            .unwrap();
        let status = core.status();
        assert_eq!(
            core.health().current(),
            int(&native["actual_hp"]),
            "{boundary}: actual HP"
        );
        assert_eq!(
            self.sim
                .substrate
                .entities
                .estimated_health(entity.stable_id())
                .unwrap()
                .get(),
            int(&native["estimated_hp"]),
            "{boundary}: estimated HP"
        );
        assert_eq!(
            entity.building_power_health_sample(),
            Some(int(&native["sampled_hp"])),
            "{boundary}: retained HP sample"
        );
        assert_eq!(
            entity.building.repairing.is_on(),
            native["paid_repair"] == 1,
            "{boundary}: paid repair"
        );
        assert_eq!(
            entity.building_art.damage_state_active(),
            native["damaged_mode"] == 1,
            "{boundary}: damage mode"
        );
        assert_eq!(
            entity.owner(),
            self.houses
                .iter()
                .find(|(pointer, _)| *pointer == int(&native["owner"]))
                .unwrap()
                .1,
            "{boundary}: owner"
        );
        let history = &native["discovery"];
        assert_eq!(
            entity.seldom.discovery.owned_by_current_house(),
            history["owned_by_current_house"] == 1,
            "{boundary}: native41A owner classification"
        );
        assert_eq!(
            entity.seldom.discovery.discovered_by_current_house(),
            history["discovered_by_current_house"] == 1,
            "{boundary}: native41B current-viewer history"
        );
        assert_eq!(
            entity.seldom.discovery.discovered_by_other_house(),
            history["discovered_by_other_house"] == 1,
            "{boundary}: native41C other-viewer history"
        );
        let object = self.rules.object("GAPOWR").unwrap();
        let dimensions = object.foundation.dimensions();
        assert_eq!(
            [i32::from(dimensions.0), i32::from(dimensions.1)],
            [
                int(&native["foundation_dimensions"][0]),
                int(&native["foundation_dimensions"][1])
            ],
            "{boundary}: ART foundation"
        );
        assert_eq!(
            ground_pose::object_get_coords(
                entity,
                status.on_bridge(),
                self.sim.map.resolved_terrain.as_ref()
            ),
            coord(&native["get_coords"]),
            "{boundary}: Building GetCoords"
        );
        for slot in native["slots"].as_array().unwrap() {
            let anim = self
                .sim
                .anim(entity.building_art.anim_slots()[3].unwrap())
                .unwrap();
            assert_eq!(
                self.sim.resolve(anim.type_id()),
                slot["type_name"].as_str().unwrap(),
                "{boundary}: active/damaged ART consumer"
            );
        }
    }

    fn assert_houses(&self, native: &Value, boundary: &str) {
        let type_ref = self.sim.interner.get("GAPOWR").unwrap();
        for expected in native.as_array().unwrap() {
            let owner = self
                .houses
                .iter()
                .find(|(pointer, _)| *pointer == int(&expected["pointer"]))
                .unwrap()
                .1;
            let house = &self.sim.houses[&owner];
            // Existing total projection, not a claim of per-opponent kill-table parity.
            let kills: u32 = expected["building_kills_by_house"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| int(n) as u32)
                .sum();
            assert_eq!(
                house.stats().buildings_killed(),
                kills,
                "{boundary}: capture kills"
            );
            assert_eq!(
                house.stats().buildings_lost(),
                int(&expected["building_losses"]) as u32,
                "{boundary}: capture loss"
            );
            assert_eq!(
                house.economy().score(),
                int(&expected["score"]),
                "{boundary}: shared score"
            );
            assert_eq!(
                house.building_capture_notified(),
                expected["captured_latch"] == 1,
                "{boundary}: trigger latch"
            );
            assert_eq!(
                house.discovered_by_current_house(),
                expected["first_current_viewer_discovery_1f4"] == 1,
                "{boundary}: nativeHouse1F4 current-viewer discovery"
            );
            assert_eq!(
                house
                    .tracking()
                    .owned_count(EntityCategory::Structure, type_ref),
                int(&expected["owned_building_count"]),
                "{boundary}: owned count"
            );
            assert_eq!(
                house
                    .tracking()
                    .active_count(EntityCategory::Structure, type_ref),
                int(&expected["live_building_count"]),
                "{boundary}: live count"
            );
            assert_eq!(
                house.tracking().buildings(),
                int(&expected["tracked_ordinary_buildings"]),
                "{boundary}: tracked buildings"
            );
            let list: Vec<u64> = expected["buildings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|_| self.building)
                .collect();
            assert_eq!(
                house.base_projection().buildings(),
                list,
                "{boundary}: ordered House building list"
            );
            let power = &self.sim.power_states[&owner];
            assert_eq!(
                power.total_output(),
                int(&expected["power"]),
                "{boundary}: cached power"
            );
            assert_eq!(
                power.total_drain(),
                int(&expected["drain"]),
                "{boundary}: cached drain"
            );
            let serialized = serde_json::to_value(power).unwrap();
            assert_eq!(
                serialized["power_dirty"],
                expected["dirty"][0] == 1,
                "{boundary}: power dirty"
            );
            assert_eq!(
                serialized["radar_dirty"],
                expected["dirty"][1] == 1,
                "{boundary}: radar dirty"
            );
        }
    }

    fn prepare_paid_arrival(&mut self, index: usize, native: &Value) -> DriveCoord {
        let id = self.engineers[index];
        // Same supplied head and <17-lepton pre-arrival distance as original
        // walk_arrival. This does not purport to compare a whole route search.
        let head = DriveCoord::cell(10, 10 + index as u16, 0);
        run_walk_boundary(
            self.sim.playfield_bounds(),
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.session,
            &self.sim.fog,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.houses,
            &mut self.sim.map.zone_grid,
            &mut self.sim.map.path_grid,
            &self.sim.map.structure_navigation_cells,
            &mut self.sim.map.resolved_terrain,
            &mut self.sim.map.overlay_grid,
            &mut self.sim.power_states,
            &self.sim.trigger_runtime,
            id,
            DriveCoord {
                x: head.x - 16,
                ..head
            },
            &self.rules,
            Some(&self.registry),
        );
        let (entity, mission) = self.sim.substrate.entities.get_mut_with_mission(id).unwrap();
        install_mission(entity, mission, &native["engineer"]);
        let locomotor = entity.locomotor.as_mut().unwrap();
        assert_eq!(
            locomotor.walk_is_moving(),
            Some(native["engineer"]["locomotor"]["moving"] == 1)
        );
        locomotor.set_step_head(Some(head));
        install_rng(&mut self.sim, &native["rng"]);
        head
    }

    fn assert_arrival(&self, index: usize, native: &Value, boundary: &str) {
        self.assert_building(&native["building"], boundary);
        self.assert_houses(&native["houses"], boundary);
        let id = self.engineers[index];
        let (entity, hot) = self.sim.substrate.entities.get_with_hot(id).unwrap();
        let status = hot.status();
        let expected = &native["engineer"];
        assert_eq!(
            hot.health().current(),
            int(&expected["actual_hp"]),
            "{boundary}: Engineer HP"
        );
        assert_eq!(
            status.is_object_alive(),
            expected["alive"] == 1,
            "{boundary}: Engineer alive"
        );
        assert_eq!(
            status.in_limbo(),
            expected["limbo"] == 1,
            "{boundary}: Engineer limbo"
        );
        assert_eq!(
            status.cell_marked(),
            expected["marked"] == 1,
            "{boundary}: cell mark"
        );
        assert_eq!(
            self.sim.logic_order().contains(&id),
            expected["logic_registered"] == 1,
            "{boundary}: Logic membership"
        );
        assert_eq!(
            entity.native_unique_id(),
            int(&expected["uid"]),
            "{boundary}: retained UID"
        );
        assert_eq!(
            ground_pose::position_world_coord(&entity.position),
            coord(&expected["position"]),
            "{boundary}: physical position"
        );
        assert_eq!(
            hot.mission().current().raw(),
            int(&expected["current_mission"]),
            "{boundary}: current mission"
        );
        assert_eq!(
            hot.mission().queued().raw(),
            int(&expected["queued_mission"]),
            "{boundary}: queued mission"
        );
        if int(&expected["destination"]) == self.native_building {
            assert_eq!(
                entity.navigation.nav_com(),
                Some(NavTargetRef::Object { id: self.building }),
                "{boundary}: retained object NavCom"
            );
        } else {
            // The native refusal arms resolve an FNPC Cell destination.
            // The shared Scatter goldens cover its cell choice; this joined
            // comparison checks the object-to-cell navigation transition.
            assert!(
                matches!(entity.navigation.nav_com(), Some(NavTargetRef::Cell { .. })),
                "{boundary}: Scatter replaces object NavCom with Cell"
            );
        }
        assert_eq!(
            hot.mission().dispatch_timer().start_frame(),
            int(&expected["mission_timer"][0]),
            "{boundary}: mission timer anchor"
        );
        assert_eq!(
            hot.mission().dispatch_timer().delay(),
            int(&expected["mission_timer"][2]),
            "{boundary}: mission timer delay"
        );
        assert_eq!(
            entity.mission_leaf.as_infantry().unwrap().doing(),
            int(&expected["doing"]),
            "{boundary}: Doing"
        );
        let locomotor = entity.locomotor.as_ref().unwrap();
        assert_eq!(
            locomotor.walk_is_moving(),
            Some(expected["locomotor"]["moving"] == 1),
            "{boundary}: moving"
        );
        assert_eq!(locomotor.step_head(), None, "{boundary}: retired paid head");
        let class_count = (0..)
            .take_while(|index| {
                self.sim
                    .substrate
                    .entities
                    .infantry_registry_at(*index)
                    .is_some()
            })
            .count();
        assert_eq!(
            class_count,
            int(&native["infantry_registry_count"]) as usize,
            "{boundary}: retained class registry"
        );
        assert_eq!(
            self.sim.substrate.pending_delete.len(),
            int(&native["pending_delete_count"]) as usize,
            "{boundary}: deferred queue"
        );
        assert_rng(&self.sim, &native["rng"], boundary);
    }
}

/// Ares replaces the hostile arm (hooks `0x51E5BB`, `0x51E5E1`; see
/// `sim::ares_rubble`'s tests).
#[test]
fn original_half_threshold_and_friendly_repair_object_actions() {
    let native = corpus();
    let route = &native["routes"][0];
    let controls = &native["original_action_controls"];
    let mut fixture = Fixture::new(route, &native, controls["raw_threshold"].as_str().unwrap());
    let id = fixture.engineers[0];
    let enemy = fixture.sim.interner.intern("EnemyControl");
    fixture
        .sim
        .houses
        .register(HouseState::new(enemy, 0, None, false, 5000, 10));
    fixture.sim.change_owner_with_rules(
        fixture.building,
        enemy,
        &fixture.rules,
        Some(&fixture.registry),
        &mut crate::sim::world::FrameEffects::default(),
    );
    for row in controls["enemy_rows"].as_array().unwrap() {
        fixture
            .sim
            .substrate
            .entities
            .health_mut_for_test(fixture.building)
            .unwrap()
            .set_for_test(int(&row["actual_hp"]));
        let before = fixture.sim.state_hash();
        let expected = match int(&row["action"]) {
            9 => EngineerBuildingAction::Capture,
            28 => EngineerBuildingAction::Damage,
            action => panic!("unexpected native action {action}"),
        };
        assert_eq!(
            fixture
                .sim
                .engineer_building_action(id, fixture.building, &fixture.rules),
            Some(expected),
            "native HP {}",
            row["actual_hp"]
        );
        assert!(row["rng_unchanged"].as_bool().unwrap());
        assert_eq!(
            fixture.sim.state_hash(),
            before,
            "object action is a read-only decision"
        );
    }
}

#[test]
fn original_nine_routes_ten_walk_arrivals_repair_capture_and_deferred_cleanup() {
    let native = corpus();
    assert_eq!(native["routes"].as_array().unwrap().len(), 9);
    let mut arrivals = 0;
    for route in native["routes"].as_array().unwrap() {
        let name = route["name"].as_str().unwrap();
        let mut fixture = Fixture::new(route, &native, "1.0");
        for (index, arrival) in route["arrivals"].as_array().unwrap().iter().enumerate() {
            let boundary = format!("{name}/{index}");
            fixture.assert_building(&arrival["before"]["building"], &boundary);
            fixture.assert_houses(&arrival["before"]["houses"], &boundary);
            let head = fixture.prepare_paid_arrival(index, &arrival["before"]);
            let sound_start = fixture.sim.sound_events.len();
            let id = fixture.engineers[index];
            if name == "repair_order_enemy_owner_race" {
                assert_eq!(
                    fixture
                        .sim
                        .substrate
                        .entities
                        .get(fixture.building)
                        .unwrap()
                        .queued_building_body_state(),
                    Some(-1),
                    "the supplied capture prior has no pending body request"
                );
            }
            let bridges_before = fixture.sim.navigation_requests_bridges_for_test();
            let ((), draws) = trace_draws(|| {
                fixture
                    .sim
                    .run_completed_walk_step(
                        id,
                        head,
                        &fixture.rules,
                        Some(&fixture.registry),
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap()
            });
            assert_eq!(
                fixture.sim.navigation_requests_bridges_for_test(),
                bridges_before,
                "{boundary}: ordinary building entry is not bridge publication"
            );
            fixture.assert_arrival(index, &arrival["after"], &boundary);
            if name == "repair_order_enemy_owner_race" {
                // Whole7014A0 calls BuildingIdle44D6E0, whose447780(1)
                // publishes queued+538 before Guard. Existing native body
                // comparisons cover43FFB4 clearing an identical request.
                assert_eq!(
                    fixture
                        .sim
                        .substrate
                        .entities
                        .get(fixture.building)
                        .unwrap()
                        .queued_building_body_state(),
                    Some(1),
                    "capture requests the existing idle body owner"
                );
            }
            assert_eq!(
                draws.len(),
                arrival["raw_advances"].as_array().unwrap().len(),
                "{boundary}: original raw RNG advance count"
            );
            for (draw, expected) in draws
                .iter()
                .zip(arrival["raw_advances"].as_array().unwrap())
            {
                assert_eq!(
                    draw["value"], expected["raw"],
                    "{boundary}: raw RNG word/order"
                );
            }
            let played = fixture.sim.sound_events[sound_start..].iter().filter(|event| matches!(event, SimSoundEvent::VocAt { sound_id, .. } if sound_id.name_in(&fixture.rules) == "BuildingRepaired")).count();
            let expected = arrival["lifecycle"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|event| {
                    event["event"] == "sound_play"
                        && event["this"] == native["rules"]["repair_sound"]
                })
                .count();
            assert_eq!(
                played, expected,
                "{boundary}: resolved BuildingRepaired request"
            );
            arrivals += 1;
        }
        fixture.sim.process_pending_delete_with(
            &fixture.rules,
            &mut crate::sim::world::FrameEffects::default(),
            1,
            false,
        );
        for (index, after) in route["cleanup"]["after"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let uid = int(&after["engineer"]["uid"]);
            let survives_uid = after["object_uid_registry"]
                .as_array()
                .unwrap()
                .iter()
                .any(|pair| int(&pair[0]) == uid);
            let survives = fixture
                .sim
                .substrate
                .entities
                .contains(fixture.engineers[index]);
            assert_eq!(
                survives, survives_uid,
                "{name}/{index}: Engineer UID/store retirement"
            );
            assert_eq!(
                fixture
                    .sim
                    .substrate
                    .entities
                    .values()
                    .any(|entity| entity.native_unique_id() == uid),
                survives_uid,
                "{name}/{index}: implicit UID roster"
            );
            let class_count = (0..)
                .take_while(|index| {
                    fixture
                        .sim
                        .substrate
                        .entities
                        .infantry_registry_at(*index)
                        .is_some()
                })
                .count();
            assert_eq!(
                class_count,
                int(&after["infantry_registry_count"]) as usize,
                "{name}: class compaction"
            );
            assert_eq!(
                fixture.sim.substrate.pending_delete.len(),
                int(&after["pending_delete_count"]) as usize,
                "{name}: deferred queue drained"
            );
        }
        // Repair leaves +544 unchanged; its later Building visit is the only
        // consumer that samples restored HP and invalidates House assessment.
        Simulation::sample_building_health_for_house_update(
            &mut fixture.sim.substrate,
            &fixture.sim.houses,
            &mut fixture.sim.power_states,
            fixture.building,
        );
        fixture.assert_building(&route["power_consumers"]["after_sample"]["building"], name);
    }
    assert_eq!(arrivals, 10);
}

#[test]
fn original_engineer_receiver_terminal_branches_return_before_foot_tail() {
    let native = corpus();
    for route in native["routes"].as_array().unwrap() {
        let name = route["name"].as_str().unwrap();
        let mut fixture = Fixture::new(route, &native, "1.0");
        for (index, arrival) in route["arrivals"].as_array().unwrap().iter().enumerate() {
            let head = fixture.prepare_paid_arrival(index, &arrival["before"]);
            let id = fixture.engineers[index];
            run_walk_boundary(
                fixture.sim.playfield_bounds(),
                fixture.sim.object_placement_scope_depth(),
                &mut fixture.sim.substrate,
                &fixture.sim.interner,
                &fixture.sim.session,
                &fixture.sim.fog,
                &mut fixture.sim.lifecycle_test_events,
                &mut fixture.sim.houses,
                &mut fixture.sim.map.zone_grid,
                &mut fixture.sim.map.path_grid,
                &fixture.sim.map.structure_navigation_cells,
                &mut fixture.sim.map.resolved_terrain,
                &mut fixture.sim.map.overlay_grid,
                &mut fixture.sim.power_states,
                &fixture.sim.trigger_runtime,
                id,
                head,
                &fixture.rules,
                Some(&fixture.registry),
            );
            fixture
                .sim
                .substrate
                .entities
                .get_mut(id)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap()
                .set_step_head(None);
            let bridges_before = fixture.sim.navigation_requests_bridges_for_test();
            let result = fixture
                .sim
                .infantry_per_cell_building_entry(
                    id,
                    &fixture.rules,
                    Some(&fixture.registry),
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            let foot_tail = arrival["trace"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event["kind"] == "foot_per_cell_tail");
            assert_eq!(
                result.return_before_foot, !foot_tail,
                "{name}/{index}: original branch before Foot4D85D0"
            );
            assert_eq!(
                fixture.sim.navigation_requests_bridges_for_test(),
                bridges_before,
                "{name}/{index}"
            );
        }
    }
}

/// Native paid Walk arrival into a visible passive occupiable building.
/// Verify the effect producer itself, not a synthetic hand-raised record.
#[test]
#[cfg(tests_sim_ext)]
fn passive_engineer_native_repair_emits_one_exact_effect() {
    use crate::sim::ext_modules::{ExtModulesSlotExt, SimExtModulesExt, SimExtRuntime};
    use crate::sim::ext_state::{ModuleSource, house_ref};
    use crate::skirmish_launch::BotSeatPolicy;
    use vera20k_wasm_ext::triggers::{ACTION_MODULE, ActionDef, ActionTarget, EventDef, Repeat, EVENT_ENGINEER_REPAIRED};
    use vera20k_wasm_ext::{ActionParams, SimHost, Status, TriggerDef};
    let native = corpus();
    let route = native["routes"].as_array().unwrap().iter()
        .find(|r| r["name"] == "allied_damaged").unwrap();
    let mut f = Fixture::new(route, native, "1.0");
    let actor = f.engineers[0];
    let actor_owner = f.sim.substrate.entities.get(actor).unwrap().owner();
    let target_owner = f.sim.substrate.entities.get(f.building).unwrap().owner();
    assert_ne!(actor_owner, target_owner);
    f.rules.object_mut_for_test("GAPOWR").unwrap().can_be_occupied = true;
    f.sim.house_alliances_mut_for_test().remove("AMERICANS");
    f.sim.house_alliances_mut_for_test().remove("SECOND");
    f.sim.houses_mut_for_test().get_mut(&target_owner).unwrap().set_multiplay_passive_for_test(true);
    for (x,y) in [(10,10),(10,11),(11,10),(11,11)] {
        f.sim.fog_mut_for_test().mark_visible_for_owner(actor_owner,x,y);
    }
    f.sim.resolve_type_handles(&f.rules);
    let own_index = f.sim.houses().index_of(actor_owner).unwrap();
    let target_index = f.sim.houses().index_of(target_owner).unwrap();
    let source = ModuleSource::Bot(0);
    assert!(f.sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        u32::try_from(own_index).unwrap(),0,BotSeatPolicy::StandardPlayer));
    f.sim.install_ext_module(&f.rules,source,&wat::parse_str("(module)").unwrap()).unwrap();
    f.sim.with_module_host(&f.rules,source,|host| {
        let record = |house| TriggerDef {
            house, repeat: Repeat::Repeating, difficulty:7, flags:0, decide_key:-1,
            events:vec![EventDef {kind:EVENT_ENGINEER_REPAIRED, op:0, interval:0,
                id:0, value:0, clauses:Vec::new()}],
            actions:vec![ActionDef {kind:ACTION_MODULE,target:ActionTarget::Subject,
                params:ActionParams {id:974,..Default::default()},text:String::new()}],
        };
        assert!(host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT,EVENT_ENGINEER_REPAIRED));
        assert_eq!(host.trigger_create(&record(house_ref(own_index))).unwrap().1,Status::Ok);
        assert_eq!(host.trigger_create(&record(house_ref(target_index))).unwrap().1,Status::Refused);
    });
    let arrival = &route["arrivals"][0];
    let head = f.prepare_paid_arrival(0,&arrival["before"]);
    let cell = f.sim.substrate.entities.get(f.building).map(|b|(b.position.rx(),b.position.ry())).unwrap();
    let actor_type = f.rules.type_handle("ENGINEER").unwrap().0 as i32;
    let target_type = i64::from(f.rules.type_handle("GAPOWR").unwrap().0);
    let frame = f.sim.session().binary_frame() as i32;
    f.sim.run_completed_walk_step(actor,head,&f.rules,Some(&f.registry),
        &mut crate::sim::world::FrameEffects::default()).unwrap();
    let count = f.sim.module_triggers_mut().prepare_delivery(source);
    let records = f.sim.module_triggers_mut().take(source,count);
    let receipts:Vec<_> = records.iter().filter(|r|r.kind==EVENT_ENGINEER_REPAIRED).collect();
    assert_eq!(receipts.len(),1);
    let r=receipts[0];
    assert_eq!((r.subject,r.other,r.house,r.id,r.cell,r.value,r.value2,r.frame),
        (actor as i64,f.building as i64,house_ref(own_index),actor_type,
         crate::sim::ext_modules::cell_ref(cell.0,cell.1),target_type,house_ref(target_index),frame));
    assert_eq!(f.sim.substrate.entities.get(f.building).unwrap().owner(),target_owner);
    assert_eq!(f.sim.substrate.entities.hot_of(f.building).unwrap().health().current(),
        f.rules.object("GAPOWR").unwrap().strength);
}
