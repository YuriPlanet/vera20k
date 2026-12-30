//! `HoverLocomotionClass::Draw_Matrix @ 0x00513F40` and its Shadow_Matrix
//! (`0x005142A0`) through the production Unit draw selectors.
use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;

/// `slope01.tem`'s ramp, rising toward +X.
const RAMP: u8 = 1;
const CELL: (u16, u16) = (10, 10);

fn ramp_terrain() -> ResolvedTerrainGrid {
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    terrain
        .cell_mut_for_test(CELL.0, CELL.1)
        .unwrap()
        .slope_type = RAMP;
    terrain
}

/// A powered Hover Foot at the ramp's centre, `height` leptons above its
/// surface.
fn hover_on_ramp(terrain: &ResolvedTerrainGrid, type_id: &str, height: i32) -> GameEntity {
    let mut entity = GameEntity::test_default(1, type_id, "Americans", CELL.0, CELL.1);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Hover));
    let centre = DriveCoord {
        x: i32::from(CELL.0) * 256 + 128,
        y: i32::from(CELL.1) * 256 + 128,
        z: 0,
    };
    let ground = crate::sim::movement::ground_pose::query_ground_height(
        &NativeCellQuery::isolated(terrain),
        centre,
    )
    .unwrap();
    entity.position.put_location(DriveCoord {
        z: ground + height,
        ..centre
    });
    entity
}

/// `entity`'s record on `terrain`'s map.
fn on(terrain: &ResolvedTerrainGrid, entity: &GameEntity) -> ObjectRecord {
    ObjectRecord::of_test_in(
        entity,
        Some(terrain),
        crate::rules::ruleset::RuleSet::empty_for_test(),
    )
}

fn committed_unit_shadow(
    terrain: &ResolvedTerrainGrid,
    entity: &GameEntity,
) -> Option<crate::render::unit_shadow::UnitShadowPose> {
    let record = on(terrain, entity);
    let geometry =
        VehicleGeometry::read(&record, EntityDrawBand::Air, 0, None, None, None, || true);
    lifted_unit_shadow_pose(&record, terrain, &geometry)
}

fn body_slope(
    terrain: &ResolvedTerrainGrid,
    entity: &GameEntity,
    angles: [f32; 2],
) -> UnitRenderSlopeState {
    unit_render_slope_state(
        Some(terrain),
        &on(terrain, entity),
        EntityDrawBand::Ground,
        angles,
    )
}

/// The slope [`lifted_unit_shadow_pose`] lays a Hover's shadow on.
fn shadow_slope(terrain: &ResolvedTerrainGrid, entity: &GameEntity) -> u8 {
    committed_unit_shadow(terrain, entity).unwrap().slope
}

/// Teleport keeps the base Draw_Matrix (`0x0055A730`, vtable slot
/// `0x007F5024`), level on any ramp, while every ground body's shadow
/// (base `0x0055A7D0`) follows the cell under its Location.
#[test]
fn a_teleporter_draws_level_on_a_ramp_and_its_shadow_lies_on_it() {
    let terrain = ramp_terrain();
    let mut miner = hover_on_ramp(&terrain, "CMIN", 0);
    miner.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Teleport));
    assert_eq!(
        body_slope(&terrain, &miner, [0.; 2]),
        UnitRenderSlopeState::Stable(0)
    );
    assert_eq!(
        unit_shadow_slope(
            Some(&NativeCellQuery::isolated(&terrain)),
            false,
            [
                i32::from(CELL.0) * 256 + 128,
                i32::from(CELL.1) * 256 + 128,
                0
            ],
        ),
        RAMP
    );
}

/// Unit73C5C4 -> Foot4DB0D0 adds the inherited Shadow_Point
/// (`0x0055A8C0`, `(0, AdjustForZ(height))`) for a Hover body too, so a
/// floating Hover's shadow is drawn on the ground below its body, not under
/// it through the flat-ground path.
#[test]
fn a_floating_hover_draws_its_shadow_on_the_ground_below_its_body() {
    let terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    let hover = hover_on_ramp(&terrain, "LCRF", 80);
    assert!(has_lifted_unit_shadow(&ObjectRecord::of_test(&hover)));
    let pose = committed_unit_shadow(&terrain, &hover).unwrap();
    let (x, y) = crate::render::locomotor_visual::screen_position(
        &hover,
        crate::render::locomotor_visual::HighTerrainLift::Native,
    );
    let drop = crate::util::native_x87::adjust_for_z_standard(80);
    assert!(drop > 0);
    assert_eq!(pose.anchor, [x, y + drop as f32]);
    assert_eq!(pose.slope, 0);
}

