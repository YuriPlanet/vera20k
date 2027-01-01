//! Replay of `tools/spatial_oracle/harvest_field.json`: every original row
//! of the ore field runs against the Rust owners — `CellClass::Reduce_Tiberium`
//! (`tiberium::reduce_tiberium`), the Foot tiberium search
//! (`miner::ore_scan`), `UnitClass::Harvest_Ore_Tick` and Mission_Harvest
//! states 0/1 (`miner::miner_system`) — on the refinery_dock scene (a War
//! Miner and a 4x3 DockUnload refinery at NW (6, 9)) with the row's ore and
//! gem overlays.
//!
//! The Scenario RNG is seeded as the oracle seeds it (the original seeder,
//! `SimRng::new`), so the spread-queue priorities, the Rate epilogue's draw
//! and the RNG cursors compare exactly.
//!
//! Compared per row: the returned value (removed amount, found cell, search
//! answer, tick answer, dispatch delay); each row cell's overlay, density and
//! LandType; the spread queue entries with their priorities; the RNG
//! cursors; the Can_Reach_Zone arguments (`ore_scan::harvest_reach`); and for
//! the miner its NavCom, Harvest cursor, archive target, Unit+0x6D2,
//! StageClass, cargo, the house's +0x242 byte and, for the Chrono Miner rows,
//! the active locomotor.
//!
//! Not compared: the per-probe Can_Reach_Zone call list (the oracle observes
//! it), and the rows listed in `SKIPPED`.

use super::refinery_dock_oracle_tests::{Scene, cell, scene_with};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::miner::MinerState;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::rng::SimRng;
use crate::sim::tiberium::test_support;
use crate::sim::vision_fixtures::FogStateFixtures;
use serde_json::Value;

/// Rows whose supplied answers the Rust scene does not reproduce.
const SKIPPED: &[&str] = &[
    // A supplied Can_Reach_Zone refusal for one open cell: the scene's zones
    // come from its terrain, where the cell is reachable.
    "scan_unreachable_skipped",
    // A type without `Harvester=` carries no Miner component, so the Harvest
    // dispatch (and its ore tick) never reaches it: the native 450-frame
    // non-harvester hold (`0x0073E62F`) is the dispatcher's gate.
    "tick_not_harvester",
];

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/harvest_field.json")
}

/// The refinery_dock rules with the row's `SpreadPercentage=` and
/// `Harvester=`, the stock overlay list and the row's `[General]` values.
fn rules_for(input: &Value) -> (RuleSet, IniFile) {
    rules_for_with(input, |_, _| {})
}

