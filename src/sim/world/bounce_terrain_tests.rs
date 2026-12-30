use super::*;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::sim::bounce::{BounceOutcome, BounceState};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::sim_object_admission::emit_debris_voxel;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use serde_json::Value;

fn terrain_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        tileset_index: None,
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}

fn body(case: &Value) -> BounceState {
    let floats = |name: &str| {
        std::array::from_fn(|i| {
            NativeF32Bits::from_bits((case[name][i].as_f64().unwrap() as f32).to_bits())
        })
    };
    BounceState::from_native_for_test(
        NativeF64Bits::from_bits(case["elasticity"].as_f64().unwrap().to_bits()),
        NativeF64Bits::from_bits(case["gravity"].as_f64().unwrap().to_bits()),
        NativeF64Bits::POSITIVE_ZERO,
        floats("position"),
        floats("velocity"),
        IDENTITY,
        IDENTITY,
    )
}

/// A zero-spin quaternion: these comparisons read position and velocity only.
const IDENTITY: [NativeF32Bits; 4] = [
    NativeF32Bits::POSITIVE_ZERO,
    NativeF32Bits::POSITIVE_ZERO,
    NativeF32Bits::POSITIVE_ZERO,
    NativeF32Bits::ONE,
];
fn fixture(case: &Value) -> Simulation {
    let rows = case["cells"].as_array().unwrap();
    let width = rows
        .iter()
        .map(|c| c[0].as_u64().unwrap() as u16 + 1)
        .max()
        .unwrap_or(1);
    let height = rows
        .iter()
        .map(|c| c[1].as_u64().unwrap() as u16 + 1)
        .max()
        .unwrap_or(1);
    let mut cells: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| terrain_cell(x, y)))
        .collect();
    let mut allocated = Vec::new();
    let mut overlays = OverlayGrid::new(width, height);
    for row in rows {
        let x = row[0].as_u64().unwrap() as u16;
        let y = row[1].as_u64().unwrap() as u16;
        let mut cell = terrain_cell(x, y);
        cell.level = row[2].as_i64().unwrap() as u8;
        cell.slope_type = row[3].as_u64().unwrap() as u8;
        cell.bridge_facts.raw_flags = row[4].as_u64().unwrap() as u32;
        // Deliberately keep the broader metadata true for lowwood237: raw100
        // alone must select the deck plane.
        cell.has_bridge_deck =
            cell.bridge_facts.raw_flags & 256 != 0 || row[5].as_i64() == Some(237);
        let overlay = row[5].as_i64().unwrap();
        overlays.cell_mut_for_test(x, y).overlay_id = (overlay >= 0).then_some(overlay as u16);
        cells[usize::from(y) * usize::from(width) + usize::from(x)] = cell;
        allocated.push((x, y));
    }
    let mut grid = ResolvedTerrainGrid::from_cells(width, height, cells);
    grid.test_set_native_allocated_cells(&allocated);
    grid.test_set_dummy_cell_level_slope(
        case["dummy_level"].as_i64().unwrap() as i8,
        case["dummy_slope"].as_u64().unwrap() as u8,
    );
    grid.shared_cell_dummy()
        .set_bridge_flags_0x1180(case["dummy_flags"].as_u64().unwrap() as u32);
    grid.shared_cell_dummy().stamp_coord(1234, -2345);
    let mut sim = Simulation::new();
    sim.map.resolved_terrain = Some(grid);
    sim.map.overlay_grid = Some(overlays);
    if let Some(objects) = case["objects"].as_array() {
        for kind in objects {
            let name = kind.as_str().unwrap();
            let id = sim.substrate.allocate_stable_id();
            let owner = sim.interner.intern("Neutral");
            let type_ref = sim.interner.intern(name);
            let category = if name == "nonbuilding" {
                EntityCategory::Unit
            } else {
                EntityCategory::Structure
            };
            let entity = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                id,
                0,
                0,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                type_ref,
                category,
                0,
                0,
                false,
            );
            sim.substrate.entities.insert_pair(entity);
            sim.occupancy_mut().add(
                0,
                0,
                id,
                MovementLayer::Ground,
                None,
                crate::sim::occupancy::CellListInsertion::from_category(category),
            );
        }
    }
    sim
}
/// Debris bounces off the ramp table row the cell answers with.
#[test]
fn debris_bounces_off_the_phobos_ramp() {
    let mut sim = Simulation::new();
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_flat_ground_grid(4));
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    terrain.cell_mut_for_test(1, 1).unwrap().slope_type = 3;
    terrain.cell_mut_for_test(2, 1).unwrap().slope_type = 7;
    let mut rules = fixture_rules();
    for (phobos, expected) in [(false, [3, 7]), (true, [23, 7])] {
        rules.set_phobos_for_test(phobos);
        let terrain = ResolvedBounceTerrain {
            occupancy: &sim.substrate.occupancy,
            entities: &sim.substrate.entities,
            interner: &sim.interner,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: None,
            rules: &rules,
        };
        let ramps = [1, 2].map(|x| terrain.ramp(IVec3::new(x * 256 + 128, 384, 0)));
        assert_eq!(ramps, expected, "phobos={phobos}");
    }
}

