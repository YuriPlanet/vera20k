//! Ares 3.0p1 BuildingClass_Mi_Selling_PutMcv (`0x449FF8` → `0x1005D2D0`):
//! a repacked MCV enters its water cell under the usual placement scope.
//! This authored fixture uses real Track/Water rules and a custom yard position.
use super::*;
use crate::map::map_file::{MapCell, MapFile};
use crate::rules::locomotor_type::SpeedType;
use crate::rules::terrain_rules::LandType;
use crate::sim::command::Command;
use crate::sim::house_state::HouseState;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::world::TickLane;

fn scene() -> Option<(SimRuntime, u64)> {
    let mut retail = crate::rules::retail_ini_fixture::retail_battle_rules()?;
    let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    let roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&retail.rules);
    retail
        .rules
        .bind_anim_class_assets(&roots, &assets, theater.extension, "TEMPERATE");
    retail
        .rules
        .bind_effect_assets(&assets, theater.extension, "TEMPERATE");
    retail
        .rules
        .bind_building_buildup_assets(&assets, "TEMPERATE");
    let [_, frames, rate] = retail.rules.buildup_control("GACNST");
    assert!(retail.rules.has_buildup("GACNST") && frames > 1 && rate > 0);
    assert_eq!(
        retail.rules.object("AMCV").unwrap().speed_type,
        SpeedType::Track
    );
    let mut map = MapFile::from_bytes(
        b"[Map]\nTheater=TEMPERATE\nSize=0,0,16,16\nLocalSize=0,0,16,16\n\
          [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
          [Basic]\nNewINIFormat=4\nPlayer=Americans\n\
          [Structures]\n0=Americans,GACNST,256,16,16,128,REPACK_TAG,0,0,1,0,0,None,None,None,0,0\n\
          1=Russians,GAPOWR,256,12,20,0,None,0,0,1,0,0,None,None,None,0,0\n\
          [Triggers]\nREPACK=Americans,<none>,Repack,0,1,1,1,0\n\
          [Events]\nREPACK=1,33,0,0\n\
          [Actions]\nREPACK=1,28,0,9,0,0,0,0,A\n\
          [Tags]\nREPACK_TAG=0,Repack,REPACK\n",
    )
    .unwrap();
    // Supplied map layout, not a new pack encoder: real registered TMPs and
    // the canonical materializer supply land/slope/buildability/speed facts.
    let clear = i32::from(theater.rmg_tiles.clear_tile.unwrap());
    let water = i32::from(theater.rmg_tiles.water_set.unwrap());
    map.iso_map_pack_lookups.clear();
    map.cells = crate::map::authored_overlay::NativeOverlayMapShape::new(16, 16)
        .recalc_cells()
        .into_iter()
        .map(|(x, y)| MapCell {
            legacy_ice_byte: 0,
            rx: x as u16,
            ry: y as u16,
            tile_index: if (14..=22).contains(&x) && (14..=22).contains(&y) {
                water
            } else {
                clear
            },
            sub_tile: 0,
            z: 0,
        })
        .collect();
    let rules = retail.rules;
    let terrain = ResolvedTerrainGrid::build(
        &map,
        Some(&theater),
        Some(&assets),
        Some(&rules.terrain_rules),
        Some(rules.overlay_registry()),
        false,
        0,
    );
    let failed_cell = terrain.cell(17, 17).unwrap();
    assert_eq!(failed_cell.land_type, LandType::Water.as_index());
    assert_eq!(
        failed_cell.speed_costs.track,
        Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO)
    );
    assert_eq!(failed_cell.slope_type, 0);
    assert!(!failed_cell.bridge_facts.has_structural_bridge());
    assert_eq!(
        terrain.cell(12, 14).unwrap().land_type,
        LandType::Clear.as_index()
    );
    let mut sim = Simulation::with_seed(0x44a16b);
    sim.session.set_map_width_for_test(terrain.width());
    sim.session.set_map_height_for_test(terrain.height());
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().mcv_redeploy = true;
    sim.session.game_options_mut_for_test().short_game = true;
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    // Supplied ordinary human roster; authored entities still go through the
    // same Scenario population/placement-scope owner used by app loading.
    crate::sim::runtime::populate_staged_fixture(
        &mut sim,
        &map,
        &terrain,
        "TEMPERATE",
        &rules,
        Some(rules.overlay_registry()),
        None,
        crate::map::basic::BridgeDestroyabilityMode::CampaignOrEditor,
        &crate::sim::scenario_session::ScenarioDescriptor::default(),
        None,
        |sim| {
            for name in ["Americans", "Russians"] {
                let owner = sim.intern(name);
                sim.houses
                    .register(HouseState::new(owner, 0, None, true, 0, 10));
            }
            let owner = sim.interner().get("Americans").unwrap();
            sim.session.set_current_house_for_test(Some(owner));
        },
    )
    .unwrap();
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let yard = sim
        .entities()
        .values()
        .find(|entity| sim.interner().resolve(entity.type_ref()) == "GACNST")
        .unwrap();
    assert!(yard.lifecycle.cell_marked() && !yard.in_limbo() && !yard.building_up());
    assert_eq!(yard.archive_target(), None);
    let yard = yard.stable_id();
    Some((
        SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources {
                rules,
                terrain_template: Some(terrain),
            }),
        },
        yard,
    ))
}

#[test]
fn builtin_yard_repack_forces_water_placement_without_ares() {
    let _stock = crate::rules::ares_switch::read_ares_way(false);
    let Some((mut runtime, yard)) = scene() else {
        return;
    };
    assert!(!runtime.resources.rules.ares());
    assert!(runtime.simulation.object_has_trigger_tag(yard));
    assert!(!runtime.simulation.trigger_runtime().object_tag_is_transferable(yard));
    let owner = runtime.simulation.entities().get(yard).unwrap().owner();
    let initial = i32::MAX - 1000;
    runtime
        .simulation
        .houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(initial);
    let archive = runtime
        .simulation
        .factory_rally_cell_input(yard, (12, 14), &runtime.resources.rules)
        .unwrap()
        .expect("the repack's archive");
    assert!(runtime.apply_command_for_test(
        "Americans",
        &Command::SetRally {
            rx: archive.0,
            ry: archive.1,
            producer_ids: vec![yard],
        }
    ));
    assert!(
        runtime.apply_command_for_test("Americans", &Command::SellBuilding { entity_id: yard })
    );
    let [_, frames, rate] = runtime.resources.rules.buildup_control("GACNST");
    for _ in 0..(frames * rate * 4 + 240) {
        runtime
            .advance_frame(&[], 33, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
        if runtime.simulation.entities().get(yard).is_none() {
            break;
        }
    }
    assert!(runtime.simulation.entities().get(yard).is_none());
    let mcv = runtime
        .simulation
        .entities()
        .values()
        .find(|entity| runtime.simulation.interner().resolve(entity.type_ref()) == "AMCV")
        .expect("the repacked MCV");
    assert!(!mcv.in_limbo() && mcv.lifecycle.cell_marked());
    assert_eq!((mcv.position.rx(), mcv.position.ry()), (17, 17));
    assert!(runtime.simulation.object_has_trigger_tag(mcv.stable_id()));
    let tracked = runtime.simulation.houses.get(&owner).unwrap().tracking();
    assert_eq!(tracked.active_count(EntityCategory::Unit, mcv.type_ref()), 1);
    assert_eq!(
        runtime
            .simulation
            .houses
            .get(&owner)
            .unwrap()
            .economy()
            .credits(),
        initial,
        "no refund"
    );
}
