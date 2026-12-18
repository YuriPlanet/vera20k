use super::*;

fn rank_only(parent: u64, index: u32, insignia: Option<&str>) -> ObjectExtrasRun {
    ObjectExtrasRun::Status {
        parent,
        bomb_clock: None,
        bomb_image: None,
        wrench: None,
        power_off: None,
        rank: Some(index),
        rank_insignia: insignia.map(str::to_owned),
        background: None,
        shield_background: None,
        fills: 0..0,
        scale: 0..0,
        self_heal: None,
        group_rectangles: 0..0,
        group_text: 0..0,
        health_text_rectangles: 0..0,
        health_text_text: 0..0,
        health_text_shapes: None,
        digital_text: Vec::new(),
        digital_shapes: Vec::new(),
        talk_bubble: None,
    }
}

/// One rank draw binds one texture: a custom insignia rank never joins an adjacent stock PIPS rank's batch, which would
/// stretch the PIPS strip over its quad.
#[test]
fn rank_batches_split_where_the_rank_shape_changes() {
    let runs = [
        rank_only(1, 0, None),
        rank_only(2, 1, Some("herorank.shp")),
        rank_only(3, 2, Some("herorank.shp")),
        rank_only(4, 3, Some("spyins.shp")),
    ];
    assert_eq!(rank_run_end(&runs, 0), 1);
    assert_eq!(rank_run_end(&runs, 1), 3);
    assert_eq!(rank_run_end(&runs, 3), 4);
}

#[test]
fn rank_batches_do_not_absorb_units_with_digital_text_or_shapes() {
    let mut with_text = rank_only(2, 1, None);
    if let ObjectExtrasRun::Status { digital_text, .. } = &mut with_text {
        digital_text.push((0, 0..0, 0..1));
    }
    let runs = [rank_only(1, 0, None), with_text, rank_only(3, 2, None)];
    assert_eq!(rank_run_end(&runs, 0), 1);
    assert_eq!(rank_run_end(&runs, 1), 2);

    let mut with_shapes = rank_only(5, 1, None);
    if let ObjectExtrasRun::Status { digital_shapes, .. } = &mut with_shapes {
        digital_shapes.push((0, 1));
    }
    let shape_runs = [rank_only(4, 0, None), with_shapes, rank_only(6, 2, None)];
    assert_eq!(rank_run_end(&shape_runs, 0), 1);
    assert_eq!(rank_run_end(&shape_runs, 1), 2);
}