#[test]
fn a_robot_crossing_the_shore_draws_its_height_lean_and_shadow_at_one_phase() {
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    terrain.cell_mut_for_test(10, 10).unwrap().land_type =
        crate::rules::terrain_rules::LandType::Water.as_index();
    terrain.cell_mut_for_test(11, 10).unwrap().slope_type = RAMP;
    let mut robot = hover_on_ramp(&terrain, "ROBO", 80);
    let mut status = crate::sim::entity_store::HotStatus::default();
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    let from = DriveCoord {
        x: 10 * 256 + 232,
        y: 10 * 256 + 128,
        z: 80,
    };
    robot.position.put_location(from);
    let mut motion = UnitMotion::default();
    let band = EntityDrawBand::Ground;
    motion.begin_draw(7, Some(1.), 2.);
    let previous = ObjectRecord::of_test_in_with_hot(
        &robot,
        crate::sim::movement::FacingClass::default(),
        status,
        Some(&terrain),
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    let start = VehicleGeometry::read(&previous, band, 7, None, None, Some(&motion), || true);
    motion.drawn(robot.stable_id(), start.sample.unwrap());
    motion.commit_presented();

    robot.position.put_location(DriveCoord {
        x: from.x + 64,
        z: 144,
        ..from
    });
    let mut rocking = crate::sim::rocking::RockingState::default();
    rocking.set_angle_sideways(crate::util::fixed_math::SimFixed::from_num(0.5));
    let current = ObjectRecord::of_test_in_with_hot_and_rocking(
        &robot,
        crate::sim::movement::FacingClass::default(),
        status,
        Some(&terrain),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        rocking,
    );
    motion.begin_draw(8, Some(0.25), 2.);
    let mid = VehicleGeometry::read(&current, band, 8, None, None, Some(&motion), || true);
    assert_eq!(mid.xyz, [from.x + 16, from.y, 96]);
    assert_eq!(mid.depth_xyz, mid.xyz);
    let hull = ground_pose_with_angles(
        &current,
        UnitRenderSlopeState::Stable(0),
        8,
        mid.pose.angles,
    )
    .unwrap();
    assert_eq!(hull.angles, [0.125, 0.]);
    let shadow = lifted_unit_shadow_pose(&current, &terrain, &mid).unwrap();
    assert_eq!(shadow.slope, 0, "the shadow has not reached the ramp yet");
    assert_eq!(shadow.anchor[0], mid.pose.screen[0]);
    assert!(shadow.anchor[1] > mid.pose.screen[1]);
    motion.drawn(robot.stable_id(), mid.sample.unwrap());
    motion.commit_presented();
    assert_eq!(
        motion.painted_anchor(robot.stable_id()),
        Some(mid.pose.screen)
    );
    assert!(motion.intermediate_kinds().hover);
}

/// A falling Drive Unit (a paradropped vehicle) keeps the same inherited
/// Shadow_Point (Drive's ILocomotion `+0x30` is `0x0055A8C0`), so its shadow
/// lies on the ground below it instead of under its body.
#[test]
fn a_falling_vehicle_draws_its_shadow_on_the_ground_below_its_body() {
    let terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    let mut tank = hover_on_ramp(&terrain, "MTNK", 80);
    tank.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let mut sim = crate::sim::world::Simulation::new();
    *sim.interner_mut_for_test() = crate::sim::intern::test_interner();
    let needed = tank.type_ref().index().max(tank.owner().index()) as usize + 1;
    let interner = sim.interner_mut_for_test();
    while interner.len() < needed {
        let filler = interner.len();
        interner.intern(&format!("TEST-FILLER-{filler}"));
    }
    *sim.resolved_terrain_mut_for_test() = Some(terrain.clone());
    sim.entities_mut_for_test().insert(tank.clone());
    let record_of = |sim: &crate::sim::world::Simulation| {
        crate::app::presentation::frame::PresentationFrame::of_test(
            sim,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
        .object(tank.stable_id())
        .cloned()
        .expect("the inserted tank has a record")
    };
    assert!(!has_lifted_unit_shadow(&record_of(&sim)));
    sim.entities_mut_for_test()
        .set_falling_for_test(tank.stable_id(), true);
    let record = record_of(&sim);
    assert!(has_lifted_unit_shadow(&record));
    let geometry =
        VehicleGeometry::read(&record, EntityDrawBand::Air, 0, None, None, None, || true);
    let pose = lifted_unit_shadow_pose(&record, &terrain, &geometry).unwrap();
    let (x, y) = crate::render::locomotor_visual::screen_position(
        &tank,
        crate::render::locomotor_visual::HighTerrainLift::Native,
    );
    let drop = crate::util::native_x87::adjust_for_z_standard(80);
    assert_eq!(pose.anchor, [x, y + drop as f32]);
}

/// Either angle at the double 0.005 gate (`0x00513F53..0x00513F7F`) keys the
/// draw -1 and tilts the level facing matrix, even for an unpowered Hover
/// resting on a ramp; binary32 0.005 lies just under that gate. The tilt is
/// the shared ground pose with no slope blend, at slope 0.
#[test]
fn a_rocking_hover_tilts_its_level_facing_matrix_through_the_ground_pose() {
    let terrain = ramp_terrain();
    let mut hover = hover_on_ramp(&terrain, "ROBO", 0);
    hover.locomotor.as_mut().unwrap().power_off();
    for (angles, tilted) in [
        ([0.005, -0.005], false),
        ([0.25, 0.], true),
        ([0., -0.5], true),
    ] {
        let mut rocking = crate::sim::rocking::RockingState::default();
        rocking.set_angles_native_for_test(angles);
        let record = ObjectRecord::of_test_with_rocking(&hover, rocking);
        let slope = body_slope(&terrain, &hover, angles);
        let pose = ground_pose_with_angles(&record, slope, 0, angles);
        assert_eq!(pose.is_some(), tilted, "{angles:?}");
        assert_eq!(turret_images_cached(&record, slope), !tilted, "{angles:?}");
        assert_eq!(shadow_slope(&terrain, &hover), RAMP);
        if let Some(pose) = pose {
            assert_eq!(slope, UnitRenderSlopeState::Stable(0), "{angles:?}");
            assert_eq!(pose.angles, angles);
            assert!(pose.slope_blend.is_none());
        } else {
            assert_eq!(slope, UnitRenderSlopeState::Stable(RAMP), "{angles:?}");
        }
    }
}

/// Hover's rocking arm makes two products, `(lift * facing) * frame`
/// (`0x00514262`, `0x00514270`), from the same lift, frame and
/// `0x0055A730` facing calls as Drive's three-product arm, whose slope-0
/// identity (`0x004B01A9`) is the only difference. On every executed Drive
/// slope-0 tilt row the two-product form reproduces Drive's native bits, and
/// so does the shared owner a rocking Hover draws through.
#[test]
fn hover_rocking_matrix_is_the_shared_ground_owner_at_slope_zero() {
    use crate::map::voxel_pose::{
        ground_locomotor_matrix, voxel_body_facing, voxel_tilt_applies, voxel_tilt_frame,
    };
    use crate::render::ship_pose_tests::{native_drive_corpus, native_ground_pose};
    let bits = |matrix: glam::Mat4| {
        (0..3)
            .flat_map(|row| (0..4).map(move |col| matrix.col(col)[row].to_bits()))
            .collect::<Vec<_>>()
    };
    let product = |left, right| crate::util::native_affine::matrix_product(left, right).unwrap();
    let mut compared = 0;
    for row in native_drive_corpus()["cases"].as_array().unwrap() {
        let input = &row["input"];
        let pose = native_ground_pose(input);
        if input["slope"] != 0 || pose.slope_blend.is_some() || !voxel_tilt_applies(pose.angles) {
            continue;
        }
        let half_sizes: [f32; 2] = std::array::from_fn(|i| {
            f64::from_bits(
                u64::from_str_radix(row["drive"]["half_size_bits"][i].as_str().unwrap(), 16)
                    .unwrap(),
            ) as f32
        });
        let step = crate::render::vxl_raster::voxel_facing_step(pose.body_facing);
        let (lift, frame) = voxel_tilt_frame(pose.angles, half_sizes);
        let hover = product(product(lift, voxel_body_facing(step)), frame);
        let name = input["name"].as_str().unwrap();
        assert_eq!(
            serde_json::json!(bits(hover)),
            row["drive"]["matrix_bits"],
            "{name}"
        );
        assert_eq!(
            bits(ground_locomotor_matrix(
                0,
                None,
                step,
                pose.angles,
                half_sizes
            )),
            bits(hover),
            "{name}"
        );
        compared += 1;
    }
    assert_eq!(compared, 4);
}

/// The retail Hover users, through the production `Locomotor=` reader. ROBO
/// has a turret, so its rocking draws through the per-part ground pose, not a
/// composite.
#[test]
fn retail_hover_types_are_the_four_amphibious_hovers() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut hovers: Vec<&str> = battle
        .rules
        .all_objects()
        .filter(|object| object.locomotor == LocomotorKind::Hover)
        .map(|object| object.id.as_str())
        .collect();
    hovers.sort_unstable();
    assert_eq!(hovers, ["LCRF", "ROBO", "SAPC", "YHVR"]);
    assert!(battle.rules.object("ROBO").unwrap().has_turret);
}

/// A Drive hull crossing a ramp still has its three-frame blend state, but its
/// body keeps drawing the settled atlas shape: in play the live pose page made
/// the hull jump at the transition.
#[test]
fn a_ramp_transition_keeps_the_settled_atlas_body() {
    let terrain = ramp_terrain();
    let mut tank = hover_on_ramp(&terrain, "MTNK", 0);
    tank.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let record = on(&terrain, &tank);
    let slope = UnitRenderSlopeState::Transition {
        from_slope: 0,
        to_slope: RAMP,
        phase_num: 1,
        phase_den: 3,
    };
    assert!(ground_pose_with_angles(&record, slope, 0, [0.; 2]).is_none());
    assert_eq!(stable_slope_for_key(slope), RAMP);
    // The rocking tilt arm is a different reason to rasterize a live pose;
    // the fix must not disable it.
    assert!(ground_pose_with_angles(&record, slope, 0, [0.25, 0.]).is_some());
}
