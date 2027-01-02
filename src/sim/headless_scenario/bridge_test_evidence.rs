//! Terrain/navigation evidence and snapshot restoration shared by physical bridge witnesses.
//! Its scenes have no module and no VERA AI house, and load without them ([`super::driverless`]).
use super::driverless::{HeadlessScenario, SIM_TICK_MS};
use crate::rules::terrain_rules::LandType;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::world::Simulation;
use serde_json::{Value, json};

pub fn navigation_snapshot(
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    tick: u64,
    name: &str,
    points: impl IntoIterator<Item = (u16, u16)>,
) -> Value {
    let zones = zone_grid.unwrap();
    let mut copied = zones.clone();
    let base = copied.base_topology_mut_for_test();
    let terrain = resolved_terrain.unwrap();
    let bridges = bridge_state.unwrap();
    let hierarchy = zones
        .hierarchy_for(crate::rules::locomotor_type::MovementZone::Normal)
        .unwrap();
    let side = usize::from(zones.width()) + 1;
    let graphs: Vec<_> = (0..3)
        .map(|level| {
            let graph = hierarchy.level(level).unwrap();
            let records: Vec<_> =
                (0..graph.record_slot_count())
                    .map(|index| {
                        graph.record(index as crate::sim::pathfinding::zone::ZoneId).map_or(Value::Null, |record| {
                let edges: Vec<_> = graph.edges(index as crate::sim::pathfinding::zone::ZoneId).iter()
                    .map(|edge| [u32::from(edge.neighbor), u32::from(edge.flag)]).collect();
                json!({"parent":record.parent,"zone_type":record.zone_type,"edges":edges})
            })
                    })
                    .collect();
            let padding: Vec<_> = (0..side * side)
                .filter(|index| {
                    index % side >= usize::from(zones.width())
                        || index / side >= usize::from(zones.height())
                })
                .map(|index| graph.native_padding_zone(index))
                .collect();
            json!({"ids":graph.cell_zone_ids(),"padding_ids":padding,"records":records})
        })
        .collect();
    let records: Vec<_> = zones
        .bridge_records()
        .iter()
        .map(|r| {
            json!({
                "a": r.endpoint_a, "b": r.endpoint_b, "active": r.active,
                "kind": if r.is_high() { 0 } else { 1 },
            })
        })
        .collect();
    let mut points: std::collections::BTreeSet<_> = points.into_iter().collect();
    for r in zones.bridge_records() {
        points.extend([r.endpoint_a, r.endpoint_b]);
    }
    let cells: Vec<_> = points.into_iter().filter_map(|(x,y)| {
        let c = terrain.cell(x,y)?;
        let index = usize::from(y) * usize::from(zones.width()) + usize::from(x);
        let cluster = *base.zone_ids().get(index)?;
        Some(json!({
            "coord": [x,y], "level": c.level, "slope": c.slope_type,
            "zone_type": c.zone_type, "land": c.land_type,
            "tile": c.final_tile_index, "subtile": c.final_sub_tile,
            "bridge_flags": c.bridge_facts.raw_flags,
            "overlay": overlays.unwrap().cell(x, y).overlay_id,
            "cached_class": base.movement_classes()[index], "cached_height": base.levels()[index],
            "base_id": cluster, "raw_row7": base.raw_zone_ids_by_row()[7].get(cluster as usize),
        }))
    }).collect();
    json!({
        "name": name,
        "origin": {"boundary":name,"tick":tick,"binary_frame":binary_frame},
        "width": zones.width(), "height": zones.height(),
        "native_size": base.native_bridge_source_size(),
        "classes": base.movement_classes(), "levels": base.levels(), "records": records,
        "graphs": graphs,
        "live_cell_levels": terrain.cells().iter().map(|cell| cell.level).collect::<Vec<_>>(),
        "live_cell_slopes": terrain.cells().iter().map(|cell| cell.slope_type).collect::<Vec<_>>(),
        "live_cell_allocated": terrain.cells().iter().map(|cell| {
            terrain.native_fixed_cell_index(cell.rx as i16, cell.ry as i16).is_some()
        }).collect::<Vec<_>>(),
        "records_match_bridge_authority": zones.bridge_records() == bridges.endpoint_records(),
        "bridge_authority_records": bridges.endpoint_records(),
        "rust": {"base_ids":base.zone_ids(),"raw_rows":base.raw_zone_ids_by_row(),
            "zone_count":base.raw_zone_ids_by_row()[0].len().saturating_sub(1)},
        "cells": cells,
        "dummy": format!("{:?}", terrain.shared_cell_dummy().snapshot()),
    })
}

