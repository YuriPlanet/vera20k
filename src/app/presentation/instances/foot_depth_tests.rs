//! Runtime-adapter regressions. Native arithmetic vectors live in
//! render::foot_depth; these tests exercise which live state reaches it.

use super::{DepthWorld, depth_cell};
use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::kratos_attach_effect::KratosAeStand;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::kratos_attach_effect::KratosAeStandLink;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::world::Simulation;
use crate::util::native_x87::adjust_for_z_standard;

/// `entity` drawn from its record in `runtime`'s world, as the draw reads it.
fn with_record_on_bridge<R>(
    runtime: Option<&SimRuntime>,
    entity: &GameEntity,
    on_bridge: bool,
    ask: impl FnOnce(DepthWorld<'_>, &ObjectRecord) -> R,
) -> R {
    let runtime = runtime.expect("a runtime");
    let mut world = SimRuntime {
        simulation: runtime.simulation.clone(),
        resources: runtime.resources.clone(),
    };
    let store = world.simulation.entities_mut_for_test();
    store.remove(entity.stable_id());
    store.insert(entity.clone());
    store
        .status_mut_for_test(entity.stable_id())
        .unwrap()
        .set_on_bridge_for_test(on_bridge);
    let frame = PresentationFrame::capture(&world, &Default::default(), false);
    let record = frame.object(entity.stable_id()).expect("a record");
    ask(
        DepthWorld {
            runtime: Some(&world),
            frame: Some(&frame),
        },
        record,
    )
}

fn with_record<R>(
    runtime: Option<&SimRuntime>,
    entity: &GameEntity,
    ask: impl FnOnce(DepthWorld<'_>, &ObjectRecord) -> R,
) -> R {
    with_record_on_bridge(runtime, entity, false, ask)
}

fn unit_z_adjust_in_runtime_on_bridge(
    runtime: Option<&SimRuntime>,
    entity: &GameEntity,
    on_bridge: bool,
    unloading_body: bool,
    world_z: Option<i32>,
) -> i32 {
    with_record_on_bridge(runtime, entity, on_bridge, |world, record| {
        super::unit_z_adjust(
            world,
            record,
            unloading_body,
            world_z.map(|z| [record.hud.location.x, record.hud.location.y, z]),
        )
    })
}

fn unit_z_adjust_in_runtime(
    runtime: Option<&SimRuntime>,
    entity: &GameEntity,
    unloading_body: bool,
    world_z: Option<i32>,
) -> i32 {
    unit_z_adjust_in_runtime_on_bridge(runtime, entity, false, unloading_body, world_z)
}

fn shp_z_adjust_in_runtime_on_bridge(
    runtime: Option<&SimRuntime>,
    entity: &GameEntity,
    on_bridge: bool,
) -> f32 {
    with_record_on_bridge(runtime, entity, on_bridge, |world, record| {
        super::shp_z_adjust(world, record, None)
    })
}

fn shp_z_adjust_in_runtime(runtime: Option<&SimRuntime>, entity: &GameEntity) -> f32 {
    shp_z_adjust_in_runtime_on_bridge(runtime, entity, false)
}

fn unit_bridge_split_in_runtime_on_bridge(
    runtime: Option<&SimRuntime>,
    entity: &GameEntity,
    on_bridge: bool,
    unloading_body: bool,
) -> bool {
    with_record_on_bridge(runtime, entity, on_bridge, |world, record| {
        super::unit_depth(world, record, unloading_body, None).split
    })
}

fn unit_bridge_split_in_runtime(
    runtime: Option<&SimRuntime>,
    entity: &GameEntity,
    unloading_body: bool,
) -> bool {
    unit_bridge_split_in_runtime_on_bridge(runtime, entity, false, unloading_body)
}

fn shp_unit_bridge_fudge_in_runtime(runtime: Option<&SimRuntime>, entity: &GameEntity) -> bool {
    with_record(runtime, entity, |world, record| {
        super::shp_unit_bridge_fudge(world, record, None)
    })
}

const RULES: &str = "\
[VehicleTypes]
0=TANK
1=CUSTOM
2=HARV
3=UNLOAD
[InfantryTypes]
0=INF
[AircraftTypes]
0=JET
[BuildingTypes]
0=FACTORY
1=REPAIR
[FACTORY]
WeaponsFactory=yes
[REPAIR]
Factory=UnitType
[TANK]
Name=Default cliff coefficient
TooBigToFitUnderBridge=yes
ZFudgeColumn=0
ZFudgeBridge=0
[CUSTOM]
ZFudgeCliff=7
[HARV]
Harvester=yes
UnloadingClass=UNLOAD
TooBigToFitUnderBridge=no
[UNLOAD]
ZFudgeCliff=3
TooBigToFitUnderBridge=yes
[INF]
Name=Infantry default
[JET]
ZFudgeCliff=99
";

fn runtime() -> SimRuntime {
    runtime_with(|_| {})
}

fn runtime_with(configure: impl FnOnce(&mut SimResources)) -> SimRuntime {
    let mut resources = SimResources::empty();
    resources.rules = RuleSet::from_ini(&IniFile::from_str(RULES)).expect("fixture rules parse");
    let terrain = crate::map::resolved_terrain::test_grid(8, 8, |x, y| {
        crate::map::resolved_terrain::test_smudge_cell(x, y)
    });
    resources.terrain_template = Some(terrain.clone());
    configure(&mut resources);
    let mut simulation = Simulation::new();
    simulation.intern_rule_type_ids(&resources.rules);
    simulation.install_resolved_terrain_for_new_map(terrain);
    SimRuntime {
        simulation,
        resources: resources.into(),
    }
}

fn entity(runtime: &mut SimRuntime, name: &str, category: EntityCategory) -> GameEntity {
    let owner = runtime.simulation.intern("OWNER");
    let type_ref = runtime.simulation.intern(name);
    GameEntity::new_at_frame_zero_for_test(
        1,
        2,
        2,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        category,
        0,
        5,
        category.is_unit(),
    )
    .0
}

fn set_live_level(runtime: &mut SimRuntime, coord: (u16, u16), level: u8) {
    runtime
        .simulation
        .resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(coord.0, coord.1)
        .unwrap()
        .level = level;
}

fn stand_link(master: u64, z_offset: i32, is_train: bool) -> KratosAeStandLink {
    KratosAeStandLink {
        master,
        master_is_spawned: false,
        stand_is_moving: false,
        data: KratosAeStand {
            z_offset,
            is_train,
            ..Default::default()
        },
    }
}

fn frame_with_entities(
    runtime: &mut SimRuntime,
    entities: &[GameEntity],
) -> (SimRuntime, PresentationFrame) {
    let mut world = SimRuntime {
        simulation: runtime.simulation.clone(),
        resources: runtime.resources.clone(),
    };
    {
        let store = world.simulation.entities_mut_for_test();
        for entity in entities {
            store.remove(entity.stable_id());
            store.insert(entity.clone());
        }
    }
    let frame = PresentationFrame::capture(&world, &Default::default(), false);
    (world, frame)
}

#[test]
fn kratos_stand_get_z_adjustment_uses_master_and_building_terms() {
    let mut runtime = runtime_with(|resources| {
        resources.rules.replace_art_registry_for_test(
            crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
                "[FACTORY]\nActiveAnim=TOWER\nActiveAnimZAdjust=-32\n",
            )),
        );
    });
    set_live_level(&mut runtime, (3, 3), 4);
    let mut master = entity(&mut runtime, "TANK", EntityCategory::Unit);
    master.set_stable_id_for_test(2);
    let mut stand = entity(&mut runtime, "JET", EntityCategory::Aircraft);
    stand.position.set_rx_for_test(3);
    stand.position.set_ry_for_test(3);
    stand.set_kratos_stand_link_for_test(Some(stand_link(2, 5, false)));
    let mut train_stand = stand.clone();
    train_stand.set_stable_id_for_test(3);
    train_stand.set_kratos_stand_link_for_test(Some(stand_link(2, 5, true)));
    let (world, frame) = frame_with_entities(&mut runtime, &[master, stand, train_stand]);
    let world = DepthWorld {
        runtime: Some(&world),
        frame: Some(&frame),
    };
    let master_record = frame.object(2).unwrap();
    let stand_record = frame.object(1).unwrap();
    let train_record = frame.object(3).unwrap();
    let master_z = super::unit_z_adjust(world, master_record, false, None);
    let stand_z = super::unit_z_adjust(world, stand_record, false, None);
    let train_z = super::unit_z_adjust(world, train_record, false, None);
    assert_eq!(stand_z, master_z);
    assert_ne!(
        train_z, master_z,
        "IsTrain keeps the Stand's own FootClass GetZAdjustment"
    );

    let mut building_master = entity(&mut runtime, "FACTORY", EntityCategory::Structure);
    building_master.set_stable_id_for_test(4);
    let mut below = entity(&mut runtime, "TANK", EntityCategory::Unit);
    below.set_kratos_stand_link_for_test(Some(stand_link(4, -5, false)));
    let mut above = entity(&mut runtime, "TANK", EntityCategory::Unit);
    above.set_stable_id_for_test(5);
    above.position.set_exact_z_leptons_for_test(Some(128));
    above.set_kratos_stand_link_for_test(Some(stand_link(4, 5, false)));
    let (world, frame) =
        frame_with_entities(&mut runtime, &[building_master.clone(), below, above]);
    let world = DepthWorld {
        runtime: Some(&world),
        frame: Some(&frame),
    };
    let building_record = frame.object(4).unwrap();
    let below_record = frame.object(1).unwrap();
    let above_record = frame.object(5).unwrap();
    let building_z = super::unit_z_adjust(world, building_record, false, None);
    assert_eq!(
        super::unit_z_adjust(world, below_record, false, None),
        building_z.wrapping_add(3)
    );
    assert_eq!(
        super::unit_z_adjust(world, above_record, false, None),
        building_z
            .wrapping_sub(adjust_for_z_standard(128))
            .wrapping_sub(32)
            .wrapping_sub(14)
    );
}