/// [`rules_for`] with `edit` applied to the rules text before the overlay
/// and land sections are appended.
fn rules_for_with(
    input: &Value,
    edit: impl FnOnce(&mut String, &mut IniFile),
) -> (RuleSet, IniFile) {
    let percentage = input["spread_percentage"].as_f64().unwrap_or(0.1);
    let mut text = super::refinery_dock_oracle_tests::RULES
        .replace(
            "[Riparius]\nImage=1\nValue=25\n",
            &format!("[Riparius]\nImage=1\nValue=25\nSpreadPercentage={percentage}\n"),
        )
        .replace(
            "[Cruentus]\nImage=2\nValue=50\n",
            &format!("[Cruentus]\nImage=2\nValue=50\nSpreadPercentage={percentage}\n"),
        );
    if input["harvester"] == false {
        text = text.replacen("Harvester=yes", "Harvester=no", 1);
    }
    if input["cmin"] == true {
        // cmin_dock's Chrono Miner (a Teleport locomotor) and its twin.
        text = text.replacen("1=MTNK\n", "1=MTNK\n2=CMIN\n3=CTNK\n", 1);
        text.push_str(super::cmin_dock_oracle_tests::CMIN);
    }
    let mut art = IniFile::from_str(
        "[GAREFN]\nFoundation=4x3\nQueueingCell=4,1\n[GAREFX]\nFoundation=4x3\nQueueingCell=4,1\n[GAOREP]\nFoundation=2x2\n",
    );
    edit(&mut text, &mut art);
    let overlays = test_support::tiberium_rules_text();
    let mut overlays = overlays[overlays.find("[OverlayTypes]").unwrap()..].to_owned();
    // Complete the stock ordinal table through image4 without changing the
    // common two-type fixture used by unrelated tests. Native reader range:
    // TiberiumClass::ReadINI721C5C..721CD6; live controls are in harvest_field.py.
    let mut extra_entries = String::new();
    let mut extra_tiberium = Vec::new();
    for raw_key in 125..=169 {
        let name = match raw_key {
            130..=149 => format!("TIB2_{:02}", raw_key - 129),
            150..=169 => format!("TIB3_{:02}", raw_key - 149),
            _ => format!("FILL{raw_key:03}"),
        };
        extra_entries.push_str(&format!("{raw_key}={name}\n"));
        if name.starts_with("TIB") {
            extra_tiberium.push(name);
        }
    }
    // Extend the list rather than creating a second OverlayTypes section.
    let list_end = overlays.find("\n[").unwrap();
    overlays.insert_str(list_end + 1, &extra_entries);
    text.push_str(&overlays);
    for name in extra_tiberium {
        text.push_str(&format!("[{name}]\nTiberium=yes\nLand=Tiberium\n"));
    }
    for land in LandType::ALL.iter().take(9) {
        text.push_str(&format!(
            "[{}]\nFoot=100%\nTrack=100%\nWheel=100%\nBuildable=yes\n",
            land.section_name()
        ));
    }
    let text = first_sections_only(&text);
    // Scenes share a few rules and ART texts; each is parsed once.
    let key = ("harvest scene rules", text.clone(), art.content_hash());
    let (rules, ini) = crate::test_fixture::once_per_process(key, || {
        let ini = IniFile::from_str(&text);
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        Some((rules, ini))
    })
    .unwrap();
    let mut rules = rules.with_fresh_serial();
    rules.general.tiberium_short_scan = input["short_scan"].as_i64().unwrap_or(6 * 256) as i32;
    rules.general.tiberium_long_scan = input["long_scan"].as_i64().unwrap_or(48 * 256) as i32;
    rules.general.harvester_load_rate = input["load_rate"].as_i64().unwrap_or(2) as i32;
    (rules, ini)
}

/// The overlay registry of the scene's rules: the stock list
/// (`test_support::tiberium_rules_text`) with the scene's land rows, so a
/// recalculated ore cell carries its `[Tiberium]` speed row.
pub(super) fn registry() -> &'static crate::rules::overlay_types::OverlayTypeRegistry {
    static REGISTRY: std::sync::OnceLock<crate::rules::overlay_types::OverlayTypeRegistry> =
        std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
            &rules_for(&serde_json::json!({})).1,
            None,
        )
    })
}

/// The overlay name for a row cell's `(tiberium, variant)`.
fn overlay_name(kind: u64, variant: u64) -> String {
    match kind {
        0 => format!("TIB{:02}", variant + 1),
        1 => format!("GEM{:02}", variant + 1),
        2 => format!("TIB2_{:02}", variant + 1),
        3 => format!("TIB3_{:02}", variant + 1),
        other => panic!("tiberium {other}"),
    }
}

/// The scene with the row's prestate: no radio contact unless the row says
/// so, its ore cells (LandType recomputed), the queues sized on the oracle's
/// 16x16 MapSize, the archive, Unit+0x6D2 and the Scenario RNG seed.
pub(super) fn row_scene(input: &Value) -> Scene {
    row_scene_with(input, |_, _| {})
}

/// [`row_scene`] on rules whose text `edit` extends (more types).
/// `text` with only the first section of each name. The scenes were checked
/// against native runs with each name's first section in force; `IniFile`
/// resolves a repeated name through gamemd's CRC lookup (#2732), which can
/// pick a later one, such as the later land sections a scene's edit precedes.
fn first_sections_only(text: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut keep = true;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if let Some(name) = line
            .trim()
            .strip_prefix('[')
            .and_then(|l| l.strip_suffix(']'))
        {
            keep = seen.insert(name.to_owned());
        }
        if keep {
            out.push_str(line);
        }
    }
    out
}