#[test]
fn native_bounce_ground_deck_contacts_match_original_update() {
    let cases: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/bounce_height.json",
    ))
    .unwrap();
    assert_eq!(cases.as_array().unwrap().len(), 48);
    let rules = fixture_rules();
    let native_case = |name: &str| {
        cases
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["name"] == name)
            .unwrap()
    };
    let mut issues = Vec::new();
    macro_rules! check_eq {
        ($actual:expr,$expected:expr,$($message:tt)*) => {{
            let(actual,expected)=(&$actual,&$expected);
            if actual != expected {issues.push(format!("{}: {:?} != {:?}",format!($($message)*),actual,expected));}
        }};
    }
    for case in cases.as_array().unwrap() {
        let sim = fixture(case);
        let terrain = ResolvedBounceTerrain {
            occupancy: &sim.substrate.occupancy,
            entities: &sim.substrate.entities,
            interner: &sim.interner,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: sim.map.overlay_grid.as_ref(),
            rules: &rules,
        };
        let mut state = body(case);
        // The ground observation is compared on a separate fixture so it cannot
        // pre-stamp the live transaction's dummy or mask the ordering check.
        let ground_sim = fixture(case);
        let ground_terrain = {
            let sim = &ground_sim;
            ResolvedBounceTerrain {
                occupancy: &sim.substrate.occupancy,
                entities: &sim.substrate.entities,
                interner: &sim.interner,
                terrain: sim.map.resolved_terrain.as_ref(),
                overlays: sim.map.overlay_grid.as_ref(),
                rules: &rules,
            }
        };
        let query = &case["events"][0];
        check_eq!(
            ground_terrain.ground_height_leptons(IVec3::new(
                query[1].as_i64().unwrap() as i32,
                query[2].as_i64().unwrap() as i32,
                query[3].as_i64().unwrap() as i32
            )),
            case["ground_z"].as_i64().unwrap() as i32,
            "{} ground",
            case["name"]
        );
        let terrain = RecordingTerrain {
            inner: terrain,
            events: Default::default(),
        };
        let outcome = state.update(&terrain).unwrap();
        // Ares 3.0 CellClass_AttachesToNeighbourOverlay 10015740 (hook
        // 0x480534) answers the any-wall query by `Wall=`, which the retail
        // GASAND has: the sandbag cell then takes the update the native wall
        // case (same cell, GAWALL) records.
        let expected = if rules.ares() && case["name"] == "sandbag" {
            native_case("wall")
        } else {
            case
        };
        check_eq!(
            serde_json::Value::Array(terrain.events.into_inner()),
            expected["events"],
            "{} lookup order",
            case["name"]
        );
        let native_outcome = match outcome {
            BounceOutcome::Falling => 0,
            BounceOutcome::Bounced => 1,
            BounceOutcome::Stopped => 2,
        };
        check_eq!(
            native_outcome,
            expected["outcome"].as_u64().unwrap(),
            "{} outcome",
            case["name"]
        );
        for (key, values) in [
            ("position_bits", state.position()),
            ("velocity_bits", state.velocity()),
        ] {
            for i in 0..3 {
                let actual = values[i].bits();
                let native_bits = expected[key][i].as_u64().unwrap() as u32;
                if key == "velocity_bits" {
                    // Existing flat reflection collapses identity matrices and
                    // loses native signed zero. Physics-bit parity is excluded;
                    // require exact finite numeric equality, no tolerance.
                    check_eq!(
                        f32::from_bits(actual),
                        f32::from_bits(native_bits),
                        "{} {key}[{i}] (signed zero excluded)",
                        case["name"]
                    );
                } else {
                    check_eq!(actual, native_bits, "{} {key}[{i}]", case["name"]);
                }
            }
        }
        let actual = sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .dummy_cell_requested_coord();
        check_eq!(
            actual,
            (
                expected["dummy_coord"][0].as_i64().unwrap() as i32,
                expected["dummy_coord"][1].as_i64().unwrap() as i32
            ),
            "{} dummy",
            case["name"]
        );
    }
    assert!(issues.is_empty(), "{}", issues.join("\n"));
}

