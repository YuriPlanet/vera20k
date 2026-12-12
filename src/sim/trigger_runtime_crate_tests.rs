//! Authored crate placement and the shared pickup-to-Tag/Logic boundary.
use super::*;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::crates::CrateSlot;
use crate::sim::intern::InternedId;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::rng::SimRng;
use crate::sim::trigger_runtime::dispatch::trigger_action_context;
use crate::sim::trigger_runtime::events::has_occurred;
use crate::sim::trigger_runtime::lifecycle::shared_trigger_tag;
use crate::sim::world::intern_rule_type_ids;
use serde_json::{Value, json};

fn fixture() -> (Simulation, RuleSet, OverlayTypeRegistry, InternedId, u64) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=Allied\n[Russians]\nSide=Soviet\n\
             [VehicleTypes]\n0=TNK\n[TNK]\nStrength=300\nSpeed=5\nROT=5\n\
             SpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [CrateRules]\nCrateImg=O0\nWoodCrateImg=O0\nWaterCrateImg=O0\n\
             SoloCrateMoney=5000\n[O0]\nCrate=yes\nCrateTrigger=yes\n\
             [Powerups]\nMoney=20,<none>,yes,2000\n",
    );
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    sim.session.game_options_mut_for_test().crates = false;
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner,
            0,
            Some(owner),
            true,
            0,
            10,
        ));
    let actor = sim
        .spawn_object_at_height("TNK", "Americans", 15, 15, 0, 0, &rules)
        .unwrap();
    (sim, rules, registry, owner, actor)
}

