//! Native comparisons for a computer house's superweapon use
//! (`tools/superweapon_oracle.py` sections `ai_best_rally_target`,
//! `ai_try_fire`, `ai_ground_rally_point` and `ai_genetic_mutator`; `--check`
//! regenerates them), then the chain on retail rules.

use super::*;
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::test_grid;
use crate::rules::ini_parser::IniFile;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::superweapon::cell_receiver_tests::test_terrain_cell;
use crate::sim::world::intern_rule_type_ids;
use serde_json::{Value, json};

const COMPUTER: &str = "Computer";
const ENEMY: &str = "Enemy";
const ALLY: &str = "Ally";

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/superweapon_oracle.json")
}

fn scripted_preference(kind: i32) -> (u16, u16) {
    let data = crate::test_fixture::json("tools/spatial_oracle/trigger_superweapon_state.json");
    let control = data["consumer_controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == kind)
        .unwrap();
    let rows = control["rows"].as_array().unwrap();
    let preferred = rows
        .iter()
        .find(|row| row["stage"] == "set_preferred")
        .unwrap();
    let suppressed = rows
        .iter()
        .find(|row| row["stage"] == "preferred_consumer")
        .unwrap();
    assert!(
        suppressed["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|event| event["call"] != "fire")
    );
    wide(cell(&preferred["preferred"]))
}

#[test]
#[ignore = "slow; CI runs it"]
fn scripted_rally_preference_and_clear_match_original_targets_and_rng() {
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    let data = crate::test_fixture::json("tools/spatial_oracle/trigger_superweapon_state.json");
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let map =
        crate::map::map_file::MapFile::from_bytes(assets.get_ref("ALL03UMD.MAP").unwrap()).unwrap();
    let named = assets.resolve_ref("ALL03UMD.INI").map(|_| {
        crate::rules::retail_sources::select_ini(&assets, "ALL03UMD.INI")
            .unwrap()
            .ini
    });
    let mut reader = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let (rules, _, _, _) = reader
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(named.as_ref()),
            &map.ini,
        )
        .unwrap()
        .into_parts();
    let preference = &data["retail_inputs"]["waypoints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|wp| wp["index"] == 364)
        .unwrap()["cell"];
    let seeds = &data["rng_seed_states"];
    let rng_hashes = |sim: &Simulation| {
        let hash = |hex: String| {
            let bytes: Vec<u8> = hex
                .as_bytes()
                .chunks_exact(2)
                .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
                .collect();
            crate::util::sha256::sha256_hex(&bytes)
        };
        json!({"main": hash(sim.main_rng.native_state_hex()), "scenario": hash(sim.scenario_rng.native_state_hex()), "mapgen": hash(sim.mapgen_rng.native_state_hex())})
    };
    for control in data["consumer_controls"].as_array().unwrap() {
        let kind = int(&control["kind"]);
        if !matches!(kind, 0 | 2 | 5) {
            continue;
        }
        let mut sim = Simulation::with_seed(0);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let computer = sim.interner.intern(COMPUTER);
        let enemy = sim.interner.intern(ENEMY);
        for owner in [computer, enemy] {
            sim.houses
                .register(HouseState::new(owner, 0, None, false, 0, 10));
        }
        let input = &control["input"];
        sim.houses
            .get_mut(&computer)
            .unwrap()
            .set_difficulty_for_test(
                HouseDifficulty::from_native(int(&input["difficulty"])).unwrap(),
            );
        sim.houses
            .get_mut(&computer)
            .unwrap()
            .set_enemy_house_for_test(Some(enemy));
        sim.houses
            .get_mut(&enemy)
            .unwrap()
            .set_base_center_for_test(Some(wide(cell(&input["enemy_base"]))));
        sim.houses
            .get_mut(&enemy)
            .unwrap()
            .set_preferred_super_weapon_target(wide(cell(&input["initial_other_preferred"])));
        sim.session
            .set_binary_frame_for_test(int(&control["frame"]) as u32);
        sim.map.resolved_terrain = Some(test_grid(64, 64, test_terrain_cell));
        // These are the five admitted MapClass predicate inputs in the
        // generator, not a terrain-height fit to a captured target.
        sim.set_playfield_bounds_for_test(Some(PlayfieldBounds {
            base: 40,
            off_fc: 2,
            off_100: 4,
            off_104: 36,
            off_108: 36,
        }));
        crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, "scripted rally flat64");
        for object in input["buildings"].as_array().unwrap() {
            let at = wide(cell(&object["cell"]));
            sim.spawn_object(
                object["type"].as_str().unwrap(),
                ENEMY,
                at.0,
                at.1,
                0,
                &rules,
            )
            .unwrap();
        }
        sim.main_rng = SimRng::from_native_state_hex_for_test(seeds["main"].as_str().unwrap());
        sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(seeds["scenario"].as_str().unwrap());
        sim.mapgen_rng = SimRng::from_native_state_hex_for_test(seeds["mapgen"].as_str().unwrap());
        assert_eq!(rng_hashes(&sim), control["rng_before"]);
        for row in control["rows"].as_array().unwrap() {
            let stage = row["stage"].as_str().unwrap();
            let expected = row["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|event| event["call"] == "fire")
                .map(|event| wide(cell(&event["cell"])));
            match stage {
                "set_preferred" => sim
                    .houses
                    .get_mut(&computer)
                    .unwrap()
                    .set_preferred_super_weapon_target(wide(cell(preference))),
                "clear_preferred" => sim
                    .houses
                    .get_mut(&computer)
                    .unwrap()
                    .clear_preferred_super_weapon_target(),
                "preferred_consumer" | "cleared_consumer" if matches!(kind, 0 | 2) => {
                    let (actual, draws) = crate::sim::rng::trace_draws(|| {
                        rally_target(
                            sim.playfield_bounds(),
                            sim.playfield_size_height(),
                            sim.object_placement_scope_depth(),
                            &mut sim.substrate,
                            &sim.bombs,
                            &sim.interner,
                            &sim.type_tech_levels,
                            &sim.production,
                            &sim.terrain_objects,
                            &sim.session,
                            &mut sim.scenario_rng,
                            &sim.fog,
                            &sim.house_alliances,
                            &sim.active_wave_links,
                            &*sim.team_script_vm,
                            &sim.houses,
                            sim.map.zone_grid.as_ref(),
                            sim.map.path_grid.as_deref(),
                            sim.map.resolved_terrain.as_ref(),
                            sim.map.overlay_grid.as_ref(),
                            &sim.power_states,
                            &rules,
                            computer,
                            None,
                        )
                    });
                    assert_eq!(actual, expected, "{} {stage}", control["name"]);
                    let requests = row["rng_calls"].as_array().unwrap();
                    assert_eq!(draws.len(), requests.len());
                    for request in requests {
                        assert_eq!(request["callee"], "0065C7E0");
                        assert_eq!(request["stream"], "scenario");
                        assert_eq!(request["bounds"], json!([0, 1]));
                    }
                }
                "preferred_consumer" => assert_eq!(
                    ground_rally_point(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &sim.bombs,
                        &sim.interner,
                        &sim.type_tech_levels,
                        &sim.terrain_objects,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &sim.fog,
                        &sim.house_alliances,
                        &sim.active_wave_links,
                        &*sim.team_script_vm,
                        &sim.houses,
                        sim.map.zone_grid.as_ref(),
                        sim.map.path_grid.as_deref(),
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.overlay_grid.as_ref(),
                        &sim.power_states,
                        &rules,
                        computer,
                        None
                    ),
                    expected
                ),
                "cleared_consumer" => {
                    // The native fixture has zero cell-array bounds; its real
                    // FNPC fails with (0,0). Compare that existing query seam's
                    // downstream scalar here. Ordinary FNPC options/returns
                    // retain the earlier ground-rally native tests' coverage.
                    assert_eq!(input["map_bounds"], json!([0, 0, 0, 0]));
                    assert!(
                        row["events"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|event| event["call"] == "nearby_passable")
                    );
                    assert_eq!(ground_rally_cell((0, 0)), expected);
                }
                _ => panic!("unhandled native consumer stage {stage}"),
            }
            assert_eq!(
                json!(sim.houses[&computer].preferred_super_weapon_target()),
                row["preferred"]
            );
            assert_eq!(
                json!(sim.houses[&enemy].preferred_super_weapon_target()),
                row["other_preferred"]
            );
            assert_eq!(
                rng_hashes(&sim),
                row["rng_after"],
                "{} {stage}",
                control["name"]
            );
        }
    }
}

fn rows<'a>(oracle: &'a Value, section: &str) -> &'a [Value] {
    oracle[section].as_array().unwrap()
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn cell(value: &Value) -> (i16, i16) {
    (
        i16::try_from(int(&value[0])).unwrap(),
        i16::try_from(int(&value[1])).unwrap(),
    )
}

fn wide(cell: (i16, i16)) -> (u16, u16) {
    (cell.0 as u16, cell.1 as u16)
}

/// The fixture's playfield (`ai_catalog.playfield`, MapClass
/// `+0xF4..+0x108`).
fn playfield(oracle: &Value) -> PlayfieldBounds {
    let field = &oracle["ai_catalog"]["playfield"];
    PlayfieldBounds {
        base: int(&field["base"]),
        off_fc: int(&field["off_fc"]),
        off_100: int(&field["off_100"]),
        off_104: int(&field["off_104"]),
        off_108: int(&field["off_108"]),
    }
}

/// The fixture's object types by their INI keys (`ai_catalog`), its `[AI]
/// BuildConst=` and `BuildTech=`, the row's `[General] AIIonCannon*Value=`
/// lists and `extra`, through the production reader.
fn catalog_rules(oracle: &Value, values: Option<&Value>, extra: &str) -> RuleSet {
    let catalog = &oracle["ai_catalog"];
    let mut lists = [
        ("unit", "VehicleTypes", String::new()),
        ("infantry", "InfantryTypes", String::new()),
        ("aircraft", "AircraftTypes", String::new()),
        ("building", "BuildingTypes", String::new()),
    ];
    let mut sections = String::new();
    let mut art = String::new();
    for (index, ty) in catalog["types"].as_array().unwrap().iter().enumerate() {
        let name = ty[0].as_str().unwrap();
        let what = ty[1].as_str().unwrap();
        let list = lists.iter_mut().find(|(kind, ..)| *kind == what).unwrap();
        list.2 += &format!("{index}={name}\n");
        sections += &format!("[{name}]\nStrength=100\nSpeed=4\n");
        for (key, value) in ty[2].as_object().unwrap() {
            sections += &format!("{key}={}\n", value.as_str().unwrap());
        }
        if what == "building" {
            art += &format!("[{name}]\nFoundation=1x1\n");
        }
    }
    let names = |key: &str| {
        catalog[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap())
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut general = String::from("[General]\n");
    for (key, list) in values
        .into_iter()
        .flat_map(|values| values.as_object().unwrap())
    {
        let list: Vec<String> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|value| int(value).to_string())
            .collect();
        general += &format!("{key}={}\n", list.join(","));
    }
    let mut text = String::new();
    for (_, section, entries) in &lists {
        text += &format!("[{section}]\n{entries}");
    }
    text += &format!(
        "[AI]\nBuildConst={}\nBuildTech={}\n{general}{sections}{extra}",
        names("build_const"),
        names("build_tech")
    );
    let art = IniFile::from_str(&art);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&text),
        &art,
    )
    .unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
    rules
}

