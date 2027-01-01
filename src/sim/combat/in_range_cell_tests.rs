//! Full original InRange6F7220 comparisons on physical FV/HoverMissile.
//! Sparse map membership, object placement and every row's range/minimum fields
//! are supplied controls; retail HoverMissile itself reads Range1536/Minimum256.

use super::tests::flat_terrain;
use super::*;
use crate::sim::intern::test_interner;
use crate::sim::world::Simulation;
use serde::Deserialize;

#[derive(Deserialize)]
struct CellState {
    xy: [i16; 2],
    level: u8,
    flags: u32,
}

#[derive(Deserialize)]
struct Input {
    name: String,
    source_xyz: [i32; 3],
    target_xyz: [i32; 3],
    target_marked: u8,
    target_on_bridge: u8,
    range: i32,
    minimum_range: i32,
    dummy: CellState,
    mapped_source: CellState,
}

#[derive(Deserialize)]
struct Row {
    input: Input,
    result: u8,
    adjusted_target_xyz: Option<[i32; 3]>,
    dummy_xy: [i16; 2],
}

#[derive(Deserialize)]
struct Corpus {
    rows: Vec<Row>,
}

fn reset_dummy(terrain: &ResolvedTerrainGrid, state: &CellState) {
    let dummy = terrain.shared_cell_dummy();
    dummy.stamp_coord(i32::from(state.xy[0]), i32::from(state.xy[1]));
    dummy.set_level_slope(state.level as i8, 0);
    dummy.write_raw_flags(state.flags);
}

fn placed(id: u64, xyz: [i32; 3]) -> GameEntity {
    let [x, y, z] = xyz;
    let mut entity = GameEntity::test_default(id, "FV", "Test", (x / 256) as u16, (y / 256) as u16);
    entity.set_category_for_test(EntityCategory::Unit);
    entity
        .position
        .set_sub_x_for_test(SimFixed::from_num(x % 256));
    entity
        .position
        .set_sub_y_for_test(SimFixed::from_num(y % 256));
    entity.position.set_exact_z_leptons_for_test(Some(z));
    entity
}

fn insert_placed(
    entities: &mut crate::sim::entity_store::EntityStore,
    entity: GameEntity,
    marked: bool,
    on_bridge: bool,
) {
    let id = entities.insert(entity);
    let status = entities.status_mut_for_test(id).unwrap();
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(marked);
    status.set_on_bridge_for_test(on_bridge);
}