pub(super) fn row_scene_with(input: &Value, edit: impl FnOnce(&mut String, &mut IniFile)) -> Scene {
    let mut input = input.clone();
    if input.get("linked").is_none() {
        input["linked"] = false.into();
    }
    // Every row's miner stands off the refinery foundations, so it
    // Unlimbos on its own cell: the scan's Can_Enter_Cell reads raw
    // occupation, which a relocated spawn would leave on the spawn cell.
    if input.get("unlimbo_at_cell").is_none() {
        input["unlimbo_at_cell"] = true.into();
    }
    let (rules, ini) = rules_for_with(&input, edit);
    let cmin = input["cmin"] == true;
    let mut s = if cmin {
        let mut s = scene_with(
            &super::cmin_dock_oracle_tests::cmin_base_input(&input),
            rules,
            &ini,
        );
        super::cmin_dock_oracle_tests::dress_cmin(&mut s, &input);
        s
    } else {
        scene_with(&input, rules, &ini)
    };
    // Other objects on the row's cells, before the ore lands on them: an
    // allied Unit standing there (Unlimbo lists it and sets its vehicle
    // bit), or only the raw vehicle bit (`+0x124` 0x20), as a Drive holding
    // the cell as its next one.
    for at in input["units"].as_array().into_iter().flatten() {
        let (x, y) = cell(at);
        s.sim
            .spawn_object("MTNK", "Americans", x, y, 0, &s.rules)
            .expect("standing unit");
    }
    for at in input["reserved"].as_array().into_iter().flatten() {
        let (x, y) = cell(at);
        s.sim.substrate.raw_cell_occupation.mark_ground(x, y, 0x20);
    }
    let registry = registry();
    for ore in input["ore"].as_array().unwrap() {
        let at = (
            ore[0].as_u64().unwrap() as u16,
            ore[1].as_u64().unwrap() as u16,
        );
        let id = registry
            .id_for_name(&overlay_name(
                ore[2].as_u64().unwrap(),
                ore[3].as_u64().unwrap(),
            ))
            .unwrap();
        let grid = s.sim.map.overlay_grid.as_mut().unwrap();
        grid.place_overlay(at.0, at.1, id, ore[4].as_u64().unwrap() as u8);
        grid.recalculate_runtime_cell(s.sim.map.resolved_terrain.as_mut().unwrap(), registry, at);
    }
    let frame = s.sim.session.binary_frame();
    s.sim.ore_growth_state = OreGrowthState::new(33, 33);
    s.sim
        .ore_growth_state
        .reset_native_tiberium_classes_for_rect((16, 16), 4, frame);
    for queued in input["spread_queued"].as_array().into_iter().flatten() {
        s.sim
            .ore_growth_state
            .mark_native_spread_bitmap_for_tests(0, cell(queued));
    }
    s.sim
        .ore_growth_config
        .set_spreads_for_test(input["spreads"] != false);
    {
        let entity = s.sim.substrate.entities.get_mut(s.miner).unwrap();
        if let Some(archive) = input.get("archive").filter(|a| !a.is_null()) {
            let (x, y) = cell(archive);
            entity.set_archive_target(Some(TargetKind::Cell(x, y)));
        }
    }
    s.sim.substrate.update_miner(s.miner, |record| {
        record.set_harvesting_for_test(input["harvesting"] == true);
    });
    s.sim.scenario_rng = SimRng::new(input["seed"].as_u64().unwrap_or(1));
    if let Some(owned) = input["owned_by_current_house"].as_bool() {
        s.sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_game_mode(
                input["game_mode"].as_i64().unwrap() as i32,
            ),
        );
        let current = s.sim.substrate.entities.get(s.miner).unwrap().owner();
        s.sim.session.set_current_house_for_test(Some(current));
        s.sim
            .substrate
            .entities
            .get_mut(s.miner)
            .unwrap()
            .seldom
            .discovery
            .set_owned_by_current_house_for_test(owned);
        s.sim.fog = crate::sim::vision::FogState::new(33, 33);
        s.sim.fog.reveal_cells_for_owner(
            current,
            input["mapped"].as_array().into_iter().flatten().map(cell),
        );
        for level in input["levels"].as_array().into_iter().flatten() {
            let (x, y) = cell(level);
            s.sim
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap()
                .level = level[2].as_u64().unwrap() as u8;
        }
    }
    s
}

/// One row cell as the oracle records it: overlay ordinal (-1 when clear),
/// density byte and LandType.
fn cell_state(s: &Scene, at: (u16, u16)) -> Value {
    let overlay = s.sim.map.overlay_grid.as_ref().unwrap().cell(at.0, at.1);
    let land = s
        .sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cell(at.0, at.1)
        .unwrap()
        .land_type;
    serde_json::json!([
        overlay.overlay_id.map_or(-1, i64::from),
        overlay.overlay_data,
        land
    ])
}

