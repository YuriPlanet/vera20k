//! A smoothed vehicle's Foot depth (`FootClass::GetZAdjustment @ 0x004DAFC0`),
//! ramp tilt, shadow and light follow the body it draws. Render (`0x005F4B10`)
//! draws a unit at vt+0xAC, its Location; the cliff score (`0x00704240`)
//! reads that Location's cell through vt+0x1B8, base Shadow_Matrix
//! (`0x0055A7D0`) that cell's slope and Unit DrawIt (`0x0073CF26`) its
//! light, so in gamemd none of them part from the body.
use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::app::presentation::instances::foot_depth::{DepthWorld, unit_z_adjust};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::world::Simulation;

/// Cell (2, 2)'s south-east neighbour stands four levels up: a vehicle in
/// (2, 2) is behind that cliff, one in (1, 2) is not.
fn behind_a_cliff() -> (ResolvedTerrainGrid, SimRuntime) {
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(8);
    terrain.cell_mut_for_test(3, 3).unwrap().level = 4;
    let mut simulation = Simulation::new();
    simulation.install_resolved_terrain_for_new_map(terrain.clone());
    let runtime = SimRuntime {
        simulation,
        resources: SimResources::empty().into(),
    };
    (terrain, runtime)
}

fn centre_of(rx: i32, ry: i32) -> DriveCoord {
    DriveCoord {
        x: rx * 256 + 128,
        y: ry * 256 + 128,
        z: 0,
    }
}

/// The Foot depth a vehicle body asks for at `depth_xyz`.
fn z_adjust(runtime: &SimRuntime, record: &ObjectRecord, depth_xyz: [i32; 3]) -> i32 {
    let world = DepthWorld {
        runtime: Some(runtime),
        frame: None,
    };
    unit_z_adjust(world, record, true, Some(depth_xyz))
}

#[test]
fn a_smoothed_tank_takes_its_cliff_depth_from_the_cell_it_is_drawn_in() {
    let (terrain, runtime) = behind_a_cliff();
    let rules = RuleSet::empty_for_test();
    let band = EntityDrawBand::Ground;
    let mut tank = GameEntity::test_default(1, "MTNK", "Americans", 2, 2);
    let mut status = crate::sim::entity_store::HotStatus::default();
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    tank.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    tank.position.put_location(centre_of(2, 2));
    let behind = ObjectRecord::of_test_in_with_hot(
        &tank,
        crate::sim::movement::FacingClass::default(),
        status,
        Some(&terrain),
        rules,
    );
    tank.position.put_location(centre_of(1, 2));
    let clear = ObjectRecord::of_test_in_with_hot(
        &tank,
        crate::sim::movement::FacingClass::default(),
        status,
        Some(&terrain),
        rules,
    );

    // Unsmoothed draws: gamemd's depth for a unit standing in each cell.
    let read = |record: &ObjectRecord, motion: Option<&UnitMotion>| {
        VehicleGeometry::read(record, band, 8, None, None, motion, || true)
    };
    let in_cliff_cell = z_adjust(&runtime, &behind, read(&behind, None).depth_xyz);
    let in_clear_cell = z_adjust(&runtime, &clear, read(&clear, None).depth_xyz);
    assert_eq!(
        in_cliff_cell - in_clear_cell,
        20,
        "cliff score 2 x ZFudgeCliff=10"
    );

    let mut motion = UnitMotion::default();
    motion.begin_draw(7, Some(1.0), 1.0);
    let start = VehicleGeometry::read(&behind, band, 7, None, None, Some(&motion), || true);
    motion.drawn(tank.stable_id(), start.sample.unwrap());
    motion.commit_presented();

    // The next tick moves the tank one cell west, out from behind the cliff.
    // A quarter of the way the body is still drawn in the cliff cell. Zoom 2
    // leaves the drawn anchor unrounded, so it can be checked exactly.
    for (fraction, drawn_x, expected) in [
        (0.25, 576, in_cliff_cell),
        (0.75, 448, in_clear_cell),
        (1.0, 384, in_clear_cell),
    ] {
        motion.begin_draw(8, Some(fraction), 2.0);
        let geometry = read(&clear, Some(&motion));
        assert!(geometry.sample.is_some(), "smoothed at {fraction}");
        assert_eq!(geometry.depth_xyz, [drawn_x, 640, 0], "at {fraction}");
        // The depth point projects onto the drawn body: 30 and 15 pixels per
        // 256 leptons, within half a physical target pixel (`0.5 / zoom`) of
        // the target-pixel quantized anchor at zoom 2.
        let [dx, dy] = [geometry.depth_xyz[0] - 384, geometry.depth_xyz[1] - 640];
        let under_body = [
            clear.pose.screen[0] + (dx - dy) as f32 * 30.0 / 256.0,
            clear.pose.screen[1] + (dx + dy) as f32 * 15.0 / 256.0,
        ];
        for axis in 0..2 {
            assert!(
                (geometry.pose.screen[axis] - under_body[axis]).abs() <= 0.25 + 1e-3,
                "drawn anchor {:?} vs depth point {under_body:?} at {fraction}",
                geometry.pose.screen
            );
        }
        assert_eq!(
            geometry.xyz,
            [drawn_x, 640, 0],
            "terrain queries read the drawn point at {fraction}"
        );
        assert_eq!(
            z_adjust(&runtime, &clear, geometry.depth_xyz),
            expected,
            "depth at {fraction}"
        );
    }
}