/// The oracle's overlay indices in the retail `[OverlayTypes]` declaration
/// order: GASAND 0, GAWALL 2, NAWALL 26 and GAFWLL 243 are `Wall=yes`,
/// BRIDGEB1 237 is not. The stock any-wall query tests the raw indices; the
/// Ares one (hook 0x480534) reads these flags.
fn fixture_overlay_types() -> String {
    let name = |index: usize| match index {
        0 => "GASAND".to_owned(),
        2 => "GAWALL".to_owned(),
        26 => "NAWALL".to_owned(),
        237 => "BRIDGEB1".to_owned(),
        243 => "GAFWLL".to_owned(),
        _ => format!("OVERLAY{index}"),
    };
    let mut text = String::from("[OverlayTypes]\n");
    for index in 0..=243 {
        text.push_str(&format!("{index}={}\n", name(index)));
    }
    for wall in ["GASAND", "GAWALL", "NAWALL", "GAFWLL"] {
        text.push_str(&format!("[{wall}]\nWall=yes\n"));
    }
    text
}

fn fixture_rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(&crate::rules::ini_parser::IniFile::from_str(&format!(
        "{}[BuildingTypes]\n0=building\n1=undeploy\n2=large_undeploy\n[VehicleTypes]\n0=nonbuilding\n[building]\nName=Building\n[undeploy]\nUndeploysInto=nonbuilding\n[large_undeploy]\nUndeploysInto=nonbuilding\n[nonbuilding]\nSpeed=5\n[VoxelAnims]\n0=TIRE\n[TIRE]\nElasticity=0.8\nMinZVel=28\nMaxZVel=32\nMaxXYVel=10\nDuration=150\n", fixture_overlay_types())), &crate::rules::ini_parser::IniFile::from_str("[building]\nFoundation=1x1\n[undeploy]\nFoundation=1x1\n[large_undeploy]\nFoundation=2x2\n")).unwrap()
}
struct RecordingTerrain<'a> {
    inner: ResolvedBounceTerrain<'a>,
    events: std::cell::RefCell<Vec<Value>>,
}
impl RecordingTerrain<'_> {
    fn query(&self, address: &str, c: IVec3) {
        self.events
            .borrow_mut()
            .push(serde_json::json!([address, c.x, c.y, c.z]));
    }
}
impl<'a> BounceTerrain for RecordingTerrain<'a> {
    type Cell = CellRef<'a>;
    fn select_cell(&self, c: IVec3) -> Self::Cell {
        self.query("0x565730", c);
        self.inner.select_cell(c)
    }
    fn ground_height_leptons(&self, c: IVec3) -> i32 {
        self.query("0x578080", c);
        self.inner.ground_height_leptons(c)
    }
    fn selected_is_bridge(&self, c: &Self::Cell) -> bool {
        self.inner.selected_is_bridge(c)
    }
    fn cell_height_level(&self, c: IVec3) -> i32 {
        self.query("0x565730", c);
        self.inner.cell_height_level(c)
    }
    fn ramp(&self, c: IVec3) -> u8 {
        self.query("0x565730", c);
        self.inner.ramp(c)
    }
    fn cliff_face_direction(&self, c: IVec3, previous: IVec3) -> Option<u8> {
        self.inner.cliff_face_direction(c, previous)
    }
    fn is_water(&self, c: IVec3) -> bool {
        self.query("0x565730", c);
        self.inner.is_water(c)
    }
    fn has_bounce_surface(&self, c: &Self::Cell) -> bool {
        let (x, y, dummy, has_building) = match c {
            CellRef::Dummy { cell } => {
                let (x, y) = cell.snapshot().coord;
                (x, y, true, false)
            }
            CellRef::Real(cell) => {
                let has = self
                    .inner
                    .occupancy
                    .first_building_on_layer(cell.rx, cell.ry, MovementLayer::Ground)
                    .is_some();
                (i32::from(cell.rx), i32::from(cell.ry), false, has)
            }
        };
        self.events
            .borrow_mut()
            .push(serde_json::json!(["0x47c520", x, y, dummy]));
        if !has_building {
            self.events
                .borrow_mut()
                .push(serde_json::json!(["0x480510", x, y, dummy]));
        }
        self.inner.has_bounce_surface(c)
    }
}