/// Every compared field, in the oracle's names.
pub(super) fn compare_state(s: &Scene, row: &Value, context: &str) {
    let native = &row["state"];
    for ore in row["input"]["ore"].as_array().unwrap() {
        let at = (
            ore[0].as_u64().unwrap() as u16,
            ore[1].as_u64().unwrap() as u16,
        );
        let key = format!("{},{}", at.0, at.1);
        assert_eq!(
            cell_state(s, at),
            native["cells"][&key],
            "{context}: cell {key}"
        );
    }
    let classes = &s.sim.ore_growth_state.native_tiberium_state().classes;
    for (index, heap) in native["spread"].as_array().unwrap().iter().enumerate() {
        let mut expected: Vec<(u16, u16, u32)> = heap
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry[0][0].as_u64().unwrap() as u16,
                    entry[0][1].as_u64().unwrap() as u16,
                    (entry[1].as_f64().unwrap() as f32).to_bits(),
                )
            })
            .collect();
        let mut actual: Vec<(u16, u16, u32)> = classes[index]
            .spread
            .iter_heap()
            .map(|entry| (entry.rx, entry.ry, entry.priority_bits))
            .collect();
        expected.sort_unstable();
        actual.sort_unstable();
        assert_eq!(actual, expected, "{context}: spread queue {index}");
    }
    let view = s.sim.scenario_rng.logical_view();
    assert_eq!(
        serde_json::json!([view.index_a, view.index_b]),
        native["random_indices"],
        "{context}: Scenario RNG cursors"
    );
    let entity = s.sim.substrate.entities.get(s.miner).unwrap();
    let nav = match entity.navigation.nav_com() {
        Some(NavTargetRef::Cell { rx, ry }) => serde_json::json!([rx, ry]),
        None => Value::Null,
        Some(other) => panic!("{context}: NavCom {other:?}"),
    };
    assert_eq!(nav, native["miner_nav"], "{context}: NavCom");
    let archive = match entity.archive_target() {
        Some(TargetKind::Cell(x, y)) => serde_json::json!([x, y]),
        None => Value::Null,
        Some(other) => panic!("{context}: archive {other:?}"),
    };
    assert_eq!(archive, native["archive"], "{context}: ArchiveTarget");
    let stage = s.sim.substrate.entities.stage(entity.stable_id()).unwrap();
    assert_eq!(
        serde_json::json!([
            stage.value(),
            stage.timer().start_frame(),
            stage.timer().duration(),
            stage.rate()
        ]),
        native["stage"],
        "{context}: StageClass"
    );
    assert_eq!(
        u64::from(
            s.sim
                .miner_of(entity)
                .is_some_and(|miner| miner.harvesting())
        ),
        native["harvesting"].as_u64().unwrap(),
        "{context}: Unit+0x6D2"
    );
    let count = |slot| {
        s.sim
            .miner_of(entity)
            .into_iter()
            .flat_map(|miner| miner.cargo())
            .filter(|bale| usize::from(bale.tiberium_type.0) == slot)
            .count() as f64
    };
    let storage = native["storage"].as_array().unwrap();
    for slot in 0..4 {
        assert_eq!(
            count(slot),
            storage[slot].as_f64().unwrap(),
            "{context}: native slot{slot}"
        );
    }
    let owner = s.sim.interner.get("Americans").unwrap();
    assert_eq!(
        u64::from(s.sim.houses[&owner].harvester_no_ore()),
        native["house_no_ore"].as_u64().unwrap(),
        "{context}: House+0x242"
    );
}

fn rows<'a>(corpus: &'a Value, group: &str) -> impl Iterator<Item = (&'a Value, String)> {
    corpus[group]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row, row["input"]["name"].as_str().unwrap().to_string()))
        .filter(|(_, name)| !SKIPPED.contains(&name.as_str()))
}

#[test]
fn reduce_tiberium_matches_the_original_cell_reduction() {
    let corpus = corpus();
    for (row, context) in rows(&corpus, "reduce") {
        let input = &row["input"];
        let mut s = row_scene(input);
        let at = cell(&input["cell"]);
        let outcome = crate::sim::world::Simulation::reduce_tiberium_at_with_native_context(
            &s.sim.terrain_objects,
            &s.sim.ore_growth_config,
            &mut s.sim.ore_growth_state,
            &s.sim.session,
            &mut s.sim.scenario_rng,
            &s.sim.substrate,
            &mut s.sim.map.resolved_terrain,
            &mut s.sim.map.overlay_grid,
            &mut s.sim.dirty_cells,
            at,
            input["amount"].as_i64().unwrap() as i32,
            &s.rules,
            Some(registry()),
        )
        .unwrap();
        assert_eq!(
            u64::from(outcome.removed_amount),
            row["removed"].as_u64().unwrap(),
            "{context}: removed"
        );
        compare_state(&s, row, &context);
    }
}