/// A tank drives east from flat cell (1, 2) onto ramp cell (2, 2). Its
/// shadow takes the ramp's slope once the drawn body is on it, not a tick
/// before. Drive's three-frame ramp blend (`0x004AF9B0`) shows gamemd's
/// phase in each tick's picture and eases between them with the body.
#[test]
fn a_smoothed_tank_tilts_and_lays_its_shadow_where_it_is_drawn() {
    use crate::sim::movement::slope_transition::SlopeRenderPhase::{Stable, Transition};
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(8);
    terrain.cell_mut_for_test(2, 2).unwrap().slope_type = 2;
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
    let rules = RuleSet::empty_for_test();
    let band = EntityDrawBand::Ground;
    let mut tank = GameEntity::test_default(1, "MTNK", "Americans", 1, 2);
    let mut status = crate::sim::entity_store::HotStatus::default();
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    tank.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let id = tank.stable_id();
    let blend = |phase_num, phase_den| Transition {
        from_slope: 0,
        to_slope: 2,
        phase_num,
        phase_den,
    };
    // Each tick's Location and the phase its picture draws. Drive's Process
    // samples the new cell at its next entry, so the blend starts a tick
    // after the body arrives.
    let ticks = [
        (384, Stable(0)),
        (640, Stable(0)),
        (672, blend(1, 3)),
        (704, blend(2, 3)),
        (736, Stable(2)),
    ]
    .map(|(x, slope)| {
        tank.position.put_location(DriveCoord { x, y: 640, z: 0 });
        let mut record = ObjectRecord::of_test_in_with_hot(
            &tank,
            crate::sim::movement::FacingClass::default(),
            status,
            Some(&terrain),
            rules,
        );
        record.pose.slope = Some(slope);
        record
    });
    let read = |motion: &UnitMotion, record: &ObjectRecord| {
        VehicleGeometry::read(record, band, 0, None, None, Some(motion), || true)
    };
    let mut motion = UnitMotion::default();
    motion.begin_draw(10, Some(1.0), 2.0);
    motion.drawn(id, read(&motion, &ticks[0]).sample.unwrap());
    motion.commit_presented();

    // Per tick: the drawn fraction, the shadow's slope and the hull's phase.
    // In-between weights ride a 255 denominator: 85 steps a frame.
    let expected = [
        vec![(0.25, 0, Stable(0)), (0.75, 2, Stable(0))],
        vec![(0.5, 2, blend(43, 255)), (1.0, 2, blend(1, 3))],
        vec![(0.0, 2, blend(1, 3)), (0.25, 2, blend(106, 255))],
        vec![(0.5, 2, blend(213, 255)), (1.0, 2, Stable(2))],
    ];
    for (tick, (record, draws)) in ticks[1..].iter().zip(expected).enumerate() {
        let frame = 11 + tick as u32;
        for (fraction, shadow, tilt) in draws {
            motion.begin_draw(frame, Some(fraction), 2.0);
            let geometry = read(&motion, record);
            assert!(geometry.sample.is_some(), "smoothed {tick}/{fraction}");
            assert_eq!(
                unit_shadow_slope(Some(&cells), false, geometry.xyz),
                shadow,
                "shadow slope at tick {tick}, fraction {fraction}"
            );
            assert_eq!(
                geometry.pose.slope,
                Some(tilt),
                "hull phase at tick {tick}, fraction {fraction}"
            );
        }
        motion.begin_draw(frame, Some(1.0), 2.0);
        motion.drawn(id, read(&motion, record).sample.unwrap());
        motion.commit_presented();
    }
}