#[test]
fn native_on_bridge_controls_the_cliff_gate_and_shp_surface() {
    let mut runtime = runtime();
    let mut tank = entity(&mut runtime, "TANK", EntityCategory::Unit);
    set_live_level(&mut runtime, (3, 3), 4);
    assert_eq!(
        unit_z_adjust_in_runtime_on_bridge(Some(&runtime), &tank, false, true, None),
        19
    );
    assert_eq!(
        shp_z_adjust_in_runtime_on_bridge(Some(&runtime), &tank, false),
        17.0
    );

    assert_eq!(
        unit_z_adjust_in_runtime_on_bridge(Some(&runtime), &tank, true, true, None),
        -1
    );
    // Exactly on the native bridge surface: GetHeight()==0 still reaches Foot,
    // even when the derived occupancy marker is absent.
    tank.position
        .set_exact_z_leptons_for_test(Some(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS));
    let foot = unit_z_adjust_in_runtime_on_bridge(Some(&runtime), &tank, true, true, None);
    assert_eq!(
        shp_z_adjust_in_runtime_on_bridge(Some(&runtime), &tank, true),
        (foot - 2) as f32
    );
    assert_eq!(foot, -61);
}

/// Aircraft draw their voxels through Foot's vt+0x2EC (0x4DAFC0) like the
/// Foot classes: beside the same cliff as the tank above, whose default
/// ZFudgeCliff=10 gives 19, a JET with ZFudgeCliff=99 takes its own fudge.
/// Its SHP route keeps the height-only term (DrawSHP's aircraft arm).
#[test]
fn an_aircraft_voxel_takes_the_foot_cliff_fudge() {
    let mut runtime = runtime();
    let jet = entity(&mut runtime, "JET", EntityCategory::Aircraft);
    set_live_level(&mut runtime, (3, 3), 4);
    assert_eq!(
        unit_z_adjust_in_runtime(Some(&runtime), &jet, true, None),
        197
    );
    assert_eq!(shp_z_adjust_in_runtime(Some(&runtime), &jet), -2.0);
}