pub fn restored_retail(
    scenario: &HeadlessScenario,
    pristine: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    bytes: &[u8],
) -> Simulation {
    use crate::sim::snapshot::GameSnapshot;
    let live = scenario.sim();
    let resources = &scenario.runtime.resources;
    let mut restored = GameSnapshot::load_validated(
        bytes,
        scenario.map.ini.content_hash(),
        resources.rules.simulation_config_hash(),
        live.session().map_name(),
    )
    .unwrap()
    .sim;
    restored.restore_bridge_evidence_snapshot_for_test(live, pristine.clone(), &resources.rules);
    restored
}

pub fn save_scene(scene: &HeadlessScenario, name: &str) -> Vec<u8> {
    crate::sim::snapshot::GameSnapshot::save_validated(
        scene.sim(),
        scene.map.ini.content_hash(),
        scene.runtime.resources.rules.simulation_config_hash(),
        name,
        0,
    )
}

/// Normal starting MTNK movement and AP fire, with frame publications exposed
/// to the ordinary Cell overlay/GPU consumer. Native mission/AreaDamage body
/// authority: anytown_damage/mission.{py,json.gz}, projected mission_test_vectors.
/// Those isolated native frames/RNG are not normal-opening expectations.
pub fn visit_starting_mtnk_concrete_attack(
    mut visit: impl FnMut(
        Option<&str>,
        &mut HeadlessScenario,
        Option<&crate::sim::world::SimFrameOutput>,
    ),
) {
    use crate::sim::world::{FrameEffects, TickLane};
    if !crate::test_fixture::RECORDED_STOCK_START_IDS {
        return;
    }
    let profile =
        crate::test_fixture::json("tools/map_observation.low-concrete-bridge.example.json");
    let native =
        crate::test_fixture::json("tools/spatial_oracle/anytown_damage/mission_test_vectors.json");
    let native = &native["seed0"];
    let stages: [crate::rules::overlay_types::OverlayId; 3] = [
        native["impacts"][0]["overlay_before"].as_u64().unwrap() as u16,
        native["impacts"][1]["overlay_after"].as_u64().unwrap() as u16,
        native["impacts"][2]["overlay_after"].as_u64().unwrap() as u16,
    ];
    let retail =
        std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("physical retail root"));
    let launch: crate::skirmish_launch::SkirmishLaunchSession =
        serde_json::from_value(profile["launch"].clone()).unwrap();
    let map = launch.selected_map_file.as_deref().unwrap().to_owned();
    let (_, assets) =
        crate::rules::retail_ini_fixture::retail_assets().expect("retail scenario inputs");
    let selected =
        crate::map::source::load_map_by_name_or_path_with_assets(&retail, &map, &assets).unwrap();
    assert_eq!(
        serde_json::to_value(selected.source).unwrap()["source_sha256"],
        "7a390de363f79743dd54897a49302869a795f839f3387ff03e8c0b70a519e17e"
    );
    let mut scene = super::driverless::load_session(
        &retail,
        &map,
        profile["seed"].as_u64().unwrap() as u32,
        launch,
    )
    .unwrap();
    scene.runtime.simulation.enable_batched_queries_for_test();
    // Periodic frame hashes feed replay and sync checks, which nothing here
    // reads; an interval no tick reaches skips them (11-12% of each frame in
    // this unoptimized test build).
    scene
        .runtime
        .simulation
        .hash_state_every(std::num::NonZeroU64::MAX);
    let owner = scene.sim().session().current_house().unwrap();
    let orders: Vec<_> = profile["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|order| {
            assert_eq!(order["owner"], "VERA-OBSERVER");
            CommandEnvelope::new(
                owner,
                order["issue_after_step"].as_u64().unwrap(),
                serde_json::from_value::<Command>(order["payload"].clone()).unwrap(),
            )
        })
        .collect();
    let (source, target) = orders
        .iter()
        .find_map(|order| match order.payload {
            Command::ForceAttackCell {
                attacker_id,
                target_rx,
                target_ry,
            } => Some((attacker_id, (target_rx, target_ry))),
            _ => None,
        })
        .unwrap();
    let actor = scene
        .sim()
        .entities()
        .get(source)
        .expect("normal starting MTNK");
    assert_eq!(scene.sim().resolve(actor.type_ref()), "MTNK");
    assert_eq!(actor.owner(), owner);
    assert_eq!((actor.position.rx(), actor.position.ry()), (88, 35));
    let weapon = scene.runtime.resources.rules.weapon("105mm").unwrap();
    assert_eq!(
        weapon.damage as u64,
        native["shots"][0]["damage"].as_u64().unwrap()
    );
    assert_eq!(weapon.warhead.as_deref(), Some("AP"));
    let center = |scene: &HeadlessScenario| {
        scene
            .sim()
            .overlay_grid()
            .unwrap()
            .cell(target.0, target.1)
            .overlay_id
    };
    assert_eq!(center(&scene), Some(stages[0]));
    visit(Some("loaded"), &mut scene, None);
    let mut phase = 0;
    let mut collapsed_at = None;
    let mut guarding = false;
    let mut shots = 0;
    let mut dispatched = 0;
    // Each AP hit damages the bridge only when the Scenario draw falls under
    // its 65 damage out of BridgeStrength=1500, and every House's play draws
    // the same stream, so the second success comes at no fixed shot. Four
    // profiles' frames bound a run that never collapses the bridge.
    for step in 1..=4 * profile["ticks"].as_u64().unwrap() {
        let due: Vec<_> = orders
            .iter()
            .filter(|order| order.execute_tick == step - 1)
            .cloned()
            .collect();
        if due
            .iter()
            .any(|order| matches!(order.payload, Command::ForceAttackCell { .. }))
        {
            let actor = scene.sim().entities().get(source).unwrap();
            assert_eq!(
                (actor.position.rx(), actor.position.ry()),
                (87, 50),
                "ordinary Move reaches the bank before firing"
            );
        }
        dispatched += due.len();
        let output = scene
            .runtime
            .advance_frame(&due, 22, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
        assert!(output.tick.frame_committed);
        // The client takes each frame's radar-terrain batch; take it here
        // too, so a mark belongs to this frame and not to an earlier reveal.
        let radar = scene.runtime.take_radar_terrain_dirty();
        let fired = output
            .fire_events
            .iter()
            .filter(|shot| shot.attacker_id == source)
            .count();
        if collapsed_at.is_some() {
            assert_eq!(fired, 0, "detached bridge target cannot keep firing");
        }
        shots += fired;
        let next = center(&scene);
        let changed = next != Some(stages[phase]);
        let mut label = None;
        if changed {
            phase += 1;
            assert!(
                phase < stages.len(),
                "no extra center transition after empty-art collapse"
            );
            assert_eq!(next, Some(stages[phase]));
            for (x, data) in [(86, 0), (87, 1), (88, 2)] {
                let live = scene.sim().overlay_grid().unwrap().cell(x, 54);
                assert_eq!(
                    (live.overlay_id, live.overlay_data),
                    (Some(stages[phase]), data)
                );
                // Ordinary bridge publication writes the identity
                // synchronously and deliberately bypasses the generic
                // placement dirty/upsert channel. The retained index remains
                // an anchor whose bridge identity resolves live. Ordinary
                // damage marks the radar only when the bridge collapses
                // (`bridge_state::ordinary_damage`).
                assert_eq!(
                    radar.contains(&(x, 54)),
                    phase == stages.len() - 1,
                    "the radar repaints a bridge cell at its collapse only"
                );
                assert!(
                    !output.overlay_removals.contains(&(x, 54)),
                    "collapsed232 is retained empty art"
                );
            }
            if phase == 1 {
                assert!(
                    scene.sim().entities().attack_target_of(source).is_some(),
                    "first damage leaves a live bridge target"
                );
                label = Some("damaged");
            } else {
                assert!(shots > 0, "real AP fire reaches the bridge controller");
                assert!(
                    scene.sim().entities().attack_target_of(source).is_none(),
                    "70D4A0 clears the Cell target synchronously with collapse"
                );
                collapsed_at = Some(step);
                label = Some("collapsed");
            }
        }
        if let Some(collapsed_at) = collapsed_at {
            let (_, actor_hot) = scene.sim().entities().get_with_hot(source).unwrap();
            assert!(actor_hot.is_alive());
            assert!(actor_hot.attack_target().target().is_none());
            guarding |= actor_hot.mission().current().known()
                == Some(crate::sim::mission::MissionType::Guard);
            if step >= collapsed_at + 32 {
                assert!(guarding, "Attack null-target handling reaches Guard");
                visit(Some("settled"), &mut scene, Some(&output));
                assert_eq!(dispatched, orders.len());
                return;
            }
        }
        visit(label, &mut scene, Some(&output));
    }
    panic!(
        "normal starting MTNK must reach damage, collapse and settled Guard within four profiles' frames"
    );
}

