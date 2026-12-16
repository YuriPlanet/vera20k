use super::*;

#[test]
fn clickable_radar_points_roundtrip_at_native_and_scaled_apertures() {
    let surface = NativeRadarSurfaceGeometry::from_raw_rect(30, 20, 300, 180).unwrap();
    for rect in [
        [100.0, 50.0, 140.0, 108.0],
        [100.4, 50.6, 210.0, 162.0],
        [100.0, 50.0, 70.0, 54.0],
    ] {
        let screen = NativeRadarScreenGeometry::new(surface, rect);
        let size = surface.generated_size();
        let mut represented = 0;
        for y in 0..size.1 {
            for x in 0..size.0 {
                if let Some(point) = screen.surface_pixel_screen_point((x, y)) {
                    assert_eq!(screen.screen_to_surface_pixel(point), Some((x, y)));
                    represented += 1;
                }
            }
        }
        assert!(represented > 0);
        if rect[2] >= 140.0 {
            assert_eq!(represented, size.0 * size.1);
        } else {
            assert!(represented < size.0 * size.1);
        }
        assert_eq!(screen.surface_pixel_screen_point((-1, 0)), None);
        assert_eq!(screen.surface_pixel_screen_point((size.0, 0)), None);
    }
}

#[test]
fn native_radar_screen_geometry_rejects_letterbox_and_maps_half_open_edges() {
    let wide = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 300, 180).unwrap();
    let screen = NativeRadarScreenGeometry::new(wide, [100.0, 50.0, 280.0, 216.0]);
    assert_eq!(screen.content_rect(), [100.0, 74.0, 280.0, 166.0]);
    assert_eq!(screen.screen_to_surface_pixel((100.0, 74.0)), Some((0, 0)));
    assert_eq!(
        screen.screen_to_surface_pixel((379.0, 239.0)),
        Some((139, 82))
    );
    assert_eq!(screen.screen_to_surface_pixel((100.0, 73.0)), None);
    assert_eq!(screen.screen_to_surface_pixel((380.0, 239.0)), None);
    assert_eq!(screen.screen_to_surface_pixel((379.0, 240.0)), None);

    let tall = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 180, 300).unwrap();
    let screen = NativeRadarScreenGeometry::new(tall, [100.0, 50.0, 280.0, 216.0]);
    assert_eq!(screen.content_rect(), [176.0, 50.0, 128.0, 216.0]);
    assert_eq!(screen.screen_to_surface_pixel((176.0, 50.0)), Some((0, 0)));
    assert_eq!(
        screen.screen_to_surface_pixel((303.0, 265.0)),
        Some((63, 107))
    );
    assert_eq!(screen.screen_to_surface_pixel((175.0, 50.0)), None);
}

#[test]
fn native_viewport_rect_matches_wide_and_tall_binary_arithmetic() {
    let wide = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 300, 180).unwrap();
    assert_eq!(
        native_viewport_rect(wide, (80, 50), 632, 570, 1.0),
        NativeRadarRect {
            x: 9,
            y: 52,
            w: 10,
            h: 17
        }
    );
    assert_eq!(
        native_viewport_rect(wide, (0, 0), 632, 570, 1.0),
        NativeRadarRect {
            x: 0,
            y: 0,
            w: 10,
            h: 17
        }
    );

    let tall = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 180, 300).unwrap();
    assert_eq!(
        native_viewport_rect(tall, (80, 60), 632, 570, 1.0),
        NativeRadarRect {
            x: 4,
            y: 44,
            w: 8,
            h: 13
        }
    );
    assert_eq!(
        native_viewport_rect(tall, (179, 0), 632, 570, 1.0),
        NativeRadarRect {
            x: 55,
            y: 58,
            w: 8,
            h: 13
        }
    );
}

#[test]
fn wheel_zoom_viewport_tracks_visible_world_extents() {
    let surface = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 300, 180).unwrap();
    let normal = native_viewport_rect(surface, (140, 50), 632, 570, 1.0);
    let zoomed_in = native_viewport_rect(surface, (140, 50), 632, 570, 1.25);
    let zoomed_out = native_viewport_rect(surface, (140, 50), 632, 570, 2.0 / 3.0);
    assert!(zoomed_in.w < normal.w && zoomed_in.h < normal.h);
    assert!(zoomed_out.w > normal.w && zoomed_out.h > normal.h);
    assert_eq!(
        native_viewport_rect(surface, (140, 50), 1264, 1140, 2.0),
        normal,
        "the same visible world extent keeps the same radar rectangle"
    );
}