fn corpus() -> &'static Value {
    let native = crate::test_fixture::json("tools/spatial_oracle/trigger_crate.json");
    native
}

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn supply_rng(sim: &mut Simulation, state: &Value) {
    sim.scenario_rng = SimRng::from_native_state_hex_for_test(state["scenario"].as_str().unwrap());
    sim.main_rng = SimRng::from_native_state_hex_for_test(state["main"].as_str().unwrap());
    sim.mapgen_rng = SimRng::from_native_state_hex_for_test(state["mapgen"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, state: &Value, name: &str) {
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        state["scenario"],
        "{name}: Scenario RNG"
    );
    assert_eq!(
        sim.main_rng.native_state_hex(),
        state["main"],
        "{name}: Main RNG"
    );
    assert_eq!(
        sim.mapgen_rng.native_state_hex(),
        state["mapgen"],
        "{name}: MapGen RNG"
    );
}

fn slot_words(slot: &CrateSlot) -> Value {
    json!([
        slot.start_frame,
        slot.aux,
        slot.duration,
        slot.cell_x,
        slot.cell_y
    ])
}

fn zero_slot_priors(sim: &mut Simulation) {
    // The native fixture deliberately clears all256 physical slot records.
    // This prior differs from CrateAuthority's ordinary constructor timer -1.
    for index in 0..256 {
        *sim.crate_authority_mut_for_test().slot_mut_for_test(index) = CrateSlot {
            start_frame: 0,
            aux: 0,
            duration: 0,
            cell_x: 0,
            cell_y: 0,
        };
    }
}

fn install(sim: &mut Simulation, rules: &RuleSet, body: &str) -> crate::map::map_file::MapFile {
    let map = super::tests::install_event_ingress_map(sim, rules, body);
    sim.session.install_waypoints(&map.waypoints);
    map
}

fn poll(sim: &mut Simulation, rules: &RuleSet, registry: &OverlayTypeRegistry) {
    let _ = sim.advance_triggers(rules, Some(registry), &mut FrameEffects::default());
}

/// Steam gamemd Execute6DF69B ->68BCC0 ->56BEC0. The native
/// corpus supplies a flat interior scene; the fixture's padding row/column is
/// immaterial to these eight choices. No retail geometry is substituted as a
/// golden: selected cells, AL, five slot words and all RNG bytes are native.
#[test]
fn authored_placement_matches_eight_original_controls_and_all_rng_streams() {
    let native = corpus();
    let cases = native["placement_controls"].as_array().unwrap();
    assert_eq!(cases.len(), 8);
    for case in cases {
        let input = &case["input"];
        let name = input["name"].as_str().unwrap();
        let (mut sim, mut rules, registry, _, _) = fixture();
        // Explicit oracle prior; Rules' constructor default is10, whereas
        // this bounded native matrix supplies Rules+1678=3.0.
        rules.crate_rules.regen = crate::util::native_x87::NativeF64Bits::from_bits(
            input["regen_minutes"].as_f64().unwrap_or(3.0).to_bits(),
        );
        sim.session.set_binary_frame_for_test(100);
        sim.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(1000));
        zero_slot_priors(&mut sim);
        if input["slots_full"] == true {
            for index in 0..256 {
                *sim.crate_authority_mut_for_test().slot_mut_for_test(index) = CrateSlot {
                    start_frame: 50,
                    aux: 777,
                    duration: 100,
                    cell_x: 5,
                    cell_y: 5,
                };
            }
        }
        if input["water"] == true {
            use crate::rules::terrain_rules::{LandType, TerrainRules};
            // make_source_fixture supplies the actual global speed table:
            // land0's rows are1.0, every other retained land row is0.0.
            // None means an unavailable profile in Rust, not native zero.
            let mut text = String::new();
            for land in LandType::ALL {
                text.push_str(&format!("[{}]\n", land.section_name()));
                for key in [
                    "Foot",
                    "Track",
                    "Wheel",
                    "Float",
                    "Amphibious",
                    "FloatBeach",
                    "Hover",
                ] {
                    text.push_str(&format!(
                        "{key}={}%\n",
                        if land == LandType::Clear { 100 } else { 0 }
                    ));
                }
            }
            let speed_rules =
                TerrainRules::from_ini(&crate::rules::ini_parser::IniFile::from_str(&text));
            let costs = speed_rules.semantics_for_land_type(2).unwrap().speed_costs;
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            terrain.set_land_speed_rules_for_test(&speed_rules);
            for y in 0..33 {
                for x in 0..33 {
                    let c = terrain.cell_mut_for_test(x, y).unwrap();
                    c.land_type = 2;
                    c.base_land_type = 2;
                    c.speed_costs = costs;
                    c.base_speed_costs = costs;
                }
            }
        }
        if input["all_occupied"] == true {
            for y in 0..33 {
                for x in 0..33 {
                    sim.map
                        .overlay_grid
                        .as_mut()
                        .unwrap()
                        .place_overlay(x, y, 0, 0);
                }
            }
        }
        let waypoint = if input["missing_waypoint"] == true {
            String::new()
        } else {
            let xy = &case["native_waypoint"];
            format!(
                "[Waypoints]\n0={}\n",
                integer(&xy[1]) * 1000 + integer(&xy[0])
            )
        };
        let map = install(
            &mut sim,
            &rules,
            &format!(
                "[Triggers]\nCREATE=Americans,<none>,Create,0,1,1,1,0\n\
             [Events]\nCREATE=1,13,0,0\n[Tags]\nCREATE_TAG=0,Create,CREATE\n\
             [Actions]\nCREATE=1,{}\n{waypoint}",
                case["native_read"]["raw"].as_str().unwrap()
            ),
        );
        let typ = sim
            .trigger_runtime
            .definitions
            .trigger_type("CREATE")
            .unwrap();
        let action = sim.trigger_runtime.definitions.trigger_types[typ].actions[0].clone();
        assert_eq!(
            action.value.unwrap(),
            integer(&case["native_read"]["value"])
        );
        assert_eq!(
            action.entry.waypoint_index.unwrap() as i32,
            integer(&case["native_read"]["waypoint"])
        );
        assert_eq!(
            sim.session.waypoint_cell(0),
            Some((
                integer(&case["native_waypoint"][0]) as i16,
                integer(&case["native_waypoint"][1]) as i16
            ))
        );
        supply_rng(&mut sim, &case["rng_before"]);
        let registries_before = sim.load_objects.registry_counts();
        let result = sim.apply_live_trigger_action(
            &action,
            trigger_action_context(
                &sim.interner,
                &sim.houses,
                &sim.trigger_runtime,
                typ,
                None,
                TagEventInput::default(),
                &rules,
            ),
            &mut Vec::new(),
            &rules,
            Some(&registry),
            &mut FrameEffects::default(),
        );
        assert_eq!(
            i32::from(result),
            integer(&case["output"]["returned"]),
            "{name}: active108 AL"
        );
        assert_eq!(
            slot_words(&sim.crate_authority().slots()[0]),
            case["output"]["first_slot"],
            "{name}"
        );
        assert_eq!(
            slot_words(&sim.crate_authority().slots()[1]),
            case["output"]["second_slot"],
            "{name}"
        );
        assert_eq!(
            sim.crate_authority()
                .slots()
                .iter()
                .filter(|s| !s.is_empty())
                .count() as u64,
            case["output"]["occupied_slots"].as_u64().unwrap(),
            "{name}"
        );
        if input["all_occupied"] != true {
            let mut cells = Vec::new();
            let grid = sim.map.overlay_grid.as_ref().unwrap();
            for y in 0..grid.height() {
                for x in 0..grid.width() {
                    let c = grid.cell(x, y);
                    if let Some(id) = c.overlay_id {
                        cells.push(json!({"xy":[x,y],"overlay":id,"data":c.overlay_data}));
                    }
                }
            }
            assert_eq!(
                json!(cells),
                case["output"]["cells"],
                "{name}: overlay/data"
            );
        }
        assert_rng(&sim, &case["rng_after"], name);
        assert_eq!(
            json!(native_identity_cursor(sim.native_unique_ids.as_ref()).unwrap()),
            case["output"]["scenario_id_cursor"],
            "{name}: constructor identity continuation"
        );
        assert_eq!(map.actions["CREATE"].entries()[0].kind, 108);
        if let Some(lifetime) = case.get("lifecycle") {
            // Native AllAbstract already contains the supplied Action, whereas
            // this owner records only Overlay objects. Compare registry deltas
            // against that measured prior rather than claiming equal worlds.
            let compare_lifetime = |sim: &Simulation, phase: &str| {
                for (index, address) in ["00A8E360", "00B0F720", "00B0F670", "00B0F618", "00A8EC50"]
                    .into_iter()
                    .enumerate()
                {
                    assert_eq!(
                        sim.load_objects.registry_counts()[index] - registries_before[index],
                        (integer(&lifetime[phase]["registry_counts"][address])
                            - integer(&lifetime["before"]["registry_counts"][address]))
                            as usize,
                        "{name}: {phase} registry {address}"
                    );
                }
                assert_eq!(
                    sim.substrate.pending_delete.overlay_count(),
                    lifetime[phase]["pending_native_ids"]
                        .as_array()
                        .unwrap()
                        .len(),
                    "{name}: {phase} retained Overlay tickets"
                );
                assert_eq!(
                    json!(native_identity_cursor(sim.native_unique_ids.as_ref()).unwrap()),
                    lifetime[phase]["cursor"],
                    "{name}: {phase} identity continuation"
                );
            };
            compare_lifetime(&sim, "after_placement");
            assert_rng(&sim, &lifetime["rng_before_drain"], name);
            // Run the frame tail's deferred drain (original725C70) alone:
            // this compares Overlay lifetime, not whole-frame parity.
            sim.process_pending_delete_with(
                &rules,
                &mut FrameEffects::default(),
                1,
                sim.session.started(),
            );
            compare_lifetime(&sim, "after_drain");
            assert_rng(&sim, &lifetime["rng_after_drain"], name);
        }
    }
}