pub fn load_anytown_concrete() -> HeadlessScenario {
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let map = std::env::var("VERA20K_ANYTOWN_MAP").unwrap_or_else(|_| "XMP03T4.MAP".to_owned());
    super::driverless::load(&retail, &map, 0).unwrap()
}

pub fn load_anytown_concrete_from_path(path: &std::path::Path) -> HeadlessScenario {
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let map = path.to_string_lossy();
    super::driverless::load(&retail, &map, 0).unwrap()
}

pub fn retail_anytown_map_bytes() -> Vec<u8> {
    use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};

    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let assets = AssetManager::new(&retail, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    let loaded =
        crate::map::source::load_map_by_name_or_path_with_assets(&retail, "XMP03T4.MAP", &assets)
            .unwrap();
    let (length, digest) = loaded
        .source
        .physical_identity()
        .expect("retail Anytown has physical map bytes");
    crate::map::source::prepare_transfer_map_source(&loaded.source, &assets)
        .unwrap()
        .read(digest, length)
        .unwrap()
}

pub fn load_shrapnel() -> HeadlessScenario {
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let map = std::env::var("VERA20K_SHRAPNEL_MAP").unwrap_or_else(|_| "XShrapnel.MAP".to_owned());
    super::driverless::load(&retail, &map, 0x0B21_D6E5).unwrap()
}