#[test]
fn whole_map_overview_outline_stays_inside_the_radar_content() {
    let surface = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 300, 180).unwrap();
    let (w, h) = surface.generated_size();
    for center in [(0, 0), (150, 90), (299, 179)] {
        assert_eq!(
            native_viewport_rect(surface, center, 1272, 868, 0.035),
            NativeRadarRect { x: 0, y: 0, w, h },
        );
    }
    let partial = native_viewport_rect(surface, (140, 50), 632, 570, 0.15);
    assert_eq!((partial.y, partial.h), (0, h));
    assert!(partial.w < w && partial.x >= 0 && partial.x + partial.w <= w);
}

#[test]
fn native_viewport_rect_stores_vertical_divisor_and_preserves_oversize_branch_order() {
    let tiny = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 19, 10).unwrap();
    assert_eq!(tiny.generated_size(), (140, 73));

    // At `0x00657050`, native stores 30/zoom to f32. With the old extended
    // Rust quotient this fixture produced h=280 and half-height=140.
    assert_eq!(
        native_viewport_rect_from_center(tiny, (0, 0), 632, 570),
        NativeRadarRect {
            x: 0,
            y: 0,
            w: 156,
            h: 279
        },
    );

    // The clamp is an ordered if/else-if on each axis. It deliberately does
    // not revisit the lower bound after an oversize right/bottom clamp, so an
    // oversize window approached from inside can acquire a negative origin.
    assert_eq!(
        native_viewport_rect_from_center(tiny, (300, 300), 632, 570),
        NativeRadarRect {
            x: -17,
            y: -207,
            w: 156,
            h: 279
        },
    );
}

#[test]
fn native_viewport_state_dirties_previous_then_rebuild_suppresses_baseline_replay() {
    let first = NativeRadarRect {
        x: 4,
        y: 5,
        w: 8,
        h: 6,
    };
    let second = NativeRadarRect {
        x: 9,
        y: 7,
        w: 8,
        h: 6,
    };
    let mut state = NativeRadarViewportState::default();
    let initial = state.update(first);
    assert_eq!(initial.previous, first);
    assert!(initial.dirty_previous_border.is_empty());

    let moved = state.update(second);
    assert_eq!(moved.previous, first);
    assert_eq!(moved.current, second);
    assert_eq!(moved.dirty_previous_border.len(), 28);
    assert_eq!(
        &moved.dirty_previous_border[..4],
        &[(4, 5), (11, 5), (4, 6), (11, 6)]
    );

    state.reset_for_rebuild();
    let rebuilt = state.update(second);
    assert_eq!(rebuilt.previous, second);
    assert!(rebuilt.dirty_previous_border.is_empty());
    state.reset_for_rebuild();
    assert!(state.update(second).dirty_previous_border.is_empty());
}

#[test]
fn native_previous_border_visits_keep_duplicates_and_native_edge_order() {
    let rect = NativeRadarRect {
        x: 4,
        y: 5,
        w: 3,
        h: 2,
    };
    assert_eq!(
        native_previous_border_visits(rect),
        vec![
            (4, 5),
            (6, 5),
            (4, 6),
            (6, 6),
            (4, 5),
            (4, 6),
            (5, 5),
            (5, 6),
            (6, 5),
            (6, 6),
        ],
    );
    assert_eq!(
        native_previous_border_visits(NativeRadarRect {
            x: 4,
            y: 5,
            w: 1,
            h: 1
        }),
        vec![(4, 5), (4, 5), (4, 5), (4, 5)],
        "MarkCellDirty receives all four corner visits even for one pixel",
    );
    assert_eq!(
        native_previous_border_visits(NativeRadarRect {
            x: 4,
            y: 5,
            w: 0,
            h: 2
        }),
        vec![(4, 5), (3, 5), (4, 6), (3, 6)],
        "zero width skips only the horizontal loop",
    );
    assert_eq!(
        native_previous_border_visits(NativeRadarRect {
            x: 4,
            y: 5,
            w: 2,
            h: 0
        }),
        vec![(4, 5), (4, 4), (5, 5), (5, 4)],
        "zero height skips only the vertical loop",
    );
    assert!(
        native_previous_border_visits(NativeRadarRect {
            x: 4,
            y: 5,
            w: 0,
            h: 0
        })
        .is_empty()
    );
}