/// Ares 10034C50 (hook 0x50CFAA): a cloaked enemy is worth nothing and is no
/// candidate, so the visible one wins whatever their values, and the cloaked
/// entry draws nothing (the single pick's `RandomRanged(0, 0)` draws none).
#[test]
fn ares_a_cloaked_rally_target_is_skipped_without_a_draw() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let entry = |cell, value, cloaked| RallyEntry {
        candidate: true,
        value,
        cell,
        in_playfield: true,
        cloaked,
    };
    let entries = [entry((5, 5), 900, true), entry((9, 9), 1, false)];
    let mut rng = SimRng::new(0x50CFAA);
    assert_eq!(
        pick_best_rally_target(&entries, &mut rng, true, false),
        (9, 9)
    );
    assert_eq!(rng.logical_state(), SimRng::new(0x50CFAA).logical_state());
}

/// AI_GroundRallyPoint: the seed the production houses give, the native
/// Find_Nearby_Passable_Cell arguments `ground_rally_point` passes, and the
/// fired cell from the row's found cell.
#[test]
fn the_ground_rally_point_matches_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "ai_ground_rally_point");
    assert_eq!(rows.len(), 11);
    let mut interner = crate::sim::intern::StringInterner::default();
    let computer = interner.intern(COMPUTER);
    let enemy = interner.intern(ENEMY);
    for row in rows {
        let mut houses = crate::sim::houses::Houses::default();
        for (id, base, alternate) in [
            (computer, &row["own_base"], &row["own_alternate"]),
            (enemy, &row["enemy_base"], &row["enemy_alternate"]),
        ] {
            let mut house = HouseState::new(id, 0, None, false, 0, 10);
            let base = wide(cell(base));
            house.set_base_center_for_test((base != (0, 0)).then_some(base));
            house.set_alternate_base_center_for_test(wide(cell(alternate)));
            houses.register(house);
        }
        houses
            .get_mut(&computer)
            .unwrap()
            .set_enemy_house_for_test((int(&row["enemy_index"]) != -1).then_some(enemy));
        let events = row["events"].as_array().unwrap();
        let find = &events[0];
        assert_eq!(find[0], "find_nearby");
        assert_eq!(
            ground_rally_seed(&houses, computer),
            wide(cell(&find[1])),
            "{row}"
        );
        // Find_Nearby_Passable_Cell(seed, SpeedType 0 Foot, zone -1,
        // MovementZone 0 Normal, not bridge-aware, 5x5, no overlay, height or
        // occupancy test, bridges allowed, close to the empty cell, no
        // quadrant skip, not buildable): `NearbyArgs::plain`'s fixed
        // options and `ground_rally_point`'s arguments.
        assert_eq!(find[2], json!([0, -1, 0, 0, 5, 5, 0, 0, 0, 1]), "{row}");
        assert_eq!(find[3], json!([0, 0]), "{row}");
        assert_eq!(find[4], json!([0, 0]), "{row}");
        let fired = ground_rally_cell(wide(cell(&row["found"])));
        let expected = events.get(1).map(|fire| {
            assert_eq!(fire[0], "fire");
            assert_eq!(fire[1], row["fired"]);
            wide(cell(&fire[2]))
        });
        assert_eq!(fired, expected, "{row}");
    }
}