#[test]
fn voxel_anim_logic_visit_delivers_native_deck_height_and_low_bridge_selection() {
    let cases: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/bounce_height.json",
    ))
    .unwrap();
    let rules = fixture_rules();
    let type_id = rules.voxel_anim_type_id_by_name("TIRE").unwrap();
    let kind = rules.voxel_anim_type(type_id);
    for name in [
        "deck_fall",
        "deck_rest",
        "low_wood_no_deck",
        "objects_undeploy",
        "objects_building",
    ] {
        let case = cases
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap();
        let mut sim = fixture(case);
        emit_debris_voxel(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &sim.map.resolved_terrain,
            &mut sim.alpha_shapes,
            type_id,
            kind,
            None,
            IVec3::ZERO,
            true,
            &mut Vec::new(),
            &rules,
        )
        .unwrap();
        let id = sim.substrate.voxel_anims.ids()[0];
        // This terrain-consumer fixture supplies the independently captured
        // Bounce body after the ordinary constructor has admitted the object.
        sim.substrate
            .voxel_anims
            .get_mut(id)
            .unwrap()
            .set_bounce_for_test(body(case));
        assert!(sim.live_object_order_snapshot().contains(&id));
        let before = sim.state_hash();
        sim.visit_voxel_anim(id, &rules, &mut crate::sim::world::FrameEffects::default())
            .unwrap();
        sim.process_pending_delete_with(
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
            1,
            sim.session().started(),
        );
        let actual = sim.substrate.voxel_anims.get(id).unwrap();
        assert_eq!(
            actual.duration(),
            if case["outcome"].as_u64() == Some(2) {
                0
            } else {
                149
            },
            "{name} host stop duration"
        );
        for i in 0..3 {
            assert_eq!(
                actual.bounce().position()[i].bits(),
                case["position_bits"][i].as_u64().unwrap() as u32,
                "{name} position"
            );
        }
        assert_ne!(before, sim.state_hash(), "{name} persistent result");
    }
}

const FLIGHT_CENTER: i32 = 100;