/// The Can_Reach_Zone arguments the oracle records on every probe of a row
/// (source cell, MovementZone, ShouldBeOnBridge, destination bridge, fringe)
/// against the request the Rust scan derives, taken before the row runs.
fn compare_reach(s: &Scene, row: &Value, context: &str) {
    let Some(native) = row["reach_args"].as_array().and_then(|args| args.first()) else {
        return;
    };
    let reach = crate::sim::miner::ore_scan::harvest_reach(
        &s.sim.substrate.entities,
        &s.sim.interner,
        s.sim.map.resolved_terrain.as_ref(),
        &s.rules,
        s.miner,
    )
    .expect("reach request");
    let rust = serde_json::json!([
        [reach.source.0, reach.source.1],
        reach.movement_zone.map_or(-1, |zone| zone as i32),
        u8::from(reach.source_on_bridge),
        0,
        0
    ]);
    assert_eq!(&rust, native, "{context}: Can_Reach_Zone arguments");
}

#[test]
fn scan_for_tiberium_matches_the_original_ring_scan() {
    let corpus = corpus();
    for (row, context) in rows(&corpus, "scan") {
        let input = &row["input"];
        let s = row_scene(input);
        compare_reach(&s, row, &context);
        let found = crate::sim::miner::ore_scan::scan_for_tiberium(
            s.sim.playfield_bounds(),
            s.sim.playfield_size_height(),
            &s.sim.substrate.occupancy,
            &s.sim.substrate.raw_cell_occupation,
            &s.sim.substrate.entities,
            &s.sim.substrate.slave_managers,
            &s.sim.interner,
            &s.sim.terrain_objects,
            &s.sim.session,
            &s.sim.debug_tools,
            &s.sim.object_placement_scope,
            &s.sim.fog,
            &s.sim.house_alliances,
            &*s.sim.team_script_vm,
            &s.sim.houses,
            &s.sim.map,
            &s.sim.ares_firestorm,
            &s.rules,
            Some(registry()),
            crate::sim::miner::ore_scan::HarvestField::Ore,
            s.miner,
            input["range"].as_i64().unwrap() as i32,
        )
        .unwrap();
        let found = found.map_or(serde_json::json!([0, 0]), |(x, y)| {
            serde_json::json!([x, y])
        });
        assert_eq!(found, row["found"], "{context}: found cell");
        compare_state(&s, row, &context);
    }
}