/// AI_Fire_GenMutator over each row's objects, spawned in order on a flat
/// map with the fixture's playfield: the counted cell, or no fire.
#[test]
fn the_genetic_mutator_target_matches_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "ai_genetic_mutator");
    assert_eq!(rows.len(), 23);
    let rules = catalog_rules(&oracle, None, "");
    for row in rows {
        let mut sim = Simulation::with_seed(5);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let computer = sim.interner.intern(COMPUTER);
        for name in [COMPUTER, ENEMY, ALLY] {
            let id = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(id, 0, None, false, 0, 10));
        }
        // `+0x5788` bit 2: the computer counts the third house an ally.
        sim.house_alliances_mut_for_test()
            .entry(COMPUTER.to_ascii_uppercase())
            .or_default()
            .insert(ALLY.to_ascii_uppercase());
        sim.map.resolved_terrain = Some(test_grid(64, 64, test_terrain_cell));
        sim.set_playfield_bounds_for_test(Some(playfield(&oracle)));
        crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, "ai fire flat 64");
        // Each listed object and its cell, in arrival order; the cells that
        // hold a Unit or Building.
        let mut listed = Vec::new();
        let mut mixed = Vec::new();
        for (index, object) in row["objects"].as_array().unwrap().iter().enumerate() {
            let owner = match object[1].as_str().unwrap() {
                "self" => COMPUTER,
                "enemy" => ENEMY,
                "ally" => ALLY,
                other => panic!("{other}"),
            };
            let (x, y) = wide(cell(&object[2]));
            let kind = match object[0].as_str().unwrap() {
                "infantry" => "GI",
                "unit" | "building" => {
                    // It cannot Unlimbo onto infantry: it stands apart, on
                    // the playfield, until its cell's list is rebuilt below.
                    let kind = if object[0] == "unit" { "TANK" } else { "PLAIN" };
                    let apart = (33 + index as u16, 33 - index as u16);
                    let id = sim
                        .spawn_object_at_height(kind, owner, apart.0, apart.1, 0, 0, &rules)
                        .unwrap_or_else(|| panic!("{object} stands"));
                    listed.push((id, (x, y)));
                    mixed.push((x, y));
                    continue;
                }
                other => panic!("{other}"),
            };
            let extra = &object[3];
            let high = extra["high"].as_bool().unwrap_or(false);
            let id = sim
                .spawn_object_at_height(kind, owner, x, y, 0, if high { 4 } else { 0 }, &rules)
                .unwrap_or_else(|| panic!("{object} stands"));
            let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
            assert_eq!(
                air_movement_high(entity, status, &sim, &rules),
                high,
                "{object} high-flying"
            );
            if extra["bridge"].as_bool().unwrap_or(false) {
                assert!(sim.foot_mark_remove_for_test(id, &rules, None));
                sim.substrate
                    .entities
                    .status_mut_for_test(id)
                    .unwrap()
                    .set_on_bridge_for_test(true);
                assert!(foot_mark_put(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.session,
                    &sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.houses,
                    &mut sim.map.zone_grid,
                    &mut sim.map.path_grid,
                    &sim.map.structure_navigation_cells,
                    &mut sim.map.resolved_terrain,
                    &mut sim.map.overlay_grid,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    id,
                    &rules,
                    None
                ));
            }
            if extra["limbo"].as_bool().unwrap_or(false) {
                sim.techno_limbo(id);
            } else {
                listed.push((id, (x, y)));
            }
        }
        // A cell holding a Unit or Building gets its list rebuilt in arrival
        // order, each object linked as Unlimbo links it (`foot_place_down`:
        // at the head, a Building at the tail).
        for &at in &mixed {
            let members: Vec<u64> = listed
                .iter()
                .filter(|(_, cell)| *cell == at)
                .map(|&(id, _)| id)
                .collect();
            for &id in &members {
                sim.substrate.occupancy.remove(at.0, at.1, id);
            }
            for &id in &members {
                let entity = sim.substrate.entities.get(id).unwrap();
                let (sub_cell, insertion) = (
                    entity.sub_cell(),
                    crate::sim::occupancy::CellListInsertion::from_category(entity.category()),
                );
                sim.substrate.occupancy.add(
                    at.0,
                    at.1,
                    id,
                    MovementLayer::Ground,
                    sub_cell,
                    insertion,
                );
            }
        }
        let expected = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event[0] == "fire")
            .map(|fire| {
                assert_eq!(fire[1], 1);
                wide(cell(&fire[2]))
            });
        assert_eq!(
            genetic_mutator_target(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &rules,
                computer
            ),
            expected,
            "{row}"
        );
        // The new original control establishes the nonzero-cell early exit.
        // Exercise it on all existing positive/negative target fixtures, then
        // restore the original golden rather than duplicating its picker.
        sim.houses
            .get_mut(&computer)
            .unwrap()
            .set_preferred_super_weapon_target(scripted_preference(9));
        assert_eq!(
            genetic_mutator_target(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &rules,
                computer
            ),
            None
        );
        sim.houses
            .get_mut(&computer)
            .unwrap()
            .clear_preferred_super_weapon_target();
        assert_eq!(
            genetic_mutator_target(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &rules,
                computer
            ),
            expected
        );
    }
}