/// A smoothed tank is lit where it is drawn: by the intensity of the cell
/// it is drawn in and that cell's side flag. Unit DrawIt reads both at its
/// Location's cell (vt+0x1B8 at `0x0073CF26`; the intensity at `0x0073D0B4`,
/// the side flag at `0x0073D089`), so in gamemd the light never parts from
/// the body either.
#[test]
fn a_smoothed_tank_is_lit_by_the_cell_it_is_drawn_in() {
    use crate::map::bridge_facts::BRIDGE_FLAG_EXTRA_SIDE;
    let (mut terrain, runtime) = behind_a_cliff();
    // The cell the tank leaves is a side cell: its extra light loses 500.
    let left = terrain.cell_mut_for_test(2, 2).unwrap();
    left.bridge_facts.raw_flags = BRIDGE_FLAG_EXTRA_SIDE;
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
    let rules = RuleSet::empty_for_test();
    let band = EntityDrawBand::Ground;
    let mut tank = GameEntity::test_default(1, "MTNK", "Americans", 2, 2);
    let mut status = crate::sim::entity_store::HotStatus::default();
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    tank.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    tank.position.put_location(centre_of(2, 2));
    let from = ObjectRecord::of_test_in_with_hot(
        &tank,
        crate::sim::movement::FacingClass::default(),
        status,
        Some(&terrain),
        rules,
    );
    tank.position.put_location(centre_of(1, 2));
    let to = ObjectRecord::of_test_in_with_hot(
        &tank,
        crate::sim::movement::FacingClass::default(),
        status,
        Some(&terrain),
        rules,
    );
    let mut grid = lighting::CellLightGrid::new();
    grid.insert_profiled_light((2, 2), [1.0; 3], 0.6);
    grid.insert_profiled_light((1, 2), [1.0; 3], 0.9);
    let sim = &runtime.simulation;
    let light = |geometry: &VehicleGeometry| {
        voxel_body_light(
            &grid,
            &to,
            (1, 2),
            geometry.drawn_point(),
            rules,
            sim,
            Some(&cells),
        )
    };
    let own = rules.general.extra_unit_light;
    let side = own.wrapping_sub(500);
    let lit_by = |cell, extra| {
        (
            vxl_body_tint(&grid, cell, EntityCategory::Unit, extra),
            crate::app::presentation::lighting::body_palette_light(&grid, cell, extra),
        )
    };
    assert_eq!(
        crate::app::presentation::lighting::body_extra_light(&to, rules, sim, Some(&cells)),
        own,
        "its own cell is no side cell"
    );
    assert_ne!(
        lit_by((2, 2), side),
        lit_by((1, 2), own),
        "the two cells' lights differ"
    );
    let unsmoothed = VehicleGeometry::read(&to, band, 8, None, None, None, || true);
    assert_eq!(unsmoothed.drawn_point(), None);
    assert_eq!(
        light(&unsmoothed),
        lit_by((1, 2), own),
        "unsmoothed: its own cell"
    );

    let mut motion = UnitMotion::default();
    motion.begin_draw(7, Some(1.0), 1.0);
    let start = VehicleGeometry::read(&from, band, 7, None, None, Some(&motion), || true);
    motion.drawn(tank.stable_id(), start.sample.unwrap());
    motion.commit_presented();
    // The next tick moves the tank one cell west. A quarter of the way the
    // body is still drawn in the cell it left, and lit as a side cell.
    for (fraction, cell, extra) in [
        (0.25, (2, 2), side),
        (0.75, (1, 2), own),
        (1.0, (1, 2), own),
    ] {
        motion.begin_draw(8, Some(fraction), 2.0);
        let geometry = VehicleGeometry::read(&to, band, 8, None, None, Some(&motion), || true);
        assert!(geometry.sample.is_some(), "smoothed at {fraction}");
        assert_eq!(light(&geometry), lit_by(cell, extra), "light at {fraction}");
    }
}