pub fn damage_anytown_concrete(scene: &mut HeadlessScenario) -> bool {
    damage_bridge(scene, (87, 54), 416, 1501, "AP")
}

pub fn damage_shrapnel_wood(scene: &mut HeadlessScenario) -> bool {
    damage_bridge(scene, (115, 59), 208, 1501, "AP")
}

fn damage_bridge(
    scene: &mut HeadlessScenario,
    point: (u16, u16),
    z: i32,
    damage: i32,
    warhead: &str,
) -> bool {
    let runtime = &mut scene.runtime;
    let event = crate::sim::bridge_state::BridgeDamageEvent {
        rx: point.0,
        ry: point.1,
        damage,
        warhead_ref: runtime.simulation.intern(warhead),
        impact_z_leptons: z,
        is_ion_cannon: false,
    };
    crate::sim::world::bridge_orchestrator::apply_bridge_damage_events(
        &mut runtime.simulation,
        &runtime.resources.rules,
        &[event],
    )
}

#[derive(Debug, Clone, Copy)]
pub enum RetailHighBridgeScene {
    HillsWood,
    PacificConcrete,
    C3MiddleConcrete,
}

/// Real high-bridge receiver publication and ordinary Engineer repair.
/// Hills uses physical BRIDGEB2; Pacific uses physical BRIDGE1. The Hills
/// receiver/approach continue the existing techno_ai bridge witnesses. C3
/// covers the physical middle TMP whose side levels fall from4 to0; its
/// receiver, hut and approach are authored map inputs. Pacific
/// uses its actual CABHUT and an empty level-six bank; production spawn/path
/// admission and hut entry must succeed. No bridge facts are assigned here.
/// Native body publication: tools/spatial_oracle/bridge_body_publication.
/// Damage enters at the receiver; an ordinary projectile launch is not claimed.
pub fn visit_retail_high_bridge_stages(
    kind: RetailHighBridgeScene,
    mut visit: impl FnMut(&str, &HeadlessScenario),
) {
    let (map, target, expected_anchor, impact_z, overlay, hut, start) = match kind {
        RetailHighBridgeScene::HillsWood => (
            "Hills.mmx",
            (64, 69),
            (65, 69),
            1040,
            238,
            (68, 74),
            (66, 76),
        ),
        RetailHighBridgeScene::PacificConcrete => (
            "Pacific.mmx",
            (81, 95),
            (81, 95),
            624,
            24,
            (72, 93),
            (70, 95),
        ),
        RetailHighBridgeScene::C3MiddleConcrete => (
            "C3Y03MD.MAP",
            (91, 50),
            (91, 51),
            416,
            24,
            (81, 54),
            (80, 54),
        ),
    };
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let mut scene = super::driverless::load(&retail, map, 0x0B21_D6E5).unwrap();
    let facts = |scene: &HeadlessScenario, point: (u16, u16)| {
        scene
            .sim()
            .resolved_terrain()
            .unwrap()
            .cell(point.0, point.1)
            .unwrap()
            .bridge_facts
    };
    let live = |scene: &HeadlessScenario, point: (u16, u16)| {
        *scene.sim().overlay_grid().unwrap().cell(point.0, point.1)
    };
    let loaded_target = facts(&scene, target);
    assert!(loaded_target.has_structural_bridge());
    let anchor = loaded_target.anchor.expect("loaded bridge anchor").anchor;
    assert_eq!(
        anchor, expected_anchor,
        "{kind:?}: physical anchor relation"
    );
    let loaded_anchor = (facts(&scene, anchor), live(&scene, anchor));
    assert_eq!(loaded_anchor.1.overlay_id, Some(overlay), "{kind:?}");
    assert!(matches!(loaded_anchor.1.overlay_data, 0..=5 | 9..=14));
    visit("loaded", &scene);

    // Keep the real RNG/admission/publication callbacks. Observe transitions
    // after each event instead of assuming a fixed number of hits per stage.
    let damage = scene.runtime.resources.rules.bridge_rules.strength + 1;
    let mut saw_damage = false;
    let mut published_collapse = false;
    for _ in 0..8 {
        published_collapse |= damage_bridge(&mut scene, target, impact_z, damage, "HE");
        if !facts(&scene, target).has_structural_bridge() {
            break;
        }
        let damaged_anchor = (facts(&scene, anchor), live(&scene, anchor));
        if !saw_damage && matches!(damaged_anchor.1.overlay_data, 6 | 15) {
            assert_ne!(
                damaged_anchor, loaded_anchor,
                "receiver must publish damage"
            );
            visit("damaged", &scene);
            saw_damage = true;
        }
    }
    assert!(
        saw_damage,
        "{kind:?}: no published damaged state before collapse"
    );
    assert!(
        published_collapse,
        "{kind:?}: receiver must publish collapse"
    );
    assert!(!facts(&scene, target).has_structural_bridge());
    if matches!(kind, RetailHighBridgeScene::C3MiddleConcrete) {
        // A middle TMP falls only when BOTH adjacent structural spans have
        // collapsed. Original576BA0 on91,50 twice leaves level4; the two
        // subsequent93,50 body visits publish level0. Native body sequences:
        // tools/spatial_oracle/bridge_middle_tiles.json.
        visit("half-collapsed", &scene);
        let other = (93, 50);
        for _ in 0..8 {
            if !facts(&scene, other).has_structural_bridge() {
                break;
            }
            damage_bridge(&mut scene, other, impact_z, damage, "HE");
        }
        assert!(!facts(&scene, other).has_structural_bridge());
    }
    visit("collapsed", &scene);

    repair_ordinary_bridge(&mut scene, hut, start, &mut ordinary_repair_orders);
    assert!(facts(&scene, target).has_structural_bridge());
    assert_eq!(live(&scene, anchor).overlay_id, Some(overlay), "{kind:?}");
    visit("repaired", &scene);
}