fn air_movement_high(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    sim: &Simulation,
    rules: &RuleSet,
) -> bool {
    crate::sim::movement::air_movement::is_high_flying(
        entity,
        status,
        sim.map.resolved_terrain.as_ref(),
        Some((rules, &sim.interner)),
    )
}

/// The Force Shield's timing on its own, across the wrap of the alert's
/// frame plus `AISuperDefenseFrames=` (the `ai_try_fire` rows with a single
/// Force Shield).
#[test]
fn the_force_shield_cell_follows_the_alert() {
    let oracle = oracle();
    let mut rules = catalog_rules(&oracle, None, "");
    let mut compared = 0;
    for row in rows(&oracle, "ai_try_fire") {
        if row["kinds"] != json!([[10, true]]) {
            continue;
        }
        compared += 1;
        rules.general.ai_super_defense_frames = int(&row["defense_frames"]);
        let mut house = HouseState::new(InternedId::default(), 0, None, false, 0, 10);
        house.alert_super_weapon_defense(wide(cell(&row["defense"])), int(&row["defense_frame"]));
        let expected = row["events"]
            .as_array()
            .unwrap()
            .first()
            .map(|fire| wide(cell(&fire[2])));
        assert_eq!(
            force_shield_target(&house, &rules, int(&row["frame"])),
            expected,
            "{row}"
        );
    }
    assert_eq!(compared, 13);
}