#[test]
fn fixed_slot_alias_and_missing_cells_leave_the_shared_simulation_dummy_unchanged() {
    let mut runtime = runtime();
    let mut tank = entity(&mut runtime, "TANK", EntityCategory::Unit);
    set_live_level(&mut runtime, (0, 2), 5);
    let terrain = runtime.simulation.resolved_terrain().unwrap();
    let dummy = terrain.shared_cell_dummy();
    dummy.stamp_coord(91, -17);
    dummy.set_level_slope(-7, 0);
    dummy.set_overlay_fields(Some(12), 43);
    let before = dummy.snapshot();
    let overlay_before = dummy.overlay_fields();

    let alias = depth_cell(terrain, None, None, [512, 1]);
    assert!(!alias.is_dummy);
    assert_eq!(alias.coord, [0, 2]);
    assert_eq!(alias.level, 5);
    let missing = depth_cell(terrain, None, None, [500, 500]);
    assert!(missing.is_dummy);
    assert_eq!(missing.coord, [500, 500]);
    assert_eq!(missing.level, -7);

    for (rx, ry) in [(512, 1), (500, 500), (0, 0)] {
        tank.position.set_rx_for_test(rx);
        tank.position.set_ry_for_test(ry);
        let _ = unit_z_adjust_in_runtime(Some(&runtime), &tank, true, None);
        let _ = shp_z_adjust_in_runtime(Some(&runtime), &tank);
        assert_eq!(
            dummy.snapshot(),
            before,
            "presentation stamped dummy at ({rx},{ry})"
        );
        assert_eq!(dummy.overlay_fields(), overlay_before);
    }
}