#[test]
fn search_for_tiberium_matches_the_original_search_and_move() {
    let corpus = corpus();
    for (row, context) in rows(&corpus, "search") {
        let input = &row["input"];
        let mut s = row_scene(input);
        compare_reach(&s, row, &context);
        let ok = crate::sim::miner::ore_scan::search_for_tiberium_and_move_for_test(
            &mut s.sim,
            &s.rules,
            Some(registry()),
            s.miner,
            input["range"].as_i64().unwrap() as i32,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        assert_eq!(
            u64::from(ok),
            row["ok"].as_u64().unwrap(),
            "{context}: answer"
        );
        compare_state(&s, row, &context);
    }
}

#[test]
fn harvest_ore_tick_matches_the_original_tick() {
    let corpus = corpus();
    for (row, context) in rows(&corpus, "ore_tick") {
        let input = &row["input"];
        let mut s = row_scene(input);
        let ok = crate::sim::miner::miner_system::harvest_ore_tick_for_test(
            &mut s.sim.substrate,
            &s.sim.interner,
            &s.sim.terrain_objects,
            &s.sim.ore_growth_config,
            &mut s.sim.ore_growth_state,
            &s.sim.session,
            &mut s.sim.scenario_rng,
            &mut s.sim.map.resolved_terrain,
            &mut s.sim.map.overlay_grid,
            &mut s.sim.dirty_cells,
            &s.rules,
            Some(registry()),
            s.miner,
            &crate::sim::world::gated::DebugTools::default(),
        );
        assert_eq!(
            u64::from(ok),
            row["ok"].as_u64().unwrap(),
            "{context}: answer"
        );
        compare_state(&s, row, &context);
    }
}

/// Infinite Ore fills the hold from a live cell without lowering its density,
/// and a density-0 cell still yields nothing because the ordinary path clears
/// it without a bale.
#[test]
fn infinite_ore_fills_the_hold_without_lowering_the_cell() {
    use crate::sim::cheats::CheatFlags;
    let corpus = corpus();
    let mut tools = crate::sim::world::gated::DebugTools::default();
    tools.set_cheat_flags_for_test(CheatFlags {
        infinite_ore: true,
        ..Default::default()
    });
    let mut harvested = None;
    for (row, context) in rows(&corpus, "ore_tick") {
        let mut s = row_scene(&row["input"]);
        let id = s.miner;
        let Some(entity) = s.sim.substrate.entities.get(id) else {
            continue;
        };
        let cell = (entity.position.rx(), entity.position.ry());
        let density = {
            let Some(grid) = s.sim.map.overlay_grid.as_ref() else {
                continue;
            };
            match crate::sim::tiberium::tiberium_cell_view(
                grid,
                registry(),
                &s.rules.tiberium_types,
                cell,
            ) {
                Ok(Some(view)) if view.overlay_data > 0 => view.overlay_data,
                _ => continue,
            }
        };
        let before = s.sim.miner(id).unwrap().cargo().len();
        let ok = crate::sim::miner::miner_system::harvest_ore_tick_for_test(
            &mut s.sim.substrate,
            &s.sim.interner,
            &s.sim.terrain_objects,
            &s.sim.ore_growth_config,
            &mut s.sim.ore_growth_state,
            &s.sim.session,
            &mut s.sim.scenario_rng,
            &mut s.sim.map.resolved_terrain,
            &mut s.sim.map.overlay_grid,
            &mut s.sim.dirty_cells,
            &s.rules,
            Some(registry()),
            id,
            &tools,
        );
        if !ok {
            continue;
        }
        assert_eq!(
            s.sim.miner(id).unwrap().cargo().len(),
            before + 1,
            "{context}: one bale"
        );
        let after = {
            let grid = s.sim.map.overlay_grid.as_ref().unwrap();
            crate::sim::tiberium::tiberium_cell_view(
                grid,
                registry(),
                &s.rules.tiberium_types,
                cell,
            )
            .unwrap()
            .unwrap()
        };
        assert_eq!(after.overlay_data, density, "{context}: density unchanged");

        let mut zero = row_scene(&row["input"]);
        zero.sim
            .map
            .overlay_grid
            .as_mut()
            .unwrap()
            .set_overlay_data(cell.0, cell.1, 0);
        let before = zero.sim.miner(id).unwrap().cargo().len();
        let ok = crate::sim::miner::miner_system::harvest_ore_tick_for_test(
            &mut zero.sim.substrate,
            &zero.sim.interner,
            &zero.sim.terrain_objects,
            &zero.sim.ore_growth_config,
            &mut zero.sim.ore_growth_state,
            &zero.sim.session,
            &mut zero.sim.scenario_rng,
            &mut zero.sim.map.resolved_terrain,
            &mut zero.sim.map.overlay_grid,
            &mut zero.sim.dirty_cells,
            &zero.rules,
            Some(registry()),
            id,
            &tools,
        );
        assert!(!ok, "{context}: an empty cell yields no bale");
        assert_eq!(zero.sim.miner(id).unwrap().cargo().len(), before);
        harvested = Some(context);
        break;
    }
    assert!(
        harvested.is_some(),
        "no ore_tick row harvested under infinite ore"
    );
}

#[test]
fn mission_harvest_states_zero_and_one_match_the_original_dispatch() {
    let corpus = corpus();
    for (row, context) in rows(&corpus, "harvest") {
        let mut s = row_scene(&row["input"]);
        replay_harvest(&mut s, row, &context);
    }
}

/// RA2 Mode's Mission_Harvest scans `[AI] TiberiumFarScan=` in state 0 and
/// `TiberiumNearScan=` in state 1 (game.exe `0x0070270C`, `0x00702988..`),
/// never the `[General]` radii: native rows that find ore within their
/// radii replay with those radii in the `[AI]` fields and none in
/// `[General]`.
#[test]
fn ra2_mission_harvest_scans_the_ai_sections_radii() {
    let corpus = corpus();
    for name in ["s0_ore_nearby", "s1_depleted_hop"] {
        let (row, context) = rows(&corpus, "harvest")
            .find(|(_, row_name)| row_name == name)
            .unwrap();
        let mut s = row_scene(&row["input"]);
        s.rules.set_ra2_for_test(true);
        s.rules.tiberium_far_scan = std::mem::take(&mut s.rules.general.tiberium_long_scan);
        s.rules.tiberium_near_scan = std::mem::take(&mut s.rules.general.tiberium_short_scan);
        replay_harvest(&mut s, row, &context);
    }
}

/// Dispatches the row's Mission_Harvest once on `s` and compares the result.
fn replay_harvest(s: &mut Scene, row: &Value, context: &str) {
    let input = &row["input"];
    compare_reach(s, row, context);
    let frame = s.sim.session.binary_frame();
    crate::sim::world::dispatch_foot_mission(
        &mut s.sim,
        s.miner,
        &s.rules,
        &mut crate::sim::world::ObjectAiCtx {
            overlay_registry: Some(registry()),
            ..Default::default()
        },
    )
    .unwrap();
    let (entity, hot) = s.sim.substrate.entities.get_with_hot(s.miner).unwrap();
    let timer = hot.mission().dispatch_timer();
    assert_eq!(
        timer.start_frame(),
        frame as i32,
        "{context}: epilogue frame"
    );
    assert_eq!(
        i64::from(timer.delay()),
        row["delay"].as_i64().unwrap(),
        "{context}: delay"
    );
    let status = entity
        .miner_state(s.sim.miner_of(entity), hot.mission())
        .map(MinerState::cursor);
    assert_eq!(
        status.map(u64::from),
        row["state"]["miner_status"].as_u64(),
        "{context}: Harvest cursor"
    );
    if input["cmin"] == true {
        // The Unit setter's NULL destination on a Teleporter piggybacks
        // a Drive over the Teleport (the oracle's `begin_piggyback`).
        let piggybacked = input["loco"] == "drive_piggy"
            || row["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event[0] == "begin_piggyback");
        assert_eq!(
            entity.locomotor.as_ref().unwrap().active_kind()
                == crate::rules::locomotor_type::LocomotorKind::Drive,
            piggybacked,
            "{context}: active locomotor"
        );
    }
    compare_state(s, row, context);
}

#[test]
fn campaign_player_scan_rejects_unexplored_ore() {
    let mut scene = row_scene(&serde_json::json!({
        "name": "campaign_hidden_ore",
        "game_mode": 0,
        "mission": "harvest",
        "miner_cell": [15, 15],
        "ore": [[16, 15, 0, 0, 5]],
    }));
    let owner = scene
        .sim
        .substrate
        .entities
        .get(scene.miner)
        .unwrap()
        .owner();
    scene.sim.session.set_current_house_for_test(Some(owner));
    // The native control supplies Techno+41A=1 independently of House+1EC.
    scene
        .sim
        .substrate
        .entities
        .get_mut(scene.miner)
        .unwrap()
        .seldom
        .discovery
        .set_owned_by_current_house_for_test(true);
    scene.sim.fog = crate::sim::vision::FogState::new(33, 33);
    assert!(crate::sim::vision::cell_is_shrouded(
        &scene.sim.fog,
        &crate::map::resolved_terrain::NativeCellQuery::canonical(
            scene.sim.map.resolved_terrain.as_ref().unwrap()
        ),
        owner,
        (16, 15),
    ));
    assert_eq!(
        crate::sim::miner::ore_scan::scan_for_tiberium(
            scene.sim.playfield_bounds(),
            scene.sim.playfield_size_height(),
            &scene.sim.substrate.occupancy,
            &scene.sim.substrate.raw_cell_occupation,
            &scene.sim.substrate.entities,
            &scene.sim.substrate.slave_managers,
            &scene.sim.interner,
            &scene.sim.terrain_objects,
            &scene.sim.session,
            &scene.sim.debug_tools,
            &scene.sim.object_placement_scope,
            &scene.sim.fog,
            &scene.sim.house_alliances,
            &*scene.sim.team_script_vm,
            &scene.sim.houses,
            &scene.sim.map,
            &scene.sim.ares_firestorm,
            &scene.rules,
            Some(registry()),
            crate::sim::miner::ore_scan::HarvestField::Ore,
            scene.miner,
            6,
        )
        .unwrap(),
        None,
        "the native campaign scan rejects the only hidden candidate"
    );
}