/// The keys the chain reads, through the production reader on the retail
/// INIs: the AIIonCannon values (three of them commented out), the alert's
/// length and the IQ that fires; no retail building sets HoverPad=,
/// IsTemple= or IsPlug=, so those values never decide.
#[test]
fn retail_ai_fire_rules() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let values = &rules.general.ai_ion_cannon_values;
    let hundred = vec![100, 100, 100];
    let one = vec![1, 1, 1];
    assert_eq!(values.con_yard, hundred);
    assert_eq!(values.war_factory, hundred);
    assert_eq!(values.power, vec![60, 100, 100]);
    assert_eq!(values.tech_center, hundred);
    for list in [
        &values.engineer,
        &values.thief,
        &values.harvester,
        &values.mcv,
        &values.apc,
    ] {
        assert_eq!(list, &one);
    }
    assert_eq!(values.base_defense, vec![35, 35, 35]);
    assert!(values.plug.is_empty() && values.helipad.is_empty() && values.temple.is_empty());
    assert_eq!(rules.general.ai_super_defense_frames, 50);
    assert_eq!(rules.general.iq_super_weapons, 4);
    assert!(
        rules
            .all_objects()
            .all(|ty| !ty.hover_pad && !ty.is_temple && !ty.is_plug)
    );
}