/// The physical map's one concrete chain, shared by simulation and GPU witnesses.
/// Damage is admitted through the area-damage owner; rebuilding uses the ordinary
/// Engineer command and object turns, including its entry and consumption.
pub fn visit_anytown_concrete_stages(mut visit: impl FnMut(&str, &HeadlessScenario)) {
    visit_anytown_concrete_stages_with_repair_orders(
        |phase, scene| visit(phase, scene),
        ordinary_repair_orders,
    );
}

/// The same physical damage/repair witness with an app-owned input producer.
/// This callback seam replaces only the previously supplied Capture envelope;
/// it does not replace Engineer construction, the repair loop or its resources.
/// Mutable phase observation permits an app test to construct a fresh ordinary
/// actor for a healthy no-order probe after the repaired actor was consumed.
pub fn visit_anytown_concrete_stages_with_repair_orders(
    mut visit: impl FnMut(&str, &mut HeadlessScenario),
    mut producer: impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    let mut scene = load_anytown_concrete();
    visit("loaded", &mut scene);
    assert!(!damage_anytown_concrete(&mut scene));
    visit("damaged", &mut scene);
    assert!(damage_anytown_concrete(&mut scene));
    visit("collapsed", &mut scene);
    repair_anytown_concrete_with_orders(&mut scene, &mut producer);
    visit("repaired", &mut scene);
}

pub fn repair_anytown_concrete(scene: &mut HeadlessScenario) {
    repair_anytown_concrete_with_orders(scene, &mut ordinary_repair_orders);
}

fn repair_anytown_concrete_with_orders(
    scene: &mut HeadlessScenario,
    producer: &mut impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    repair_ordinary_bridge(scene, (89, 51), (89, 50), producer);
    assert_repaired_ground_row(scene, 86..=88, 54, 214..=217);
}