#[test]
fn composite_split_uses_live_raw_bridge_terms_and_native_on_bridge() {
    let mut runtime = runtime();
    let mut tank = entity(&mut runtime, "TANK", EntityCategory::Unit);
    let evaluate =
        |rt: &SimRuntime, e: &GameEntity| unit_bridge_split_in_runtime(Some(rt), e, true);
    assert!(!evaluate(&runtime, &tank));
    runtime
        .simulation
        .resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(2, 2)
        .unwrap()
        .bridge_facts
        .raw_flags = 0x100;
    assert!(
        evaluate(&runtime, &tank),
        "zero ZFudgeBridge must not disable the split"
    );
    assert!(!unit_bridge_split_in_runtime_on_bridge(
        Some(&runtime),
        &tank,
        true,
        true
    ));
    for cells in [&[(2, 3)][..], &[(3, 3)][..], &[(2, 3), (3, 3)][..]] {
        for &(x, y) in cells {
            // Synthetic grid base is -1: 5 - (-1) + 1 = native column tile 7.
            runtime
                .simulation
                .resolved_terrain_mut_for_test()
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap()
                .final_tile_index = 5;
        }
        assert!(
            !evaluate(&runtime, &tank),
            "raw score 1/2 must reject with ZFudgeColumn=0"
        );
        for &(x, y) in cells {
            runtime
                .simulation
                .resolved_terrain_mut_for_test()
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap()
                .final_tile_index = 0;
        }
    }
    tank.set_category_for_test(EntityCategory::Infantry);
    assert!(!evaluate(&runtime, &tank));
}

#[test]
fn bridge_crossing_occludes_the_lower_turret_but_keeps_the_upper_vehicle() {
    use crate::map::bridge_spans::BridgeSpans;
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};
    use crate::render::native_z::{
        SHP_DRAW_Z_ADJUST_PX, ZGradient, ground_anchored_z_adjust, pack_voxel_z_gradient,
        sprite_row_z, voxel_depth_region,
    };
    use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

    let mut rt = runtime();
    let vehicle = entity(&mut rt, "CUSTOM", EntityCategory::Unit);
    let ini = IniFile::from_str(
        "[Map]\nSize=0,0,16,16\n[VERABridgeSpans]\n1=Concrete,X,12,16,20,16,4\n2=Concrete,Y,16,12,16,20,8",
    );
    let spans = BridgeSpans::parse(&ini, &crate::map::map_file::parse_header(&ini).unwrap())
        .unwrap()
        .unwrap();
    let mut terrain = test_grid(32, 32, test_flat_cell);
    terrain.install_bridge_spans(spans);
    rt.simulation.install_resolved_terrain_for_new_map(terrain);
    with_record_on_bridge(Some(&rt), &vehicle, true, |world, record| {
        let depth = |x: i32, level| {
            let point = [
                x * 256 + 128,
                16 * 256 + 128,
                level * GROUND_LEVEL_HEIGHT_LEPTONS,
            ];
            super::unit_depth(world, record, true, Some(point))
        };
        assert!(!depth(12, 4).split);
        assert!(depth(13, 4).split, "the turret enters before the centre");
        assert!(!depth(16, 8).split);

        // A 50-row composite gains more than four levels of depth at its
        // top if the bottom-seeded vertical walk runs through the turret.
        let lower = depth(16, 4);
        let gradient = pack_voxel_z_gradient(ZGradient::Vertical, lower.split);
        let deck = |level, row| {
            let adjust = ground_anchored_z_adjust(level, SHP_DRAW_Z_ADJUST_PX);
            sprite_row_z(ZGradient::Flat, 100, 50, adjust, row)
        };
        for row in 0..50 {
            let r = voxel_depth_region([100, 50], gradient, lower.z_adjust, 100 + row, [0, 720])
                .unwrap();
            let z = sprite_row_z(r.gradient, r.top, r.height, r.z_adjust, 100 + row - r.top);
            assert!(z > deck(8, row), "row {row} leaked onto the upper road");
            if row < 34 {
                assert!(z < deck(4, row), "row {row} sank into its own road");
            }
        }
    });
}