/// NPatch (NPExt bug-fix changelog item 9, issue #2935): a fully cloaked
/// candidate no longer draws `RandomRanged(0, best + 10)` against the real
/// candidates — the AI super weapon skips it outright, draws nothing for it,
/// and fires at nothing when only cloaked entries remain.
#[test]
fn npatch_rally_target_skips_fully_cloaked_entries() {
    let real = RallyEntry {
        candidate: true,
        value: 4,
        cell: (5, 6),
        in_playfield: true,
        cloaked: false,
    };
    let cloaked_high = RallyEntry {
        candidate: true,
        value: 9,
        cell: (7, 8),
        in_playfield: true,
        cloaked: true,
    };
    let cloaked_only = RallyEntry {
        candidate: true,
        value: 9,
        cell: (7, 8),
        in_playfield: true,
        cloaked: true,
    };
    for seed in [1u64, 0x5EED, 0xDEAD_BEEF] {
        let mut rng = SimRng::new(seed);
        assert_eq!(
            pick_best_rally_target(&[real, cloaked_high], &mut rng, false, true),
            (5, 6),
            "seed {seed}"
        );
    }
    let mut rng = SimRng::new(7);
    let before = rng.native_state_hex();
    assert_eq!(
        pick_best_rally_target(&[cloaked_only], &mut rng, false, true),
        NO_CELL
    );
    assert_eq!(
        rng.native_state_hex(),
        before,
        "a skipped entry draws nothing"
    );
}

