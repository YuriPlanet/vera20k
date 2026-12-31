//! Active-retail selected-building bracket producers.
//!
//! Frame-local line commands use the existing selection, Display, projection
//! and surface A/Z owners. There is no bracket raster or retained state here.

use crate::app::presentation::teammate_cursor_marks::TeammateSelection;
use crate::app::presentation::world::PresentationMatch;
use crate::map::entities::EntityCategory;
use crate::render::surface_line::{SurfaceLine, SurfaceLineBlend};
use crate::util::lepton::absolute_leptons_to_screen;
use crate::util::native_x87::adjust_for_z_standard;
use std::collections::BTreeMap;

/// VERA: the box, in leptons, the building's bracket lines draw around a unit
/// a teammate has selected; gamemd has no bracket for units.
const TEAMMATE_INFANTRY_BOX: [i32; 3] = [112, 112, 150];
const TEAMMATE_UNIT_BOX: [i32; 3] = [288, 288, 176];

/// How much nearer than a building's the lines of a unit's box are, in screen
/// rows. A building's lie 14 rows behind the ground they stand on, which hides
/// its lower corners; a unit's box is too small to do without them.
const TEAMMATE_UNIT_NEARER: i32 = 32;

/// Tactical 6D913C/6D9153 submits both before this parent's body.
/// The separate retained Display sweep 6D9789 repeats extras.
#[derive(Debug, Default)]
pub(crate) struct BuildingBracketLines {
    pub behind: Vec<SurfaceLine>,
    pub extras: Vec<SurfaceLine>,
}

/// The stub's share of its edge: a quarter, and a third around a unit.
const BUILDING_STUB: i32 = 4;
const TEAMMATE_UNIT_STUB: i32 = 3;

/// Quarter-stub arithmetic shared by `6F5EF0` and the three inline Extras
/// stubs: wrap in world leptons before signed division. Higher-Z endpoint
/// first; equal-Z uses the quarter first. Shared `4BFD30` clips and rasterizes.
fn push_stub(
    lines: &mut Vec<SurfaceLine>,
    corner: [i32; 3],
    toward: [i32; 3],
    camera: [i32; 2],
    color: u16,
    share: i32,
) {
    let quarter: [i32; 3] = std::array::from_fn(|axis| {
        corner[axis]
            .wrapping_mul(share - 1)
            .wrapping_add(toward[axis])
            / share
    });
    let (from, to) = if corner[2] > quarter[2] {
        (corner, quarter)
    } else {
        (quarter, corner)
    };
    // Tactical 6DBB60: projection and 14 - AdjustForZ(Z) per endpoint.
    // The shared projection and camera both use VERA's +15 world-row frame.
    let project = |coord: [i32; 3]| {
        let (x, y) = absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
        [
            (x as i32).wrapping_sub(camera[0]),
            (y as i32).wrapping_sub(camera[1]),
        ]
    };
    lines.push(SurfaceLine {
        from: project(from),
        to: project(to),
        z_adjust: [
            14i32.wrapping_sub(adjust_for_z_standard(from[2])),
            14i32.wrapping_sub(adjust_for_z_standard(to[2])),
        ],
        blend: SurfaceLineBlend::Replace(color),
    });
}

/// Techno DrawBracketCorner @0x006F5EF0 emits both ends in this order.
fn push_corner(
    lines: &mut Vec<SurfaceLine>,
    from: [i32; 3],
    to: [i32; 3],
    camera: [i32; 2],
    color: u16,
) {
    push_stub(lines, from, to, camera, color, BUILDING_STUB);
    push_stub(lines, to, from, camera, color, BUILDING_STUB);
}