#[test]
fn status_batches_group_disjoint_bars_and_split_overlaps_and_fences() {
    use super::super::draw_plan_lowering::{ExtrasDrawOp, FrameHealthBar, ObjectLayerPass};
    use crate::render::batch::{CameraUniform, SpriteInstance};
    use crate::render::terrain_draw::StageTileGrid;

    let sprite = |x: f32, y: f32, w: f32, h: f32, depth: f32| SpriteInstance {
        position: [x, y],
        size: [w, h],
        depth,
        ..Default::default()
    };
    let mut layer = ObjectLayerPass::default();
    let push_health = |layer: &mut ObjectLayerPass, parent: u64, x: f32, y: f32, tag: f32| {
        let bg = layer.extras_instances.len() as u32;
        layer.extras_instances.push(sprite(x, y, 24.0, 4.0, tag));
        let fill_start = layer.extras_instances.len() as u32;
        layer
            .extras_instances
            .push(sprite(x + 1.0, y + 1.0, 10.0, 2.0, tag + 0.1));
        layer
            .extras_instances
            .push(sprite(x + 11.0, y + 1.0, 10.0, 2.0, tag + 0.2));
        let fill_end = layer.extras_instances.len() as u32;
        layer.extras_runs.push(ObjectExtrasRun::Status {
            parent,
            bomb_clock: None,
            bomb_image: None,
            wrench: None,
            power_off: None,
            rank: None,
            rank_insignia: None,
            background: Some(bg),
            shield_background: None,
            fills: fill_start..fill_end,
            scale: 0..0,
            self_heal: None,
            group_rectangles: 0..0,
            group_text: 0..0,
            health_text_rectangles: 0..0,
            health_text_text: 0..0,
            health_text_shapes: None,
            digital_text: Vec::new(),
            digital_shapes: Vec::new(),
            talk_bubble: None,
        });
    };

    // Two disjoint bars share wave 0; a third bar overlapping bar 0 starts wave 1.
    push_health(&mut layer, 1, 20.0, 20.0, 1.0);
    push_health(&mut layer, 2, 120.0, 20.0, 2.0);
    push_health(&mut layer, 3, 24.0, 21.0, 3.0);
    // A Lines run fences subsequent status bars.
    layer.extras_runs.push(ObjectExtrasRun::Lines {
        parent: 4,
        lines: 0..0,
        batch: Default::default(),
    });
    push_health(&mut layer, 5, 20.0, 80.0, 5.0);
    push_health(&mut layer, 6, 120.0, 80.0, 6.0);

    // Also add deferred zoomed frame health bars (2 disjoint + 1 overlapping).
    let f0_bg = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(40.0, 140.0, 24.0, 4.0, 10.0));
    let f0_fill = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(41.0, 141.0, 12.0, 2.0, 10.1));
    let f1_bg = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(180.0, 140.0, 24.0, 4.0, 11.0));
    let f1_fill = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(181.0, 141.0, 12.0, 2.0, 11.1));
    let f2_bg = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(42.0, 141.0, 24.0, 4.0, 12.0));
    let f2_fill = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(43.0, 142.0, 12.0, 2.0, 12.1));
    layer.frame_health = vec![
        FrameHealthBar {
            background: Some(f0_bg),
            shield_background: None,
            fills: f0_fill..f0_fill + 1,
        },
        FrameHealthBar {
            background: Some(f1_bg),
            shield_background: None,
            fills: f1_fill..f1_fill + 1,
        },
        FrameHealthBar {
            background: Some(f2_bg),
            shield_background: None,
            fills: f2_fill..f2_fill + 1,
        },
    ];

    let camera = CameraUniform {
        screen_size: [320.0, 240.0],
        camera_pos: [0.0, 0.0],
        zoom: 1.0,
        world_origin_y: 0.0,
        world_height: 240.0,
        _pad: 0.0,
        native_z_origin_y: 0.0,
        native_z_pan: 0.0,
        subpixel_offset: [0.0; 2],
    };
    let mut grid = StageTileGrid::default();
    prepare_status_batches(&mut layer, camera, &mut grid);

    // Expect: wave 0 (parents 1,2), wave 1 (parent 3), Lines fence (idx 3), wave 0 (parents 5,6).
    assert_eq!(layer.extras_batches.len(), 4);
    match &layer.extras_batches[0] {
        ExtrasDrawOp::Batch(b) => {
            assert_eq!(b.backgrounds.len(), 2);
            assert_eq!(b.fills.len(), 4);
        }
        _ => panic!("expected wave 0 batch"),
    }
    match &layer.extras_batches[1] {
        ExtrasDrawOp::Batch(b) => {
            assert_eq!(b.backgrounds.len(), 1);
            assert_eq!(b.fills.len(), 2);
        }
        _ => panic!("expected wave 1 batch for overlapping bar"),
    }
    assert!(matches!(layer.extras_batches[2], ExtrasDrawOp::Run(3)));
    match &layer.extras_batches[3] {
        ExtrasDrawOp::Batch(b) => {
            assert_eq!(b.backgrounds.len(), 2);
            assert_eq!(b.fills.len(), 4);
        }
        _ => panic!("expected post-fence batch"),
    }

    // Remapped per-run indices must still point at each parent's own sprites.
    let ObjectExtrasRun::Status {
        background: Some(bg3),
        fills: ref fills3,
        ..
    } = layer.extras_runs[2]
    else {
        panic!("expected status run 2");
    };
    assert_eq!(layer.extras_instances[bg3 as usize].depth, 3.0);
    assert_eq!(layer.extras_instances[fills3.start as usize].depth, 3.1);

    // Frame health bars split into 2 waves: [f0, f1] then [f2].
    assert_eq!(layer.frame_health_batches.len(), 2);
    assert_eq!(layer.frame_health_batches[0].backgrounds.len(), 2);
    assert_eq!(layer.frame_health_batches[0].fills.len(), 2);
    assert_eq!(layer.frame_health_batches[1].backgrounds.len(), 1);
    assert_eq!(layer.frame_health_batches[1].fills.len(), 1);
}