/// The 25x25 block of supplied cells `anim_bouncer_flight.py`'s `machine`
/// builds around its supplied center (the ordinary corpus uses100,100),
/// resolving to the dummy cell elsewhere.
fn flight_sim(terrain_name: &str, center: i32) -> Simulation {
    const RADIUS: i32 = 12;
    let level = |x: i32, y: i32| {
        let ring = (x - center).abs().max((y - center).abs());
        match terrain_name {
            "flat0" => 0,
            "flat2" => 2,
            "mesa" => 4 * u8::from(ring <= 1),
            "pit" => 4 * u8::from(ring > 2),
            other => panic!("unknown terrain {other}"),
        }
    };
    let size = (center + RADIUS + 1) as u16;
    let mut cells: Vec<_> = (0..size)
        .flat_map(|y| (0..size).map(move |x| terrain_cell(x, y)))
        .collect();
    let mut allocated = Vec::new();
    for y in center - RADIUS..=center + RADIUS {
        for x in center - RADIUS..=center + RADIUS {
            let cell = &mut cells[y as usize * usize::from(size) + x as usize];
            cell.level = level(x, y);
            allocated.push((x as u16, y as u16));
        }
    }
    let mut grid = ResolvedTerrainGrid::from_cells(size, size, cells);
    grid.test_set_native_allocated_cells(&allocated);
    grid.test_set_dummy_cell_level_slope(0, 0);
    let mut sim = Simulation::new();
    sim.map.resolved_terrain = Some(grid);
    sim.map.overlay_grid = Some(OverlayGrid::new(size, size));
    sim
}

fn hex_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
        .collect()
}

/// The 0x50-byte native body, field for field.
fn native_body(bytes: &[u8]) -> BounceState {
    let f64_at = |at: usize| {
        NativeF64Bits::from_bits(u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()))
    };
    let f32_at = |at: usize| {
        NativeF32Bits::from_bits(u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()))
    };
    BounceState::from_native_for_test(
        f64_at(0),
        f64_at(8),
        f64_at(0x10),
        std::array::from_fn(|axis| f32_at(0x18 + axis * 4)),
        std::array::from_fn(|axis| f32_at(0x24 + axis * 4)),
        std::array::from_fn(|i| f32_at(0x30 + i * 4)),
        std::array::from_fn(|i| f32_at(0x40 + i * 4)),
    )
}

fn outcome_code(outcome: BounceOutcome) -> i64 {
    match outcome {
        BounceOutcome::Falling => 0,
        BounceOutcome::Bounced => 1,
        BounceOutcome::Stopped => 2,
    }
}