/// The box's eight corners, four above and four below.
fn box_corners(center: [i32; 3], dimensions: [i32; 3]) -> ([[i32; 3]; 4], [[i32; 3]; 4]) {
    let half_width = dimensions[0] / 2;
    let half_height = dimensions[1] / 2;
    let x0 = center[0].wrapping_sub(half_width);
    let x1 = center[0].wrapping_add(half_width);
    let y0 = center[1].wrapping_sub(half_height);
    let y1 = center[1].wrapping_add(half_height);
    let ground = [
        [x0, y0, center[2]],
        [x1, y0, center[2]],
        [x0, y1, center[2]],
        [x1, y1, center[2]],
    ];
    let roof = ground.map(|p| [p[0], p[1], p[2].wrapping_add(dimensions[2])]);
    (ground, roof)
}

/// VERA: the building's bracket look around a unit, with all eight corners:
/// the far edges before the unit's body, the near ones over it.
fn unit_bracket_lines(
    center: [i32; 3],
    dimensions: [i32; 3],
    camera: [i32; 2],
    color: u16,
) -> BuildingBracketLines {
    let (ground, roof) = box_corners(center, dimensions);
    let mut out = BuildingBracketLines::default();
    let behind = [
        (ground[0], roof[0]),
        (ground[0], ground[1]),
        (ground[0], ground[2]),
        (roof[0], roof[2]),
        (roof[0], roof[1]),
    ];
    let extras = [
        (ground[3], ground[2]),
        (ground[3], ground[1]),
        (ground[2], roof[2]),
        (ground[1], roof[1]),
        (ground[3], roof[3]),
        (roof[1], roof[3]),
        (roof[2], roof[3]),
    ];
    for (lines, edges) in [
        (&mut out.behind, behind.as_slice()),
        (&mut out.extras, extras.as_slice()),
    ] {
        for &(from, to) in edges {
            push_stub(lines, from, to, camera, color, TEAMMATE_UNIT_STUB);
            push_stub(lines, to, from, camera, color, TEAMMATE_UNIT_STUB);
        }
        for line in lines {
            line.z_adjust = line.z_adjust.map(|z| z.wrapping_sub(TEAMMATE_UNIT_NEARER));
        }
    }
    out
}

/// DrawBehind @0x006F60D0 / selected-Building DrawExtras 6F539C..6F59FD.
/// Building vtable 7E3EBC +10C/+110 inherits these Techno functions. Original
/// execution: procedural_drawing_oracle/building_brackets.json.
///
/// This ordinary selected-building route submits ten behind/eleven extras stubs;
/// actual body/BUILDNGZ and shared surface A/Z decide their visible pixels.
pub(super) fn building_bracket_lines(
    center: [i32; 3],
    dimensions: [i32; 3],
    camera: [i32; 2],
    color: u16,
) -> BuildingBracketLines {
    let (ground, roof) = box_corners(center, dimensions);
    let mut out = BuildingBracketLines {
        behind: Vec::with_capacity(10),
        extras: Vec::with_capacity(11),
    };
    // 6F623C/62D8/6378/6406/648F, original submission order.
    for (from, to) in [
        (ground[0], roof[0]),
        (ground[0], ground[1]),
        (ground[0], ground[2]),
        (roof[0], roof[2]),
        (roof[0], roof[1]),
    ] {
        push_corner(&mut out.behind, from, to, camera, color);
    }
    // 6F54B7/5531/55C1/5639, then inline 57A0/58CD/59E4. The dominated
    // RTTI15 arm and 6F6030 are not reached by this stable Building receiver.
    for (from, to) in [
        (ground[3], ground[2]),
        (ground[3], ground[1]),
        (ground[2], roof[2]),
        (ground[1], roof[1]),
    ] {
        push_corner(&mut out.extras, from, to, camera, color);
    }
    for (from, to) in [(ground[3], roof[3]), (roof[1], roof[3]), (roof[2], roof[3])] {
        push_stub(&mut out.extras, from, to, camera, color, BUILDING_STUB);
    }
    out
}