pub fn repair_shrapnel_wood(scene: &mut HeadlessScenario) {
    repair_shrapnel_wood_with_orders(scene, &mut ordinary_repair_orders);
}

fn repair_shrapnel_wood_with_orders(
    scene: &mut HeadlessScenario,
    producer: &mut impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    repair_ordinary_bridge(scene, (117, 56), (117, 55), producer);
    assert_repaired_ground_row(scene, 114..=116, 59, 83..=86);
}

pub fn visit_shrapnel_wood_stages(mut visit: impl FnMut(&str, &HeadlessScenario)) {
    visit_shrapnel_wood_stages_with_repair_orders(
        |phase, scene| visit(phase, scene),
        ordinary_repair_orders,
    );
}

pub fn visit_shrapnel_wood_stages_with_repair_orders(
    mut visit: impl FnMut(&str, &mut HeadlessScenario),
    mut producer: impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    let mut scene = load_shrapnel();
    visit("loaded", &mut scene);
    repair_shrapnel_wood_with_orders(&mut scene, &mut producer);
    visit("healthy", &mut scene);
    assert!(!damage_shrapnel_wood(&mut scene));
    visit("damaged", &mut scene);
    assert!(damage_shrapnel_wood(&mut scene));
    visit("collapsed", &mut scene);
    repair_shrapnel_wood_with_orders(&mut scene, &mut producer);
    visit("repaired", &mut scene);
}

/// Preserve the original simulation/GPU witness's next-frame envelope.
fn ordinary_repair_orders(
    sim: &Simulation,
    _rules: &crate::rules::ruleset::RuleSet,
    engineer: u64,
    hut: u64,
) -> Vec<CommandEnvelope> {
    vec![CommandEnvelope::new(
        sim.entities().get(engineer).unwrap().owner(),
        sim.session().tick() + 1,
        Command::CaptureBuilding {
            engineer_id: engineer,
            target_building_id: hut,
        },
    )]
}

fn repair_ordinary_bridge(
    scene: &mut HeadlessScenario,
    hut_coord: (u16, u16),
    start: (u16, u16),
    producer: &mut impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    let owner = scene.sim().session().current_house().unwrap();
    let owner_name = scene.sim().resolve(owner).to_owned();
    let runtime = &mut scene.runtime;
    // The bank can carry ordinary ore. Foot's class-entry query needs the
    // live type table even for Infantry; a registry-less spawn rejects it.
    let engineer = runtime
        .simulation
        .spawn_object_with_overlay_registry(
            "ENGINEER",
            &owner_name,
            start.0,
            start.1,
            0,
            &runtime.resources.rules,
            runtime.resources.rules.overlay_registry(),
        )
        .expect("ordinary Engineer bank placement");
    repair_with_engineer(scene, hut_coord, engineer, producer);
}

