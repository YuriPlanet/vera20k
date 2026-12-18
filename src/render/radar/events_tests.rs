use super::*;

/// Stock `rulesmd.ini` `[General]` radar-event values.
fn configured() -> RadarEventConfig {
    RadarEventConfig::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[General]\nRadarEventMinRadius=8\nRadarEventSpeed=1.2\n\
         RadarEventRotationSpeed=.05\nRadarEventColorSpeed=.1\n",
    ))
}

fn queue_ready() -> ClientRadarEvents {
    let mut queue = ClientRadarEvents::default();
    queue.finish_baseline();
    queue
}

fn source(cell: (u16, u16), pixel: (i32, i32)) -> RadarEventSource {
    RadarEventSource {
        cell,
        radar_pixel: pixel,
    }
}

#[test]
fn saved_alerts_round_trip_without_animation_and_clear_postload_review_ring() {
    let saved = saved_radar_fixture();
    let bytes = crate::util::save_codec::serialize(&saved).unwrap();
    let decoded: SavedRadarEvents = crate::util::save_codec::deserialize(&bytes).unwrap();
    let mut restored = ClientRadarEvents::from_saved(decoded).unwrap();
    assert_eq!(restored.saved(), saved);
    assert_eq!(restored.cycle_cell(Instant::now()), None);
    assert!(!restored.create_enemy_sensed(source((1, 1), (1, 1)), 100, (140, 108), &configured()));
    restored.advance_to_frame(100, &configured());
    assert_eq!(
        restored.saved(),
        saved,
        "the saved frame is not drawn twice"
    );
}

#[test]
fn load_keeps_invisible_dedup_and_resumes_the_next_animation_frame() {
    let mut original = queue_ready();
    let config = configured();
    let origin = source((20, 20), (40, 40));
    assert!(original.create(
        RadarEventType::BaseUnderAttack,
        origin,
        0,
        (140, 108),
        &config
    ));
    // Start at the same completed-shrink boundary as the existing lifetime
    // control; this test concerns storage of the ensuing invisible interval.
    original.events[0].radius = config.min_radius as f32;
    original.events[0].rotation_speed = 1.0;
    original.advance_to_frame(0, &config);
    original.advance_to_frame(300, &config);
    assert!(!original.events[0].needs_draw);
    assert!(original.create_enemy_sensed(source((50, 50), (70, 70)), 300, (140, 108), &config));
    original.advance_to_frame(310, &config);
    let mut restored = ClientRadarEvents::from_saved(original.saved()).unwrap();
    assert!(!restored.create(
        RadarEventType::BaseUnderAttack,
        origin,
        310,
        (140, 108),
        &config
    ));
    assert_eq!(restored.cycle_cell(Instant::now()), None);
    restored.finish_baseline();
    original.advance_to_frame(311, &config);
    restored.advance_to_frame(311, &config);
    assert_eq!(original.saved(), restored.saved());
    original.advance_to_frame(600, &config);
    restored.advance_to_frame(600, &config);
    assert_eq!(original.saved(), restored.saved());
    assert!(restored.create(
        RadarEventType::BaseUnderAttack,
        origin,
        600,
        (140, 108),
        &config
    ));
}

#[test]
fn malformed_saved_animation_is_rejected_before_installation() {
    let mut saved = saved_radar_fixture();
    saved.events[0].rotation = f32::NAN.to_bits();
    assert!(matches!(
        ClientRadarEvents::from_saved(saved),
        Err(SavedRadarEventsError::NonFiniteAnimation { index: 0 })
    ));
}

#[test]
fn type5_initial_radius_uses_farthest_surface_edge() {
    let mut queue = queue_ready();
    let config = configured();
    assert!(queue.create_enemy_sensed(source((1, 1), (2, 3)), 7, (200, 120), &config));
    assert_eq!(queue.events[0].radius, 198.0);
}

#[test]
fn client_radar_events_cannot_change_world_hash() {
    let sim = crate::sim_runtime::world::Simulation::new();
    let before = sim.state_hash();
    let mut queue = queue_ready();
    assert!(queue.create_enemy_sensed(source((12, 18), (40, 80)), 1, (200, 200), &configured(),));
    queue.advance_to_frame(5, &configured());
    assert_eq!(sim.state_hash(), before);
}