/// A stock debris chunk's whole flight (`tools/spatial_oracle/anim_bouncer_flight.py`):
/// DBRIS1LG/SM bodies from the constructor's own launch, `BounceClass::Update`
/// once per tick until it reports contact, over flat level-0 and level-2
/// ground, off a level-4 mesa and inside a level-4-walled pit. Every tick's
/// verdict, truncated coordinate and position bits match; velocity matches
/// numerically (the flat reflection's signed zero, as above). A flight that
/// ends at its first contact also ends with the native quaternions: these
/// chunks spin by a zero angle, so only the signs of their zeros move.
#[test]
fn a_debris_chunk_flight_matches_original_update() {
    let rows: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/anim_bouncer_flight.json",
    ))
    .unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 64);
    let mut issues = Vec::new();
    let mut quaternion_rows = 0;
    for row in rows {
        let input = &row["input"];
        let sim = flight_sim(input["terrain"].as_str().unwrap(), FLIGHT_CENTER);
        let terrain = ResolvedBounceTerrain {
            occupancy: &sim.substrate.occupancy,
            entities: &sim.substrate.entities,
            interner: &sim.interner,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: sim.map.overlay_grid.as_ref(),
            rules: crate::rules::ruleset::RuleSet::empty_for_test(),
        };
        let mut state = native_body(&hex_bytes(row["launch_body_hex"].as_str().unwrap()));
        let native_ticks = row["ticks"].as_array().unwrap();
        let mut ran = 0;
        for (tick, native) in native_ticks.iter().enumerate() {
            let native = native.as_array().unwrap();
            let at = |i: usize| native[i].as_i64().unwrap();
            let outcome = outcome_code(state.update(&terrain).unwrap());
            ran += 1;
            let coord = state.position_leptons();
            let actual = (outcome, coord.x, coord.y, coord.z);
            let expected = (at(0), at(1) as i32, at(2) as i32, at(3) as i32);
            if actual != expected {
                issues.push(format!(
                    "{input} tick {}: {actual:?} != {expected:?}",
                    tick + 1
                ));
                break;
            }
            for axis in 0..3 {
                let position = state.position()[axis].bits();
                let velocity = f32::from_bits(state.velocity()[axis].bits());
                if position != at(4 + axis) as u32
                    || velocity != f32::from_bits(at(7 + axis) as u32)
                {
                    issues.push(format!("{input} tick {} axis {axis} bits", tick + 1));
                }
            }
            if outcome != 0 {
                break;
            }
        }
        if ran == native_ticks.len() {
            quaternion_rows += 1;
            let native = native_body(&hex_bytes(row["final_body_hex"].as_str().unwrap()));
            if (state.orientation(), state.rotation()) != (native.orientation(), native.rotation())
            {
                issues.push(format!("{input} final quaternions"));
            }
        }
    }
    assert!(quaternion_rows > 0);
    assert!(issues.is_empty(), "{}", issues.join("\n"));
}

/// A spinning `[TIRE]`-like piece's whole flight (`tools/spatial_oracle/
/// bounce_tumble.py` `flight`): the body Init built, then `BounceClass::Update`
/// and `GetDrawingMatrix` every tick on flat ground through bounces to rest.
/// Every tick's verdict, position, orientation, rotation and drawing matrix
/// match bit for bit.
#[test]
fn a_spinning_piece_tumbles_like_the_original() {
    let golden: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/bounce_tumble.json",
    ))
    .unwrap();
    let sim = flight_sim("flat0", FLIGHT_CENTER);
    let terrain = ResolvedBounceTerrain {
        occupancy: &sim.substrate.occupancy,
        entities: &sim.substrate.entities,
        interner: &sim.interner,
        terrain: sim.map.resolved_terrain.as_ref(),
        overlays: sim.map.overlay_grid.as_ref(),
        rules: crate::rules::ruleset::RuleSet::empty_for_test(),
    };
    let mut bounces = 0;
    for row in golden["flight"].as_array().unwrap() {
        let input = &row["input"];
        let mut state = native_body(&hex_bytes(row["init_body_hex"].as_str().unwrap()));
        for (tick, native) in row["ticks"].as_array().unwrap().iter().enumerate() {
            let native: Vec<u32> = native
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_u64().unwrap() as u32)
                .collect();
            let outcome = outcome_code(state.update(&terrain).unwrap());
            bounces += usize::from(outcome == 1);
            let matrix = state.drawing_matrix().unwrap().map(NativeF32Bits::bits);
            let context = format!("{input} tick {}", tick + 1);
            assert_eq!(outcome, i64::from(native[0]), "{context}");
            assert_eq!(
                state.orientation().map(NativeF32Bits::bits),
                native[1..5],
                "{context}"
            );
            assert_eq!(
                state.rotation().map(NativeF32Bits::bits),
                native[5..9],
                "{context}"
            );
            assert_eq!(matrix, native[9..21], "{context}");
        }
        let native = native_body(&hex_bytes(row["final_body_hex"].as_str().unwrap()));
        assert_eq!(state.position(), native.position(), "{input}");
    }
    assert!(
        bounces > 32,
        "the rows cover the bounce arm's spin reversal"
    );
}

#[path = "meteor_numeric_tests.rs"]
mod meteor_tests;