#[test]
fn original_fv_range_uses_live_dummy_ground_and_source_bridge_queries() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let mut corpus: Corpus = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/in_range_cell_boundary.json",
    ))
    .unwrap();
    assert_eq!(corpus.rows.len(), 6);
    let ties: Corpus = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fv_cell_attack/range_ties.json",
    ))
    .unwrap();
    assert_eq!(ties.rows.len(), 12);
    corpus.rows.extend(ties.rows);
    assert_eq!(
        rules.object("FV").unwrap().weapon_list[0].as_deref(),
        Some("HoverMissile")
    );
    let ordinary = rules.weapon("HoverMissile").unwrap();
    assert_eq!(ordinary.range_leptons, 1536);
    assert_eq!(ordinary.minimum_range_leptons, 256);
    assert!(
        !rules
            .projectile(ordinary.projectile.as_deref().unwrap())
            .unwrap()
            .arcing
    );

    for row in corpus.rows {
        let input = row.input;
        let [mx, my] = input.mapped_source.xy.map(|value| value as u16);
        let mut terrain = flat_terrain(43, 43);
        let real = terrain.cell_mut_for_test(mx, my).unwrap();
        real.level = input.mapped_source.level;
        real.bridge_facts.raw_flags = input.mapped_source.flags;
        terrain.test_set_native_allocated_cells(&[(mx, my)]);
        reset_dummy(&terrain, &input.dummy);
        let initial_dummy = terrain.shared_cell_dummy().snapshot();
        let actor = placed(100, input.source_xyz);
        let target = placed(200, input.target_xyz);
        let mut world = Simulation::new();
        insert_placed(&mut world.substrate.entities, actor.clone(), true, false);
        insert_placed(
            &mut world.substrate.entities,
            target,
            input.target_marked != 0,
            input.target_on_bridge != 0,
        );
        let interner = test_interner();
        // Match supplied retained fields in the native direct-call fixture,
        // independently of the physical reader values asserted above.
        let mut weapon = ordinary.clone();
        weapon.range_leptons = input.range;
        weapon.minimum_range_leptons = input.minimum_range;
        let target = TargetKind::Entity(200);

        // Execute the same production decision once in each identity domain.
        // Cursor isolation must preserve native answers within its own domain.
        for isolated in [true, false] {
            reset_dummy(&terrain, &input.dummy);
            let cells = if isolated {
                NativeCellQuery::isolated(&terrain)
            } else {
                NativeCellQuery::canonical(&terrain)
            };
            let [x, y, z] = input.source_xyz.map(i64::from);
            assert_eq!(
                compute_in_range_in_query(
                    &actor,
                    (x, y, z),
                    &target,
                    &weapon,
                    &rules,
                    &interner,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    &cells,
                    &LineOfFireInputs::terrain_only(),
                ),
                row.result != 0,
                "{} isolated={isolated}: full range",
                input.name,
            );
            assert_eq!(
                cells.dummy().snapshot().coord,
                (i32::from(row.dummy_xy[0]), i32::from(row.dummy_xy[1])),
                "{} isolated={isolated}: final Dummy",
                input.name,
            );
            if isolated {
                assert_eq!(
                    terrain.shared_cell_dummy().snapshot(),
                    initial_dummy,
                    "{}",
                    input.name
                );
            }
        }
        // Compare the shared target projection separately. The unlimited
        // sentinel has no target projection and is already covered above.
        if let Some(expected) = row.adjusted_target_xyz {
            reset_dummy(&terrain, &input.dummy);
            assert_eq!(
                resolve_target_coords_3d(
                    &target,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    &rules,
                    &interner,
                    &NativeCellQuery::canonical(&terrain),
                ),
                Some((
                    i64::from(expected[0]),
                    i64::from(expected[1]),
                    i64::from(expected[2])
                )),
                "{}: target geometry",
                input.name,
            );
        }
    }
}

/// Native6F77B0/6F7220 and Unit740FD0 on physical Anytown Cells. The
/// values are projected from executed bytes in fv_cell_attack/range.json.gz;
/// this bounded test supplies placement, then uses the production source/range
/// pair with the real retail FV weapon reader.
#[test]
fn original_fv_cell_range_matches_bridge_states_and_boundaries() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fv_cell_attack/range_vectors.json",
    ))
    .unwrap();
    let weapon = rules.weapon("HoverMissile").unwrap();
    assert_eq!(
        (weapon.range_leptons, weapon.minimum_range_leptons),
        (1536, 256)
    );
    for row in corpus["rows"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        let mut terrain = flat_terrain(90, 58);
        terrain.set_projectile_water_set_base(row["water_base"].as_i64().unwrap() as i32);
        let mut allocated = Vec::new();
        for cell in row["cells"].as_array().unwrap() {
            let xy = (
                cell["coord"][0].as_u64().unwrap() as u16,
                cell["coord"][1].as_u64().unwrap() as u16,
            );
            allocated.push(xy);
            let out = terrain.cell_mut_for_test(xy.0, xy.1).unwrap();
            out.level = cell["level"].as_u64().unwrap() as u8;
            out.slope_type = cell["slope"].as_u64().unwrap() as u8;
            out.final_tile_index = cell["tile"].as_i64().unwrap() as i32;
            out.bridge_facts.raw_flags = cell["flags"].as_u64().unwrap() as u32;
        }
        terrain.test_set_native_allocated_cells(&allocated);
        let xyz = std::array::from_fn(|i| row["source_xyz"][i].as_i64().unwrap() as i32);
        let actor = placed(100, xyz);
        let target_xy = (
            row["target"][0].as_u64().unwrap() as u16,
            row["target"][1].as_u64().unwrap() as u16,
        );
        // The legacy render/placement deck bit must not replace Cell+50's
        // WaterSet gate or Cell+140's structural flag in either query domain.
        terrain
            .cell_mut_for_test(target_xy.0, target_xy.1)
            .unwrap()
            .has_bridge_deck = true;
        let target = TargetKind::Cell(target_xy.0, target_xy.1);
        let mut world = Simulation::new();
        insert_placed(&mut world.substrate.entities, actor.clone(), true, false);
        let interner = test_interner();
        for isolated in [true, false] {
            let cells = if isolated {
                NativeCellQuery::isolated(&terrain)
            } else {
                NativeCellQuery::canonical(&terrain)
            };
            let source = fire_source_coords_in_query(
                &actor,
                &target,
                weapon,
                &world.substrate.entities,
                &world.terrain_objects,
                &cells,
                (&rules, &interner),
            )
            .unwrap();
            let geometry = resolve_target_coords_3d(
                &target,
                &world.substrate.entities,
                &world.terrain_objects,
                &rules,
                &interner,
                &cells,
            )
            .unwrap();
            assert_eq!(
                serde_json::json!([geometry.0, geometry.1, geometry.2]),
                row["target_geometry"],
                "{name}: geometry"
            );
            assert_eq!(
                compute_in_range_in_query(
                    &actor,
                    source,
                    &target,
                    weapon,
                    &rules,
                    &interner,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    &cells,
                    &LineOfFireInputs::terrain_only()
                ),
                row["in_range"] == 1,
                "{name}: isolated={isolated}",
            );
        }
    }
}