/// Prepare selected-building commands keyed by existing entity identity.
/// The Display planner consumes only admitted parents in its retained order;
/// entity storage order never becomes drawing order. Rebuilt every frame,
/// deselection/Display removal/camera rejection retain no bracket state.
///
/// Palette entries are the existing PALETTE.PAL Convert's packed indices 15/12.
/// GetHeight 5F5F40 chooses 12 below -4; DrawExtras 6F51AA skips sinking objects.
pub(crate) fn build_selection_bracket_lines(
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    camera: [i32; 2],
    palette: [u16; 2],
    parents: impl IntoIterator<Item = u64>,
    teammates: &TeammateSelection,
) -> BTreeMap<u64, BuildingBracketLines> {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return BTreeMap::new();
    };
    let Some(rules) = rules else {
        return BTreeMap::new();
    };
    let Some(frame) = match_state
        .match_presentation
        .frame(&match_state.sim_runtime)
    else {
        return BTreeMap::new();
    };
    parents
        .into_iter()
        .filter_map(|id| frame.object(id))
        .filter_map(|e| {
            let building = e.category().is_structure();
            let teammate = teammates.tint_of(e.stable_id());
            if teammate.is_none() && !(building && e.selected) {
                return None;
            }
            let object = rules.object(sim.interner().resolve(e.type_ref()))?;
            // Phobos `HealthBar.Hide=` also suppresses the selected-building
            // bracket (`0x6D9134` returns before `DrawSelectBox`).
            if object.health_bar_hide() {
                return None;
            }
            // `ground_pose::object_get_coords` and
            // `air_movement::queried_flight_height` (GetHeight), captured.
            let center = e.hud.center();
            let color = match teammate {
                Some(tint) => crate::render::native_surface_format::RGB565
                    .pack_rgb8(tint.map(|channel| (channel * 255.0).round() as u8)),
                None => palette[usize::from(e.place.flight_height < -4)],
            };
            let correction = if building {
                crate::render::locomotor_visual::building_terrain_correction(
                    i32::from(e.position.z() as i8),
                    frame.high_terrain_lift(),
                )
            } else {
                0
            };
            let dimensions = match e.category() {
                EntityCategory::Structure => rules.building_dimensions(object),
                EntityCategory::Infantry => TEAMMATE_INFANTRY_BOX,
                _ => TEAMMATE_UNIT_BOX,
            };
            let bracket_lines = if building {
                building_bracket_lines
            } else {
                unit_bracket_lines
            };
            let mut lines = bracket_lines(
                [center.x, center.y, center.z],
                dimensions,
                [camera[0], camera[1].wrapping_add(correction)],
                color,
            );
            for line in lines.behind.iter_mut().chain(&mut lines.extras) {
                line.z_adjust = line.z_adjust.map(|z| z.wrapping_sub(correction));
            }
            if e.sinking {
                lines.extras.clear();
            }
            Some((e.stable_id(), lines))
        })
        .collect()
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::sim::components::DriveCoord;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::ground_pose::object_get_coords;
    use serde_json::Value;

    fn native() -> &'static Value {
        crate::test_fixture::json("tools/procedural_drawing_oracle/building_brackets.json")
    }
    fn point<const N: usize>(v: &Value) -> [i32; N] {
        std::array::from_fn(|i| v[i].as_i64().unwrap() as i32)
    }
    fn prepared_lines() -> BuildingBracketLines {
        let g = &native()["geometry"];
        let [x, y, z] = point(&g["input"]["location"]);
        let mut e =
            GameEntity::test_default_of_category(1, "GAPOWR", "A", 0, 0, EntityCategory::Structure);
        e.position.put_location(DriveCoord { x, y, z });
        let f = &crate::rules::foundation::FOUNDATION_TABLE
            [g["type_result"]["foundation"].as_u64().unwrap() as usize];
        e.seldom
            .type_facts
            .set_foundation_for_test(f.name.to_owned().into());
        let center = object_get_coords(&e, false, None);
        let mut camera: [i32; 2] = point(&g["input"]["camera"]);
        camera[1] += 15; // Shared VERA world-row bias.
        building_bracket_lines(
            [center.x, center.y, center.z],
            point(&g["type_result"]["dimensions"]),
            camera,
            g["passes"][0]["segments"][0]["packed_color"]
                .as_u64()
                .unwrap() as u16,
        )
    }

    #[test]
    fn a_teammates_unit_box_encloses_the_unit_on_every_side() {
        for (dimensions, width) in [(TEAMMATE_INFANTRY_BOX, 24..32), (TEAMMATE_UNIT_BOX, 62..72)] {
            let lines = unit_bracket_lines([5_120, 5_120, 0], dimensions, [0, 0], 7);
            let points: Vec<[i32; 2]> = lines
                .behind
                .iter()
                .chain(&lines.extras)
                .flat_map(|line| [line.from, line.to])
                .collect();
            let span = |axis: usize| {
                let values = points.iter().map(|point| point[axis]);
                (values.clone().min().unwrap(), values.max().unwrap())
            };
            let (x, y) = absolute_leptons_to_screen(5_120, 5_120, 0);
            let ((left, right), (top, bottom)) = (span(0), span(1));
            assert!(
                width.contains(&(right - left)),
                "{dimensions:?}: {left}..{right}"
            );
            assert!(((left + right) / 2 - x as i32).abs() <= 1);
            assert!(top < y as i32 - 15 && bottom > y as i32);
            // Every line passes the ground's own depth, a row per screen row.
            for line in lines.behind.iter().chain(&lines.extras) {
                assert!(line.z_adjust.iter().all(|&z| z < 0), "{line:?}");
            }
        }
    }

    /// This regression first failed on the old live reduced emitter. Native
    /// producer/projection/packed4BFD30 stores supply every expected result.
    #[test]
    fn native_building_brackets_match_original_pixels() {
        let produced = prepared_lines();
        let geometry = &native()["geometry"];
        for (name, lines) in [("behind", &produced.behind), ("extras", &produced.extras)] {
            let pass = geometry["passes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == name)
                .unwrap();
            let expected = pass["segments"].as_array().unwrap();
            assert_eq!(lines.len(), expected.len(), "native {name} line count");
            for (line, expected) in lines.iter().zip(expected) {
                assert_eq!(line.from, point(&expected["from_screen"]), "{name} start");
                assert_eq!(line.to, point(&expected["to_screen"]), "{name} end");
                assert_eq!(line.z_adjust, point(&expected["z_adjust"]), "{name} depth");
                assert_eq!(
                    line.blend,
                    SurfaceLineBlend::Replace(expected["packed_color"].as_u64().unwrap() as u16),
                    "{name} packed color"
                );
                assert_eq!(expected["write_z"], 0);
            }
        }
        let clear = native()["raster_controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "clear")
            .unwrap();
        let mut actual = Vec::new();
        for line in produced.behind.iter().chain(&produced.extras) {
            crate::render::surface_line::rasterize_z_clipped(
                line.from,
                line.to,
                line.z_adjust,
                point(&geometry["input"]["clip"]),
                0,
                |p| actual.push(p.point),
            );
        }
        let expected: Vec<[i32; 2]> = clear["stores"]
            .as_array()
            .unwrap()
            .iter()
            .map(point)
            .collect();
        assert_eq!(actual, expected, "native complete GAPOWR ordered coverage");
        let actual: std::collections::BTreeSet<[i32; 2]> = actual.into_iter().collect();
        let expected: std::collections::BTreeSet<[i32; 2]> = clear["pixels"]
            .as_array()
            .unwrap()
            .iter()
            .map(point)
            .collect();
        assert_eq!(actual, expected, "native complete GAPOWR bracket coverage");
    }

    #[test]
    fn retail_gapowr_dimensions_match_original_art_reader() {
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let object = retail.rules.object("GAPOWR").unwrap();
        assert_eq!(
            retail.rules.building_dimensions(object),
            point::<3>(&native()["geometry"]["type_result"]["dimensions"]),
            "production Battle rules/fixed ART versus original readers"
        );
    }
}