fn repair_with_engineer(
    scene: &mut HeadlessScenario,
    hut_coord: (u16, u16),
    engineer: u64,
    producer: &mut impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    assert!(crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(scene.sim(), hut_coord));
    let runtime = &mut scene.runtime;
    let hut = runtime
        .simulation
        .entities()
        .values()
        .find_map(|e| {
            (runtime.simulation.resolve(e.type_ref()) == "CABHUT"
                && (e.position.rx(), e.position.ry()) == hut_coord)
                .then_some(e.stable_id())
        })
        .unwrap();
    let orders = producer(&runtime.simulation, &runtime.resources.rules, engineer, hut);
    assert!(
        !orders.is_empty(),
        "collapsed bridge input must produce a repair order"
    );
    runtime.simulation.queue_commands(orders);
    let mut consumed = false;
    let mut published = false;
    for _ in 0..1200 {
        let due = scene.runtime.simulation.take_due_commands();
        let output = scene
            .runtime
            .advance_frame(
                &due,
                SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        published |= output.tick.bridge_state_changed;
        if !scene.sim().entities().is_object_alive(engineer) {
            consumed = true;
            eprintln!(
                "BRIDGE_ENGINEER hut{hut_coord:?} consumed frame{}",
                scene.sim().session().binary_frame() - 1
            );
            break;
        }
    }
    assert!(
        consumed,
        "ordinary Engineer must enter the hut and be consumed"
    );
    assert!(
        published,
        "ordinary repair must publish the bridge mutation to the frame output"
    );
    assert!(!crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(scene.sim(), hut_coord));
}

/// Exercise the crossing without external assets. Reload while the lower
/// tank is driving, then remove only its support under two parked tanks.
#[cfg(all(test, tests_scenario))]
#[test]
fn crossing_orders_survive_reload_and_collapse_only_drops_one_tank() {
    use crate::sim::bridge_state::BridgeDamageEvent;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::bridge_orchestrator::apply_bridge_damage_events;

    crate::test_fixture::on_game_stack(|| {
        let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::crossing_fixture();
        let owner = sim.intern("Americans");
        let pristine = sim.resolved_terrain().unwrap().clone();
        *sim.real_cell_bridge_flags_0x1180_mut_for_test() =
            pristine.capture_real_cell_bridge_flags_0x1180();
        let upper = sim.spawn_object("MTNK", owner, 16, 13, 0, &rules).unwrap();
        let lower = sim.spawn_object("MTNK", owner, 12, 18, 0, &rules).unwrap();
        let mut reloaded = false;
        for (entity_id, level) in [(upper, 8), (lower, 4)] {
            let order = Command::MoveToDeck {
                entity_id,
                target_rx: 16,
                target_ry: 18,
                level,
            };
            let record = sim.encode_megamission_record(owner, &order).unwrap();
            assert!(sim.apply_command(
                owner,
                &Command::SynchronizedRecord { record },
                Some(&rules)
            ));
            for _ in 0..250 {
                sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
                if entity_id == lower && !reloaded && sim.entities().on_bridge(lower) {
                    let bytes = GameSnapshot::save_validated(&sim, 1, 2, "crossing", 0);
                    let mut restored =
                        GameSnapshot::load_validated(&bytes, 1, 2, sim.session().map_name())
                            .unwrap()
                            .sim;
                    restored.restore_bridge_evidence_snapshot_for_test(
                        &sim,
                        pristine.clone(),
                        &rules,
                    );
                    sim = restored;
                    let nav = sim
                        .entities()
                        .get(lower)
                        .unwrap()
                        .navigation
                        .nav_com()
                        .unwrap();
                    assert_eq!(nav.deck_level_at((16, 18)), Some(4));
                    reloaded = true;
                }
            }
        }
        assert!(reloaded);
        for (id, z) in [(upper, 8), (lower, 4)] {
            let tank = sim.entities().get(id).unwrap();
            let p = tank.position;
            assert_eq!((p.rx(), p.ry(), p.z()), (16, 18, z));
            assert!(sim.entities().on_bridge(id));
            assert!(tank.navigation.nav_com().is_none());
        }
        let hit = BridgeDamageEvent {
            rx: 16,
            ry: 18,
            damage: 301,
            warhead_ref: sim.intern("SA"),
            is_ion_cannon: true,
            impact_z_leptons: 416,
        };
        assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
        assert!(sim.entities().get(lower).unwrap().is_falling_down());
        assert!(sim.entities().on_bridge(upper));
        assert!(!sim.entities().get(upper).unwrap().is_falling_down());
    });
}

#[cfg(all(test, tests_scenario))]
#[test]
#[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
fn crossing_map_repairs_then_parks_a_tank_on_each_deck() {
    use crate::sim::world::bridge_orchestrator::bridge_hut_can_repair;
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let map = crate::test_fixture::checkout_root().join("tests/maps/multilevel-high-bridges.map");
    let mut scene = super::driverless::load(&retail, map.to_str().unwrap(), 0).unwrap();
    // The load template still has the gap on the lower bridge.
    let pristine = scene.sim().resolved_terrain().unwrap().clone();
    for point in [(20, 29), (44, 29)] {
        assert!(bridge_hut_can_repair(scene.sim(), point));
    }
    for point in [(35, 20), (35, 44)] {
        assert!(!bridge_hut_can_repair(scene.sim(), point));
    }
    // Exercise the units a player actually receives, including scenario
    // ownership and placement on the retail bridge ramps.
    let owner = scene.sim().session().current_house().unwrap();
    let unit = |kind: &str, cell| {
        scene
            .sim()
            .entities()
            .values()
            .find_map(|e| {
                (e.owner() == owner
                    && scene.sim().resolve(e.type_ref()) == kind
                    && (e.position.rx(), e.position.ry()) == cell)
                    .then_some(e.stable_id())
            })
            .unwrap_or_else(|| panic!("missing player {kind} at {cell:?}"))
    };
    let engineer = unit("ENGINEER", (19, 29));
    let upper = unit("MTNK", (32, 20));
    let lower = unit("MTNK", (20, 32));
    repair_with_engineer(&mut scene, (20, 29), engineer, &mut ordinary_repair_orders);
    assert!(!bridge_hut_can_repair(scene.sim(), (44, 29)));
    let mut parked = Vec::new();
    for (id, level) in [(upper, 12), (lower, 4)] {
        let order = Command::MoveToDeck {
            entity_id: id,
            target_rx: 32,
            target_ry: 32,
            level,
        };
        let record = scene
            .sim()
            .encode_megamission_record(owner, &order)
            .unwrap();
        let pending = CommandEnvelope::new(
            owner,
            scene.sim().session().tick() + 1,
            Command::SynchronizedRecord { record },
        );
        scene.runtime.simulation.queue_commands(vec![pending]);
        let mut resumed = false;
        for _ in 0..600 {
            let due = scene.runtime.simulation.take_due_commands();
            scene
                .runtime
                .advance_frame(
                    &due,
                    SIM_TICK_MS,
                    crate::sim::world::TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            // Reload on the approach while the upper tank is parked.
            // Rebuilding from the map must retain both the repair and the
            // lower order, even though the upper deck is the XY default.
            if level == 4 && !resumed && scene.sim().entities().on_bridge(id) {
                let bytes = save_scene(&scene, "crossing-approach");
                scene.runtime.simulation = restored_retail(&scene, &pristine, &bytes);
                let actor = scene.sim().entities().get(id).unwrap();
                assert_eq!(
                    actor.navigation.nav_com().unwrap().deck_level_at((32, 32)),
                    Some(4)
                );
                assert!(!bridge_hut_can_repair(scene.sim(), (20, 29)));
                resumed = true;
            }
            let actor = scene.sim().entities().get(id).unwrap();
            if (actor.position.rx(), actor.position.ry()) == (32, 32)
                && actor.navigation.nav_com().is_none()
            {
                break;
            }
        }
        assert!(id == upper || resumed);
        parked.push((id, level));
        for &(tank, z) in &parked {
            let actor = scene.sim().entities().get(tank).unwrap();
            let p = actor.position;
            assert_eq!(
                (p.rx(), p.ry(), i16::from(p.z())),
                (32, 32, z),
                "tank {tank} nav {:?}",
                actor.navigation.nav_com()
            );
            assert!(scene.sim().entities().on_bridge(tank));
            assert!(actor.navigation.nav_com().is_none());
        }
    }
}

fn assert_repaired_ground_row(
    scene: &HeadlessScenario,
    width: std::ops::RangeInclusive<u16>,
    y: u16,
    overlays: std::ops::RangeInclusive<crate::rules::overlay_types::OverlayId>,
) {
    for x in width {
        let c = scene.sim().resolved_terrain().unwrap().cell(x, y).unwrap();
        assert!(
            scene
                .sim()
                .overlay_grid()
                .unwrap()
                .cell(x, y)
                .overlay_id
                .is_some_and(|id| overlays.contains(&id))
        );
        assert_eq!(c.land_type, LandType::Road.as_index());
        assert!(!c.bridge_facts.has_structural_bridge());
    }
}

pub fn assert_navigation_fields_equal(actual: &Value, expected: &Value, phase: &str) {
    let mismatched: Vec<_> = expected
        .as_object()
        .unwrap()
        .keys()
        .filter(|key| actual[*key] != expected[*key])
        .collect();
    assert!(
        mismatched.is_empty(),
        "{phase} retained navigation fields differ: {mismatched:?}"
    );
}

pub fn rebuilt_graphs(sim: &Simulation) -> Value {
    navigation_snapshot(
        sim.zone_grid(),
        sim.resolved_terrain(),
        sim.bridge_state(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.session().tick(),
        "restored",
        [],
    )["graphs"]
        .take()
}

pub fn navigation_authority(
    sim: &Simulation,
    points: impl IntoIterator<Item = (u16, u16)>,
) -> Value {
    let mut result = navigation_snapshot(
        sim.zone_grid(),
        sim.resolved_terrain(),
        sim.bridge_state(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.session().tick(),
        "saved",
        points,
    );
    // Map resize reconstructs the shared dummy; it isn't saved cell authority.
    result.as_object_mut().unwrap().remove("dummy");
    result.as_object_mut().unwrap().remove("origin");
    // Native successful Load_Game_Content67E8CD calls581F50: it clears all
    // three graph record vectors and rebuilds via581F90 (IDs reset58200F).
    // Live incremental graph IDs/history do not survive load; retained Cell
    // and base-zone facts above do. Compare separately rebuilt graphs/futures.
    result.as_object_mut().unwrap().remove("graphs");
    result
}