/// AI_FindBestRallyTarget's pick among the enemy's `objects` (type, cell),
/// with the first `ai_best_rally_target` row's values, at Hard, in RA2 Mode
/// or not.
fn best_rally_pick(ra2: bool, objects: &[(&str, (u16, u16))]) -> (i16, i16) {
    let oracle = oracle();
    let mut rules = catalog_rules(
        &oracle,
        Some(&rows(&oracle, "ai_best_rally_target")[0]["values"]),
        "",
    );
    rules.set_ra2_for_test(ra2);
    let mut sim = Simulation::with_seed(5);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let computer = sim.interner.intern(COMPUTER);
    let enemy = sim.interner.intern(ENEMY);
    for id in [computer, enemy] {
        sim.houses
            .register(HouseState::new(id, 0, None, false, 0, 10));
    }
    sim.map.resolved_terrain = Some(test_grid(64, 64, test_terrain_cell));
    sim.set_playfield_bounds_for_test(Some(playfield(&oracle)));
    crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, "ai fire flat 64");
    // Each stands on the playfield, then moves to its cell.
    for (index, &(kind, (x, y))) in objects.iter().enumerate() {
        let id = sim
            .spawn_object_at_height(kind, ENEMY, 36 + 2 * index as u16, 30, 0, 0, &rules)
            .unwrap_or_else(|| panic!("{kind} stands"));
        let position = &mut sim.substrate.entities.get_mut(id).unwrap().position;
        position.set_rx_for_test(x);
        position.set_ry_for_test(y);
    }
    find_best_rally_target(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &mut sim.scenario_rng,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        computer,
        enemy,
        RallyLadder::BestRally,
    )
}

/// game.exe's AI_FindBestRallyTarget (`0x004F65A0`) values a naval yard as
/// a WarFactory (`0x004F672A`, no `Naval=` test) and an `[AI] BuildTech=`
/// building as any other (`0x004F67DB`, no TechCenter step): 70 against 4,
/// where gamemd gives 4 against 50.
#[test]
fn ra2_best_rally_target_values_naval_yards_and_no_tech_centres() {
    let objects = [("NAVALYARD", (31, 32)), ("TECH", (33, 30))];
    assert_eq!(best_rally_pick(false, &objects), (33, 30));
    assert_eq!(best_rally_pick(true, &objects), (31, 32));
}

/// game.exe's walk (`0x004F65A0`) has no playfield test: an enemy war
/// factory off the playfield keeps its value.
#[test]
fn ra2_best_rally_target_values_objects_off_the_playfield() {
    let objects = [("WEAP", (22, 22)), ("PLAIN", (31, 32))];
    assert_eq!(best_rally_pick(false, &objects), (31, 32));
    assert_eq!(best_rally_pick(true, &objects), (22, 22));
}

/// game.exe's AI_TryFireSW (`0x004F3910`) switches only on `Type=` 0, 2, 5
/// and 6: a charged PsychicDominator, SpyPlane, GeneticConverter or
/// PsychicReveal takes no arm.
#[test]
fn ra2_try_fire_has_no_arm_past_amer_para_drop() {
    let kinds = [
        "PsychicDominator",
        "SpyPlane",
        "GeneticConverter",
        "PsychicReveal",
    ];
    let mut extra = String::from("[SuperWeaponTypes]\n");
    for index in 0..kinds.len() {
        extra += &format!("{index}=SW{index}\n");
    }
    for (index, kind) in kinds.iter().enumerate() {
        extra += &format!("[SW{index}]\nType={kind}\n");
    }
    let oracle = oracle();
    let arms = [false, true].map(|ra2| {
        let mut rules = catalog_rules(&oracle, None, &extra);
        rules.set_ra2_for_test(ra2);
        let mut sim = Simulation::with_seed(5);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let computer = sim.interner.intern(COMPUTER);
        let enemy = sim.interner.intern(ENEMY);
        for id in [computer, enemy] {
            sim.houses
                .register(HouseState::new(id, 0, None, false, 0, 10));
        }
        sim.houses
            .get_mut(&computer)
            .unwrap()
            .set_enemy_house_for_test(Some(enemy));
        sim.map.resolved_terrain = Some(test_grid(64, 64, test_terrain_cell));
        sim.set_playfield_bounds_for_test(Some(playfield(&oracle)));
        crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, "ai fire flat 64");
        for index in 0..kinds.len() {
            crate::sim::superweapon::chronosphere_tests::charge_super(
                &mut sim,
                computer,
                &format!("SW{index}"),
            );
        }
        AI_FIRE_LOG.set(Some(Vec::new()));
        try_fire(
            &mut sim,
            &rules,
            computer,
            None,
            &mut FrameEffects::default(),
        );
        AI_FIRE_LOG
            .take()
            .unwrap()
            .into_iter()
            .filter(|event| !matches!(event, AiFireEvent::TryFire))
            .count()
    });
    assert!(arms[0] >= kinds.len(), "gamemd takes an arm for each");
    assert_eq!(arms[1], 0);
}