#[test]
fn interpolated_voxel_split_waits_for_the_displayed_bridge_cell() {
    let mut rt = runtime();
    let mut ship = entity(&mut rt, "TANK", EntityCategory::Unit);
    let edge = 3 * 256;
    let y = 2 * 256 + 128;
    ship.position
        .put_location(crate::sim::components::DriveCoord {
            x: edge + 1,
            y,
            z: 0,
        });
    let id = ship.stable_id();
    rt.simulation.entities_mut_for_test().insert(ship);
    rt.simulation
        .resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(4, 2)
        .unwrap()
        .bridge_facts
        .raw_flags = 0x100;
    let mut host = crate::app::match_runtime::sim_host::SimHost::without_drivers_for_test();
    let cache = crate::app::presentation::frame_cache::PresentationFrameCache::default();
    host.install(Some(rt));
    let frame = cache.frame(&host).unwrap();
    let record = frame.object(id).unwrap();
    // The leading part of this step is adjacent to the bridge. Its trailing
    // part is one cell farther away and keeps the ordinary blit.
    let world = super::DepthWorld {
        runtime: host.presentation(),
        frame: Some(&frame),
    };
    assert!(super::unit_depth(world, record, true, Some([edge + 1, y, 0])).split);
    assert!(!super::unit_depth(world, record, true, Some([edge - 1, y, 0])).split);
}

#[test]
fn composite_factory_split_requires_navcom_and_slot_zero_weapons_factory() {
    let mut runtime = runtime();
    let mut tank = entity(&mut runtime, "TANK", EntityCategory::Unit);
    let mut factory = entity(&mut runtime, "FACTORY", EntityCategory::Structure);
    factory.set_stable_id_for_test(17);
    runtime.simulation.entities_mut_for_test().insert(factory);
    let evaluate = |rt: &SimRuntime, e: &GameEntity, on_bridge: bool| {
        unit_bridge_split_in_runtime_on_bridge(Some(rt), e, on_bridge, true)
    };
    tank.seldom.radio_contacts.insert(17);
    assert!(!evaluate(&runtime, &tank, false));
    tank.navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(3, 3)));
    assert!(
        !shp_unit_bridge_fudge_in_runtime(Some(&runtime), &tank),
        "direct SHP has no weapons-factory alternative"
    );
    assert!(
        evaluate(&runtime, &tank, false),
        "native only tests NavCom presence, not target identity"
    );
    assert!(
        evaluate(&runtime, &tank, true),
        "factory arm is independent of bridge proximity"
    );
    runtime
        .simulation
        .entity_mut_for_test(17)
        .unwrap()
        .set_category_for_test(EntityCategory::Unit);
    assert!(!evaluate(&runtime, &tank, true));
    runtime
        .simulation
        .entity_mut_for_test(17)
        .unwrap()
        .set_category_for_test(EntityCategory::Structure);
    runtime.resources_mut().rules = RuleSet::from_ini(&IniFile::from_str(
        &RULES.replace("WeaponsFactory=yes", "WeaponsFactory=no"),
    ))
    .unwrap();
    assert!(!evaluate(&runtime, &tank, true));
}

/// A dug-in Tunnel owner adds `Z_Adjust` (`0x00729E50`) to the Foot draw Z:
/// 45 rows plus how far its Z (-256 here) projects below the level-0 floor.
#[test]
fn a_dug_in_tunnel_owner_adds_its_depth_and_floor_rows_to_the_foot_draw() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::movement::tunnel_movement::{
        TUNNEL_DIG_Z_ADJUST_ROWS, TunnelRuntime, TunnelState,
    };
    use crate::util::native_x87::adjust_for_z_standard;

    let mut runtime = runtime();
    let mut unit = entity(&mut runtime, "TANK", EntityCategory::Unit);
    let mut z_adjust = |state| {
        let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Tunnel);
        locomotor.set_tunnel_runtime_for_test(TunnelRuntime::for_test_dig(state, 0, 10));
        unit.locomotor = Some(locomotor);
        unit_z_adjust_in_runtime(Some(&runtime), &unit, true, Some(-256))
    };
    let settled = z_adjust(TunnelState::Idle);
    let dug_in = z_adjust(TunnelState::DugIn);
    assert_eq!(
        dug_in - settled,
        TUNNEL_DIG_Z_ADJUST_ROWS + adjust_for_z_standard(0) - adjust_for_z_standard(-256)
    );
}