#[test]
fn compiled_event_rows_match_gamemd() {
    // Direct read of `g_RadarEventTypeConfig @ 0x007F0998` (17 x 16 bytes):
    // {dedup cells, visibility frames, lifetime frames, unique}.
    let expected = [
        (8, 200, 400, true),
        (8, 200, 400, false),
        (8, 200, 400, false),
        (8, 200, 600, true),
        (8, 200, 400, true),
        (6, 200, 400, true),
        (2, 0, 200, true),
        (8, 0, 200, true),
        (2, 0, 400, true),
        (5, 0, 400, false),
        (8, 0, 100, false),
        (8, 200, 200, true),
        (8, 200, 400, false),
        (8, 0, 5, false),
        (8, 0, 200, true),
        (8, 0, 400, true),
        (8, 200, 600, true),
    ];
    for (row, (dedup, visible, lifetime, unique)) in RADAR_EVENT_TYPE_CONFIGS.iter().zip(expected) {
        assert_eq!(row.dedup_distance_cells, dedup);
        assert_eq!(row.visible_frames, visible);
        assert_eq!(row.lifetime_frames, lifetime);
        assert_eq!(row.unique, unique);
    }
    assert_eq!(
        config_for(RadarEventType::AllyUnderAttack),
        RADAR_EVENT_TYPE_CONFIGS[16]
    );
}

#[test]
fn only_native_drawing_types_have_outline_colors() {
    let magenta = ([255, 0, 255, 255], [128, 0, 128, 255]);
    let yellow = ([255, 255, 0, 255], [128, 128, 0, 255]);
    let cyan = ([0, 255, 255, 255], [0, 128, 128, 255]);
    for (event_type, colors) in [
        (RadarEventType::Combat, magenta),
        (RadarEventType::Noncombat, yellow),
        (RadarEventType::Dropzone, yellow),
        (RadarEventType::BaseUnderAttack, magenta),
        (RadarEventType::HarvesterUnderAttack, magenta),
        (RadarEventType::EnemyObjectSensed, cyan),
        (RadarEventType::BeaconPlaced, yellow),
        (RadarEventType::ConstructionComplete, yellow),
    ] {
        assert_eq!(outline_colors(event_type), Some(colors));
    }
    for event_type in [
        RadarEventType::UnitReady,
        RadarEventType::UnitLost,
        RadarEventType::UnitRepaired,
        RadarEventType::SpyInfiltration,
        RadarEventType::BuildingCaptured,
        RadarEventType::ImpactSilent,
        RadarEventType::BridgeRepaired,
        RadarEventType::StructureAbandoned,
        RadarEventType::AllyUnderAttack,
    ] {
        assert_eq!(outline_colors(event_type), None);
    }
}

#[test]
fn reinforcement_cells_share_review_order_without_creating_or_deduping_events() {
    let mut queue = queue_ready();
    let config = configured();
    assert!(queue.create(
        RadarEventType::BaseUnderAttack,
        source((70, 70), (70, 70)),
        0,
        (200, 200),
        &config,
    ));
    queue.remember_event_cell((70, 70));
    queue.remember_event_cell((71, 70));
    assert_eq!(
        queue.len(),
        1,
        "remembering a cell does not admit an outlined event"
    );
    let now = Instant::now();
    assert_eq!(queue.cycle_cell(now), Some((71, 70)));
    assert_eq!(
        queue.cycle_cell(now + Duration::from_millis(1)),
        Some((70, 70))
    );
    assert_eq!(
        queue.cycle_cell(now + Duration::from_millis(2)),
        Some((70, 70))
    );

    // A successful arrival writes every cell, including repeats; eight-cell
    // retention is independent of live radar-event uniqueness and cleanup.
    for cell in 0..10_i16 {
        queue.remember_event_cell((cell, 20));
    }
    queue.events.clear();
    let restart = now + CYCLE_RESTART + Duration::from_millis(10);
    for (step, cell) in (2..10_u16).rev().enumerate() {
        assert_eq!(
            queue.cycle_cell(restart + Duration::from_millis(step as u64)),
            Some((cell, 20)),
        );
    }
    queue.reset_for_view_change();
    assert_eq!(queue.cycle_cell(restart), None);
}

#[test]
fn silent_event_erases_the_clipped_old_outline_on_its_final_tick() {
    use crate::render::radar::geometry::NativeRadarSurfaceGeometry;
    use crate::render::radar::visibility_cache::DirtyRadarPixels;

    let mut events = queue_ready();
    let config = configured();
    assert!(events.create(
        RadarEventType::ImpactSilent,
        source((1, 1), (1, 1)),
        0,
        (140, 108),
        &config
    ));
    let event = &mut events.events[0];
    event.radius = 4.0;
    event.rotation = 0.0;
    event.expanding = false;
    event.phase_started_frame = Some(0);
    events.advance_to_frame(1, &config);
    assert!(!events.events[0].needs_draw);
    let mut dirty =
        DirtyRadarPixels::new(NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 140, 108).unwrap());
    for outline in events.take_erased_outlines() {
        dirty.mark_outline(outline);
    }
    // TickRadarEvent 65FE00 through XSurface7BAB90, collected at MarkPixelDirty.
    assert_eq!(
        dirty.marked_aperture_pixels().collect::<Vec<_>>(),
        [(4, 0), (5, 1), (4, 2), (3, 3), (0, 4), (2, 4), (1, 5)]
    );
    events.advance_to_frame(2, &config);
    assert!(events.take_erased_outlines().is_empty());
}