/// Whole49 actions32/14 are existing production consumers. Their fixture has
/// no death animations or ownership side effects requiring RNG. Native rows
/// use explicit callback sinks, so only their retained caller observations are
/// compared, not an invented original Tag-action/world replay.
#[test]
fn money_pickup_matches_original_reentrant_owner_alive_and_notification_controls() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;
    use crate::util::native_x87::NativeF64Bits;
    let native = corpus();
    let mut compared = 0;
    let mut source_only = Vec::new();
    for case in native["pickup_controls"].as_array().unwrap() {
        let input = &case["input"];
        let name = input["name"].as_str().unwrap();
        if matches!(
            input["mutation"].as_str(),
            Some("selection10" | "selection0")
        ) {
            // No existing gameplay action performs this exact supplied data
            // mutation. Keep these actual native prefix/caller witnesses;
            // do not add a test hook or another pickup implementation.
            source_only.push(name);
            continue;
        }
        let (mut sim, mut rules, mut registry, owner, actor) = fixture();
        rules.crate_rules.solo_crate_money = integer(&input["solo_money"]);
        rules.powerups.magnitudes[0] = NativeF64Bits::from_bits(500.0_f64.to_bits());
        if input["crate_trigger"] == false {
            registry = OverlayTypeRegistry::from_ini(
                &IniFile::from_str("[OverlayTypes]\n0=O0\n[O0]\nCrate=yes\nCrateTrigger=no\n"),
                None,
            );
        }
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_player_control_for_test(false);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .economy_mut()
            .add_credits(100);
        let other = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(other, 1, Some(other), false, 200, 10));
        // crate_pickup.py writes PlayerPtr ([0x00A83D4C]) as House 0, the
        // collector's: mode 0 Money pays PlayerPtr for a human collector.
        sim.session.set_current_house_for_test(Some(owner));
        let mutation = input["mutation"].as_str().unwrap_or("none");
        let action = match mutation {
            "kill" => "32,0,0,0,0,0,0,A",
            "owner1" => "14,0,1,0,0,0,0,A",
            _ => "28,0,7,0,0,0,0,A",
        };
        let _ = install(
            &mut sim,
            &rules,
            &format!(
                "[Triggers]\nPICK=Americans,<none>,Pick,0,1,1,1,0\n\
             [Events]\nPICK=1,49,0,0\n[Tags]\nPICKTAG=0,Pick,PICK\n\
             [Actions]\nPICK=1,{action}\n"
            ),
        );
        if input["tag"] != false {
            attach_object_trigger_tag(
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.trigger_runtime,
                actor,
                Some("PICKTAG"),
            );
        }
        if input["alive"] == false {
            sim.substrate
                .entities
                .status_mut_for_test(actor)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(false);
        }
        zero_slot_priors(&mut sim);
        *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot {
            start_frame: 50,
            aux: 777,
            duration: 100,
            cell_x: 10,
            cell_y: 10,
        };
        sim.map.overlay_grid.as_mut().unwrap().place_overlay(
            10,
            10,
            0,
            integer(&input["selection"]) as u8,
        );
        sim.session.set_binary_frame_for_test(100);
        supply_rng(&mut sim, &case["rng_full_before"]);
        let result = sim.pickup_crate_at(
            actor,
            (10, 10),
            &rules,
            Some(&registry),
            &mut FrameEffects::default(),
        );
        assert_eq!(i32::from(result), integer(&case["returned"]), "{name}");
        let entity = sim.substrate.entities.get(actor);
        assert_eq!(
            sim.substrate.entities.is_object_alive(actor),
            case["alive"].as_bool().unwrap(),
            "{name}: Alive"
        );
        if let Some(entity) = entity {
            assert_eq!(
                entity.owner(),
                [owner, other][case["owner"].as_u64().unwrap() as usize],
                "{name}: live House"
            );
        }
        assert_eq!(
            json!([
                sim.houses[&owner].economy().credits(),
                sim.houses[&other].economy().credits()
            ]),
            case["balances"],
            "{name}: real AddCredits"
        );
        assert_eq!(
            i32::from(sim.trigger_runtime.dirty[3]),
            integer(&case["dirty34be"]),
            "{name}: notification"
        );
        let cell = sim.map.overlay_grid.as_ref().unwrap().cell(10, 10);
        assert_eq!(
            cell.overlay_id.map_or(-1, i32::from),
            integer(&case["overlay"]),
            "{name}: removal"
        );
        assert_eq!(
            i32::from(cell.overlay_data),
            integer(&case["selection"]),
            "{name}: data"
        );
        assert_eq!(
            slot_words(&sim.crate_authority().slots()[0]),
            case["slot"],
            "{name}: solo retains slot"
        );
        assert_eq!(
            sim.trigger_runtime
                .dispatch_trace
                .iter()
                .filter(|(_, kind)| *kind == 49)
                .count(),
            case["tag_calls"].as_array().unwrap().len(),
            "{name}: synchronous Tag ingress"
        );
        assert_rng(&sim, &case["rng_full_after"], name);
        compared += 1;
    }
    assert_eq!(compared, 7);
    assert_eq!(source_only, ["callback_data10", "callback_data0"]);
}