#[test]
fn a_staging_order_holds_only_the_first_available_converter() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::commander_state::{LastOrder, STAGE_MUTATION};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::superweapon::chronosphere_tests::charge_super;

    let rules = catalog_rules(oracle(), None, concat!(
        "[SuperWeaponTypes]\n0=FIRST\n1=SECOND\n",
        "[FIRST]\nType=GeneticConverter\n[SECOND]\nType=GeneticConverter\n",
    ));
    let mut sim = Simulation::with_seed(5);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern(COMPUTER);
    let house = sim.houses.register(HouseState::new(owner, 0, None, false, 0, 10));
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    house.vera_commander_mut().unwrap().army.orders.insert(1, LastOrder {
        kind: STAGE_MUTATION, frame: 0, target: 0,
    });
    let first = charge_super(&mut sim, owner, "FIRST");
    let second = charge_super(&mut sim, owner, "SECOND");
    let fire = |sim: &mut Simulation| {
        AI_FIRE_LOG.set(Some(Vec::new()));
        try_fire(sim, &rules, owner, None, &mut FrameEffects::default());
        AI_FIRE_LOG.take().unwrap().into_iter().filter_map(|event| match event {
            AiFireEvent::TailArm(AiFireArm::GeneticMutator, id) => Some(id),
            _ => None,
        }).collect::<Vec<_>>()
    };
    let mut playback = sim.clone();
    sim.begin_action_capture().unwrap();
    playback.play_computer_inputs().unwrap();
    assert_eq!(fire(&mut sim), [second]);
    let recorded = sim.take_frame_actions().computers;
    assert_eq!(recorded.len(), 1);
    playback.queue_computer_inputs(&recorded).unwrap();
    assert_eq!(fire(&mut playback), [second]);
    playback.check_computer_inputs().unwrap();

    // Earlier recordings reserved both weapons for the same gathering order.
    for weapon in [first, second] {
        assert!(sim.computer_inputs.hold_converter(owner, weapon, true));
    }
    let earlier = sim.take_frame_actions().computers;
    assert_eq!(earlier.len(), 2);
    playback.queue_computer_inputs(&earlier).unwrap();
    assert!(fire(&mut playback).is_empty());
    playback.check_computer_inputs().unwrap();
    assert_eq!(fire(&mut playback), [first, second]);

    sim.houses.get_mut(&owner).unwrap().vera_commander_mut().unwrap().army.orders.clear();
    assert_eq!(fire(&mut sim), [first, second]);
}

/// VERA's Tiberian Sun Ion Cannon (`Type=IonCannon`, docs/en/ts-ion-cannon.md)
/// is a type neither game.exe nor gamemd has: RA2 Mode's computers keep
/// firing it, as game.exe's switch leaves only the original types out.
#[test]
fn ra2_mode_keeps_veras_ion_cannon_arm() {
    for ra2 in [false, true] {
        assert_eq!(
            AiFireArm::of(SuperWeaponKind::IonCannon, false, ra2),
            AiFireArm::IonCannon,
            "RA2 Mode {ra2}"
        );
    }
    assert_eq!(
        AiFireArm::of(SuperWeaponKind::PsychicDominator, false, true),
        AiFireArm::None
    );
}