#[test]
fn attack_radar_event_draws_magenta_ping_pong_gradient_edges() {
    use std::collections::BTreeSet;

    let mut events = queue_ready();
    let config = configured();
    assert!(events.create(
        RadarEventType::BaseUnderAttack,
        source((20, 20), (70, 54)),
        0,
        (140, 108),
        &config,
    ));
    events.events[0].radius = 20.0;
    events.events[0].rotation = 0.0;
    events.events[0].fade = 0.0;
    events.events[0].fade_speed = 0.1;
    events.events[0].needs_draw = true;

    let mut shades = BTreeSet::new();
    events.draw((140, 108), (140, 108), (0, 0), |_px, rgba| {
        assert_eq!(rgba[1], 0, "attack radar ping green channel must stay zero");
        assert_eq!(rgba[0], rgba[2], "attack radar ping must stay magenta/purple");
        assert!(
            (128..=255).contains(&rgba[0]),
            "channel must remain within purple..magenta bounds, got {}",
            rgba[0]
        );
        shades.insert(rgba[0]);
    });
    assert!(
        shades.len() >= 4,
        "ping-pong gradient must vary intensity along diamond edges, got {shades:?}"
    );
}

#[test]
fn ping_pong_gradient_line_normalizes_left_to_right_and_clips_cleanly() {
    let mut rtl_pixels = Vec::new();
    let mut step_rtl = 0.25_f32;
    let mut pos_rtl = 0.0_f32;
    draw_ping_pong_gradient_line(
        (20, 20),
        0,
        0,
        20,
        20,
        (10, 5),
        (4, 5),
        [255, 0, 255, 255],
        [128, 0, 128, 255],
        &mut step_rtl,
        &mut pos_rtl,
        &mut |px, rgba| rtl_pixels.push((px, rgba)),
    );

    let mut ltr_pixels = Vec::new();
    let mut step_ltr = 0.25_f32;
    let mut pos_ltr = 0.0_f32;
    draw_ping_pong_gradient_line(
        (20, 20),
        0,
        0,
        20,
        20,
        (4, 5),
        (10, 5),
        [255, 0, 255, 255],
        [128, 0, 128, 255],
        &mut step_ltr,
        &mut pos_ltr,
        &mut |px, rgba| ltr_pixels.push((px, rgba)),
    );
    assert_eq!(
        rtl_pixels, ltr_pixels,
        "segments with start.x > end.x must normalize left-to-right before stepping gradient"
    );
    assert_eq!(
        rtl_pixels.len(),
        7,
        "both endpoints of an unclipped segment must be drawn"
    );

    // Partially clipped segment plots only inside [2..=6] and advances gradient across visible pixels.
    let mut clipped = Vec::new();
    let mut step_clip = 0.25_f32;
    let mut pos_clip = 0.0_f32;
    draw_ping_pong_gradient_line(
        (20, 20),
        2,
        2,
        5,
        5,
        (0, 4),
        (10, 4),
        [255, 0, 255, 255],
        [128, 0, 128, 255],
        &mut step_clip,
        &mut pos_clip,
        &mut |px, rgba| clipped.push((px, rgba)),
    );
    let xs: Vec<u32> = clipped.iter().map(|((x, _), _)| *x).collect();
    assert_eq!(xs, vec![2, 3, 4, 5, 6]);
    assert_ne!(clipped[0].1, clipped[4].1);

    // Even-slope diagonal shares exact tie-breaking with surface_line::visit_line_inclusive
    // used by radar outline erasure.
    let mut diag = Vec::new();
    let mut step_diag = 0.25_f32;
    let mut pos_diag = 0.0_f32;
    draw_ping_pong_gradient_line(
        (20, 20),
        0,
        0,
        20,
        20,
        (0, 0),
        (2, 1),
        [255, 0, 255, 255],
        [128, 0, 128, 255],
        &mut step_diag,
        &mut pos_diag,
        &mut |px, _| diag.push(px),
    );
    assert_eq!(diag, vec![(0, 0), (1, 0), (2, 1)]);
}