#[test]
fn crate_predicates_match_all_original_controls_and_registration_classes() {
    use super::tests::{event_ingress_fixture, install_event_ingress_map};
    let native = corpus();
    let cases = native["event_controls"].as_array().unwrap();
    assert_eq!(cases.len(), 8);
    for case in cases {
        let (mut sim, rules, _, houses) = event_ingress_fixture();
        let _ = install_event_ingress_map(
            &mut sim,
            &rules,
            &format!(
                "[Triggers]\nCRATE=Country0,<none>,Crate,0,1,1,1,0\n\
             [Events]\nCRATE={}\n[Tags]\nTAG=2,Crate,CRATE\n",
                case["raw"].as_str().unwrap()
            ),
        );
        let tag_type = sim.trigger_runtime.definitions.tag_type("TAG").unwrap();
        let tag = shared_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            tag_type,
        );
        let live = sim.trigger_runtime.tag(tag).unwrap().triggers[0];
        let typ = sim.trigger_runtime.trigger(live).unwrap().type_index;
        sim.trigger_runtime.definitions.trigger_types[typ].events[0].retained_house =
            Some(houses[2]);
        sim.trigger_runtime.triggers[live].as_mut().unwrap().timer = CdTimer::from_raw(
            integer(&case["timer_before"][0]),
            integer(&case["timer_before"][2]),
        );
        let mut persistence = integer(&case["inputs"]["initial_persistence"]) != 0;
        supply_rng(&mut sim, &native["predicate_rng_seed31"]);
        let mut predicate = |sim: &mut Simulation| {
            has_occurred(
                sim.buildup_bypass_active(),
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.power_states,
                &mut sim.trigger_runtime,
                0,
                TagEventInput {
                    kind: integer(&case["inputs"]["raised"]),
                    ..Default::default()
                },
                None,
                &mut persistence,
                &rules,
                live,
            )
        };
        let result = if case["inputs"]["scenario_init"] == true {
            sim.with_buildup_bypass(predicate)
        } else {
            predicate(&mut sim)
        };
        assert_eq!(i32::from(result), integer(&case["result"]), "{case}");
        assert_eq!(
            i32::from(persistence),
            integer(&case["persistence"]),
            "{case}"
        );
        assert_eq!(
            sim.trigger_runtime.trigger(live).unwrap().timer,
            CdTimer::from_raw(
                integer(&case["timer_after"][0]),
                integer(&case["timer_after"][2])
            )
        );
        assert_eq!(case["timer_after"][1], 0);
        assert_eq!(case["event54"], case["event54_before"]);
        assert_eq!(
            sim.trigger_runtime.definitions.trigger_types[typ].events[0].retained_house,
            Some(houses[2])
        );
        assert_rng(
            &sim,
            &native["predicate_rng_seed31"],
            case["name"].as_str().unwrap(),
        );
    }
    for case in native["classification"].as_array().unwrap() {
        assert_eq!(case["state_a"], 1);
        assert_eq!(case["state_b"], 1);
        assert_eq!(
            event_classification(integer(&case["kind"])),
            if case["kind"] == 49 { 2 } else { 16 }
        );
    }
}

