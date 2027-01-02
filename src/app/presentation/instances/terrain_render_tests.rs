//! Native retained Terrain coordinates through static and animated DrawIt.
//! The corpus stops at the shape sink; this compares instance inputs, not pixels.

use super::{native_terrain_instance, terrain_draw_frame, terrain_draw_frame_with_phobos};
use crate::render::native_z::ZGradient;
use crate::render::overlay_atlas::OverlaySpriteEntry;
use crate::render::terrain_draw::TerrainPiece;

/// Terrain DrawIt (0x71C1B0): a static type draws frame 1 below 2 health and
/// frame 0 otherwise; an animated type draws its stage whatever its health.
#[test]
fn terrain_draw_frame_follows_health_and_stage() {
    assert_eq!(terrain_draw_frame(None, 2), 0);
    assert_eq!(terrain_draw_frame(None, 1), 1);
    assert_eq!(terrain_draw_frame(Some(7), 1), 7);
    // TerrainAI71C7DD and DrawIt71C208 retain the full Stage. A 514-frame
    // animated spawner reaches256 before its midpoint257 resets the stage.
    assert_eq!(terrain_draw_frame(Some(256), 1), 256);
}

#[test]
fn phobos_damaged_frames_use_condition_yellow_terrain() {
    // 100 HP, ConditionYellow.Terrain=0.5: 51 draws frame 0, 50 draws
    // the damaged frame 1 (`0x71C1FE` GetHealthPercentage <= threshold).
    assert_eq!(
        terrain_draw_frame_with_phobos(None, 51, 100, false, 10, None, true, None, 0.5),
        0
    );
    assert_eq!(
        terrain_draw_frame_with_phobos(None, 50, 100, false, 10, None, true, None, 0.5,),
        1
    );
}

#[test]
fn phobos_crumbling_frames_follow_regular_and_damaged_frames() {
    // Static HasDamagedFrames=true: regular 0, damaged 1, crumble 1+Stage.
    // Phobos `0x71C1FE`'s static arm draws `1 + Animation.Value`.
    assert_eq!(
        terrain_draw_frame_with_phobos(None, 0, 100, false, 12, Some(2), true, None, 0.5),
        3
    );
    // Animated with four frames, HasDamagedFrames=false: AnimationLength
    // defaults to Frames/2=2, so crumble base is 2*(0+1)+1=3.
    assert_eq!(
        terrain_draw_frame_with_phobos(Some(1), 0, 100, true, 4, Some(0), false, None, 0.5),
        3
    );
}

#[test]
fn terrain_retained_xyz_projection_and_piece_z_match_original_render() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/terrain_render.json",
    ))
    .unwrap();
    let static_rows = native["rows"].as_array().unwrap();
    let animated_rows = native["animated_rows"].as_array().unwrap();
    assert_eq!(static_rows.len(), 82);
    assert_eq!(animated_rows.len(), 44);
    let rows = static_rows.iter().chain(animated_rows);
    // Zero stored offsets isolate the original pre-shape draw point. Actual
    // image/canvas offsets have their separate production atlas comparisons.
    let sprite = OverlaySpriteEntry {
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        pixel_size: [1.0; 2],
        offset_x: 0.0,
        offset_y: 0.0,
        draw_point_offset: [0; 2],
        extended: false,
        page: 0,
    };
    for row in rows {
        let draws = row["draws"].as_array().unwrap();
        assert_eq!(draws.len(), 2, "{row}: ordinary body and shadow");
        let coord = row["retained"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_i64().unwrap() as i32)
            .collect::<Vec<_>>();
        // Same exact projection and lift used by build_overlay_instances.
        let point = crate::util::lepton::absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
        let lift = crate::util::native_x87::adjust_for_z_standard(coord[2]);
        assert_eq!(i64::from(lift), row["lift_px"].as_i64().unwrap(), "{row}");
        // VERA's common world-pixel frame has a documented +15 row origin;
        // original CoordsToClient2 and the saved native point do not.
        let native_frame_point = [point.0, point.1 - crate::map::terrain::TILE_HEIGHT / 2.0];
        assert_eq!(
            native_frame_point,
            [
                row["projected_point"][0].as_i64().unwrap() as f32,
                row["projected_point"][1].as_i64().unwrap() as f32,
            ],
            "{row}: original projection"
        );
        let draw_point = [
            point.0,
            point.1
                - if row.get("animation").is_some() {
                    16.0
                } else {
                    0.0
                },
        ];
        let pieces = [TerrainPiece::Body, TerrainPiece::Shadow].map(|piece| {
            native_terrain_instance(
                &sprite,
                piece,
                draw_point,
                lift,
                0.3,
                [1.0; 3],
                Default::default(),
            )
        });
        let dirty_translation =
            row["viewport_y"].as_i64().unwrap() - row["dirty_y"].as_i64().unwrap();
        for (piece, draw) in pieces.iter().zip(draws) {
            // Native rebases its draw point into the dirty destination rect.
            // The production world builder leaves that translation to camera
            // and clipping, so compare in the common world-pixel frame.
            assert_eq!(
                piece.position,
                [
                    draw["point"][0].as_i64().unwrap() as f32,
                    (draw["point"][1].as_i64().unwrap() - dirty_translation) as f32
                        + crate::map::terrain::TILE_HEIGHT / 2.0,
                ],
                "{row}: shared body/shadow point"
            );
            assert_eq!(
                ZGradient::from_index(piece.z_gradient) as i64,
                draw["gradient"].as_i64().unwrap(),
                "{row}: gradient"
            );
            assert_eq!(
                piece.z_adjust,
                draw["z_adjust"].as_i64().unwrap() as f32,
                "{row}: retained height and class Z"
            );
        }
    }
}