/// NPatch (NPExt bug-fix changelog item 84, issue #2948): an arcing
/// projectile with `SubjectToCliffs=no` may fire at a unit three or more
/// levels up on a structural bridge; native refuses regardless of the
/// flag, and a cliff-respecting arcing projectile stays refused.
#[test]
fn npatch_arcing_subject_to_cliffs_no_shells_an_elevated_bridge() {
    use crate::rules::ini_parser::IniFile;
    use crate::util::lepton::LEPTONS_PER_LEVEL;
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[ProjectileTypes]\n0=FREE\n1=WALL\n[WeaponTypes]\n0=ARC\n1=ARC2\n[VehicleTypes]\n0=HOWI\n[HOWI]\nStrength=300\nSpeed=6\nSight=10\nPrimary=ARC\nSecondary=ARC2\n\
         [ARC]\nDamage=110\nROF=50\nRange=12\nProjectile=FREE\nWarhead=WH\n\
         [ARC2]\nDamage=110\nROF=50\nRange=12\nProjectile=WALL\nWarhead=WH\n\
         [WH]\nCellSpread=0\nVersus.none=100%\nVersus.steel=100%\n\
         [FREE]\nArcing=yes\nSubjectToCliffs=no\nSubjectToWalls=no\n\
         [WALL]\nArcing=yes\nSubjectToCliffs=yes\nSubjectToWalls=no\n",
    ))
    .unwrap();
    rules.set_npatch_for_test(true);
    let interner = test_interner();
    let mut terrain = flat_terrain(43, 43);
    let deck = terrain.cell_mut_for_test(12, 10).unwrap();
    deck.level = 3;
    deck.bridge_facts.raw_flags = 0x100;
    terrain.test_set_native_allocated_cells(&[(12, 10)]);
    let cells = NativeCellQuery::canonical(&terrain);
    let mut world = Simulation::new();
    let actor = placed(100, [10 * 256, 10 * 256, 0]);
    insert_placed(&mut world.substrate.entities, actor.clone(), true, false);
    let mut target = placed(
        200,
        [
            12 * 256 + 128,
            10 * 256 + 128,
            (3 * LEPTONS_PER_LEVEL) as i32,
        ],
    );
    target.set_category_for_test(EntityCategory::Unit);
    insert_placed(&mut world.substrate.entities, target, false, true);
    let target = TargetKind::Entity(200);
    let deck_z = (3 * LEPTONS_PER_LEVEL) as i32;
    for (arc_name, projectile_name, expected) in [("ARC", "FREE", true), ("ARC2", "WALL", false)] {
        let projectile = rules.projectile(projectile_name).unwrap();
        assert!(projectile.arcing, "{projectile_name} is arcing");
        let weapon = rules.weapon(arc_name).unwrap();
        assert_eq!(
            compute_in_range_in_query(
                &actor,
                (10 * 256i64, 10 * 256i64, 0),
                &target,
                weapon,
                &rules,
                &interner,
                &world.substrate.entities,
                &world.terrain_objects,
                &cells,
                &LineOfFireInputs::terrain_only(),
            ),
            expected,
            "{projectile_name}: SubjectToCliffs={}, deck at z={deck_z}",
            projectile.subject_to_cliffs,
        );
    }
}