#[test]
fn crate_logic_histories_reuse_native_lifecycle_driver_and_serialization() {
    let native = corpus();
    let rows = native["logic_histories"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        super::native_tests::replay_native_histories(rows.iter().cloned()),
        2
    );
}

/// Actual ALL07 source/Rules readers, cropped to its one elapsed20 route.
/// Waypoint identities/retail coordinates are checked before deliberately
/// translating AU/AV to nearby flat cells. This is production integration,
/// not a whole-map, original-world or gameplay-animation parity claim.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_all07_elapsed_crates_and_money_survive_save_and_notify_logic() {
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    use crate::sim::snapshot::GameSnapshot;
    let native = corpus();
    let retail = &native["retail"];
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let raw_map = assets.get_ref(retail["map"].as_str().unwrap()).unwrap();
    assert_eq!(
        crate::util::sha256::sha256_hex(raw_map),
        retail["map_sha256"]
    );
    let stock_map = crate::map::map_file::MapFile::from_bytes(raw_map).unwrap();
    assert_eq!(
        crate::util::sha256::sha256_hex(assets.get_ref("RULESMD.INI").unwrap()),
        retail["rules_sha256"]
    );
    let named = assets.resolve_ref("ALL07SMD.INI").map(|_| {
        crate::rules::retail_sources::select_ini(&assets, "ALL07SMD.INI")
            .unwrap()
            .ini
    });
    let mut owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let (mut rules, merged, art, _) = owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(named.as_ref()),
            &stock_map.ini,
        )
        .unwrap()
        .into_parts();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let registry = OverlayTypeRegistry::from_ini(&merged, Some(&art));
    let roster =
        crate::map::houses::parse_house_roster(&stock_map.ini, &rules.color_schemes, Some(&rules));
    let (mut sim, _, _) = crate::sim::world::entry_test_fixture::fixture();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    sim.session
        .initialize_campaign_startup(
            1,
            7,
            None,
            0,
            crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
            None,
        )
        .unwrap();
    sim.session.game_options_mut_for_test().crates = false;
    sim.session.set_binary_frame_for_test(0);
    crate::sim::scenario_bootstrap::initialize_map_roster_houses(
        &mut sim,
        &roster,
        &rules,
        Some(&stock_map.ini),
    );
    let terrain_rules = crate::rules::terrain_rules::TerrainRules::from_ini(&merged);
    let clear = terrain_rules.semantics_for_land_type(0).unwrap();
    for y in 0..33 {
        for x in 0..33 {
            let cell = sim
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap();
            cell.speed_costs = clear.speed_costs;
            cell.base_speed_costs = clear.speed_costs;
        }
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    // Terrain/path caches are deliberately not serialized. The app reattaches
    // its immutable map grid after every load; retain this explicitly cropped
    // flat template and exercise the same map-authority restore owners below.
    let map_terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
    let id = retail["trigger_id"].as_str().unwrap();
    let mut body = String::new();
    // The notification consumer is an authored test observer, not an extra
    // retail ALL07 route. Put its records in the same physical section: a
    // second nonempty section is retained separately by the native INI reader.
    for (section, key, observer) in [
        (
            "Triggers",
            "trigger",
            "PICKED=Americans,<none>,Picked,0,1,1,1,0\n",
        ),
        ("Events", "events", "PICKED=1,50,0,0\n"),
        ("Actions", "actions", "PICKED=1,28,0,7,0,0,0,0,A\n"),
    ] {
        let raw = retail[key].as_str().unwrap();
        assert_eq!(
            stock_map
                .ini
                .section(section)
                .unwrap()
                .read_string(id, "", 512),
            raw
        );
        body.push_str(&format!("[{section}]\n{id}={raw}\n"));
        body.push_str(observer);
    }
    body.push_str("[Tags]\n");
    for (tag, raw) in retail["tags"].as_object().unwrap() {
        let raw = raw.as_str().unwrap();
        assert_eq!(
            stock_map
                .ini
                .section("Tags")
                .unwrap()
                .read_string(tag, "", 512),
            raw
        );
        body.push_str(&format!("{tag}={raw}\n"));
    }
    body.push_str("PICKEDTAG=0,Picked,PICKED\n");
    body.push_str("[Waypoints]\n");
    for action in retail["native_actions"].as_array().unwrap() {
        let wp = integer(&action["waypoint"]) as u32;
        let original = stock_map.waypoints[&wp];
        assert_eq!(json!([original.rx, original.ry]), action["native_waypoint"]);
        body.push_str(&format!(
            "{wp}={}\n",
            action["raw_waypoint"].as_str().unwrap()
        ));
    }
    let map = install(&mut sim, &rules, &body);
    let observer_type = sim
        .trigger_runtime
        .definitions
        .trigger_type("PICKED")
        .unwrap();
    let observer = &sim.trigger_runtime.definitions.trigger_types[observer_type];
    assert_eq!(observer.events.len(), 1);
    assert_eq!(observer.events[0].condition.kind, 50);
    assert_eq!(observer.actions.len(), 1);
    assert_eq!(observer.actions[0].entry.kind, 28);
    assert_eq!(observer.actions[0].value, Some(7));
    let observer_tag_type = sim
        .trigger_runtime
        .definitions
        .tag_type("PICKEDTAG")
        .unwrap();
    assert!(sim.trigger_runtime.logic_tags.iter().any(|&tag| {
        sim.trigger_runtime
            .tag(tag)
            .is_some_and(|live| live.type_index == observer_tag_type)
    }));
    let typ = sim.trigger_runtime.definitions.trigger_type(id).unwrap();
    let definition = &sim.trigger_runtime.definitions.trigger_types[typ];
    assert_eq!(
        definition.events[0].condition.kind,
        integer(&retail["native_events"]["kind"])
    );
    assert_eq!(
        definition.events[0].condition.value,
        integer(&retail["native_events"]["value"])
    );
    assert_eq!(definition.actions.len(), 2);
    for (action, read) in definition
        .actions
        .iter()
        .zip(retail["native_actions"].as_array().unwrap())
    {
        assert_eq!(action.entry.kind, integer(&read["kind"]));
        assert_eq!(action.value.unwrap(), integer(&read["value"]));
        assert_eq!(
            action.entry.waypoint_index.unwrap() as i32,
            integer(&read["waypoint"])
        );
    }
    let mut translated = map.waypoints.clone();
    for (read, (x, y)) in retail["native_actions"]
        .as_array()
        .unwrap()
        .iter()
        .zip([(16, 15), (17, 15)])
    {
        let wp = integer(&read["waypoint"]) as u32;
        translated.insert(
            wp,
            crate::map::waypoints::Waypoint {
                index: wp,
                rx: x,
                ry: y,
            },
        );
    }
    sim.session.install_waypoints(&translated);
    let actor = sim
        .spawn_object_at_height("E1", "Americans", 20, 20, 0, 0, &rules)
        .unwrap();
    let house = sim.substrate.entities.get(actor).unwrap().owner();
    sim.houses
        .get_mut(&house)
        .unwrap()
        .set_player_control_for_test(false);
    supply_rng(&mut sim, &native["placement_controls"][0]["rng_before"]);
    let live = *sim
        .trigger_runtime
        .trigger_order
        .iter()
        .find(|&&live| sim.trigger_runtime.trigger(live).unwrap().type_index == typ)
        .unwrap();
    let deadline = sim.trigger_runtime.trigger(live).unwrap().timer.duration() as u32;
    sim.session.set_binary_frame_for_test(deadline - 1);
    poll(&mut sim, &rules, &registry);
    assert_eq!(
        sim.crate_authority()
            .slots()
            .iter()
            .filter(|slot| !slot.is_empty())
            .count(),
        0
    );
    let saved = GameSnapshot::save(&sim, 0, 0, "ALL07SMD.MAP", 0);
    let mut sim = GameSnapshot::load(&saved).unwrap().sim;
    sim.restore_after_snapshot_load().unwrap();
    sim.rebuild_caches_after_load(
        map_terrain.clone(),
        crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
        &rules,
    );
    sim.restore_map_authority_after_snapshot_load(&rules, &registry, None)
        .unwrap();
    sim.resolve_type_handles(&rules);
    sim.session.set_binary_frame_for_test(deadline);
    poll(&mut sim, &rules, &registry);
    assert_eq!(
        sim.crate_authority()
            .slots()
            .iter()
            .filter(|slot| !slot.is_empty())
            .count(),
        2
    );
    let wood = registry
        .id_for_name(rules.crate_rules.wood_crate_img.as_deref().unwrap())
        .unwrap();
    for (x, y) in [(16, 15), (17, 15)] {
        let cell = sim.map.overlay_grid.as_ref().unwrap().cell(x, y);
        assert_eq!(cell.overlay_id, Some(wood));
        assert_eq!(cell.overlay_data, 0);
    }
    let before = sim.houses[&house].economy().credits();
    assert!(sim.pickup_crate_at(
        actor,
        (16, 15),
        &rules,
        Some(&registry),
        &mut FrameEffects::default()
    ));
    let ordinary = native["pickup_controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "ordinary_money")
        .unwrap();
    assert_eq!(
        sim.houses[&house].economy().credits().wrapping_sub(before),
        integer(&ordinary["credit_calls"][0]["amount"])
    );
    assert!(sim.trigger_runtime.dirty[3]);
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(16, 15)
            .overlay_id,
        None
    );
    // Save the notification between pickup and Logic, preserving the owner
    // rather than rebuilding a second scenario flag in the test.
    let authority = sim.crate_authority().clone();
    let saved = GameSnapshot::save(&sim, 0, 0, "ALL07SMD.MAP", 0);
    let mut sim = GameSnapshot::load(&saved).unwrap().sim;
    sim.restore_after_snapshot_load().unwrap();
    sim.rebuild_caches_after_load(
        map_terrain,
        crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
        &rules,
    );
    sim.restore_map_authority_after_snapshot_load(&rules, &registry, None)
        .unwrap();
    sim.resolve_type_handles(&rules);
    assert_eq!(sim.crate_authority(), &authority);
    assert!(sim.trigger_runtime.dirty[3]);
    poll(&mut sim, &rules, &registry);
    assert!(sim.trigger_runtime.globals_set.contains(&7));
    assert!(!sim.trigger_runtime.dirty[3]);
    assert_eq!(
        sim.crate_authority()
            .slots()
            .iter()
            .filter(|slot| !slot.is_empty())
            .count(),
        2,
        "one-shot elapsed route must not place again"
    );
    let count = sim
        .trigger_runtime
        .action_trace
        .iter()
        .filter(|(kind, _)| *kind == 28)
        .count();
    poll(&mut sim, &rules, &registry);
    assert_eq!(
        sim.trigger_runtime
            .action_trace
            .iter()
            .filter(|(kind, _)| *kind == 28)
            .count(),
        count,
        "dirty flag is consumed once"
    );
}