#[test]
fn status_instances_handles_empty_digital_text_ranges_after_compaction() {
    use super::super::draw_plan_lowering::ObjectLayerPass;
    use crate::render::batch::{CameraUniform, SpriteInstance};
    use crate::render::terrain_draw::StageTileGrid;

    let sprite = |x: f32, y: f32, depth: f32, selector: u32| {
        let mut s = SpriteInstance {
            position: [x, y],
            size: [16.0, 4.0],
            depth,
            ..Default::default()
        };
        if selector != 0 {
            s.draw_state.fx_params[1] = selector as f32;
        }
        s
    };
    let mut layer = ObjectLayerPass::default();

    // Two plain status runs trigger compaction so empty ranges normalize to 0..0.
    for (parent, x, tag) in [(1u64, 10.0, 1.0), (2, 100.0, 2.0)] {
        let bg = layer.extras_instances.len() as u32;
        layer.extras_instances.push(sprite(x, 10.0, tag, 0));
        layer.extras_runs.push(ObjectExtrasRun::Status {
            parent,
            bomb_clock: None,
            bomb_image: None,
            wrench: None,
            power_off: None,
            rank: None,
            rank_insignia: None,
            background: Some(bg),
            shield_background: None,
            fills: 0..0,
            scale: 0..0,
            self_heal: None,
            group_rectangles: 0..0,
            group_text: 0..0,
            health_text_rectangles: 0..0,
            health_text_text: 0..0,
            health_text_shapes: None,
            digital_text: Vec::new(),
            digital_shapes: Vec::new(),
            talk_bubble: None,
        });
    }

    // Pulsing run A: rect-only digital_text (empty text range).
    let heal_a = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(20.0, 50.0, 10.0, 1));
    let rect_a = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(20.0, 60.0, 10.5, 0));
    layer.extras_runs.push(ObjectExtrasRun::Status {
        parent: 3,
        bomb_clock: None,
        bomb_image: None,
        wrench: None,
        power_off: None,
        rank: None,
        rank_insignia: None,
        background: None,
        shield_background: None,
        fills: 0..0,
        scale: 0..0,
        self_heal: Some(heal_a),
        group_rectangles: 0..0,
        group_text: 0..0,
        health_text_rectangles: 0..0,
        health_text_text: 0..0,
        health_text_shapes: None,
        digital_text: vec![(0, rect_a..rect_a + 1, 0..0)],
        digital_shapes: Vec::new(),
        talk_bubble: None,
    });

    // Pulsing run B: borderless text-only digital_text (empty rectangles range).
    let heal_b = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(120.0, 50.0, 20.0, 1));
    let text_b = layer.extras_instances.len() as u32;
    layer.extras_instances.push(sprite(120.0, 60.0, 20.5, 0));
    layer.extras_runs.push(ObjectExtrasRun::Status {
        parent: 4,
        bomb_clock: None,
        bomb_image: None,
        wrench: None,
        power_off: None,
        rank: None,
        rank_insignia: None,
        background: None,
        shield_background: None,
        fills: 0..0,
        scale: 0..0,
        self_heal: Some(heal_b),
        group_rectangles: 0..0,
        group_text: 0..0,
        health_text_rectangles: 0..0,
        health_text_text: 0..0,
        health_text_shapes: None,
        digital_text: vec![(0, 0..0, text_b..text_b + 1)],
        digital_shapes: Vec::new(),
        talk_bubble: None,
    });

    let camera = CameraUniform {
        screen_size: [320.0, 240.0],
        camera_pos: [0.0, 0.0],
        zoom: 1.0,
        world_origin_y: 0.0,
        world_height: 240.0,
        _pad: 0.0,
        native_z_origin_y: 0.0,
        native_z_pan: 0.0,
        subpixel_offset: [0.0; 2],
    };
    let mut grid = StageTileGrid::default();
    prepare_status_batches(&mut layer, camera, &mut grid);

    let slice_a = status_instances(&layer.extras_runs[2], &layer.extras_instances);
    assert_eq!(slice_a.len(), 2, "rect-only digital_text must stay in slice");
    assert_eq!(slice_a[0].depth, 10.0);
    assert_eq!(slice_a[1].depth, 10.5);

    let slice_b = status_instances(&layer.extras_runs[3], &layer.extras_instances);
    assert_eq!(
        slice_b.len(),
        2,
        "empty rectangles range must not pull earlier compacted instances into slice"
    );
    assert_eq!(slice_b[0].depth, 20.0);
    assert_eq!(slice_b[1].depth, 20.5);
}

#[test]
fn sprite_padded_screen_rect_tracks_subpixel_offset() {
    let instance = SpriteInstance {
        position: [10.0, 20.0],
        size: [8.0, 4.0],
        ..Default::default()
    };
    let mut camera = CameraUniform {
        screen_size: [320.0, 240.0],
        camera_pos: [0.0, 0.0],
        zoom: 2.0,
        world_origin_y: 0.0,
        world_height: 240.0,
        _pad: 0.0,
        native_z_origin_y: 0.0,
        native_z_pan: 0.0,
        subpixel_offset: [0.0, 0.0],
    };
    let base = sprite_padded_screen_rect(&instance, camera, [320, 240], 0.0).unwrap();
    camera.subpixel_offset = [2.0, -3.0];
    let shifted = sprite_padded_screen_rect(&instance, camera, [320, 240], 0.0).unwrap();
    assert_eq!(shifted, [base[0] + 2, base[1] - 3, base[2], base[3]]);
}
