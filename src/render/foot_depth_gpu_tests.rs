use super::*;
use crate::render::foot_depth::{FootDepthContext, foot_depth_terms};

fn flat(coord: CellCoord) -> DepthCell {
    DepthCell {
        coord,
        ..Default::default()
    }
}

#[test]
fn sparse_pages_are_lazy_and_special_pages_always_keep_the_cpu_path() {
    let mut pages = DepthPages::default();
    let at = [42, 35];
    for _ in 0..WARMUP {
        assert_eq!(pages.gradient(at, 0, |_| unreachable!()), 0);
    }
    assert_eq!(pages.gradient([-1, 35], 0, |_| unreachable!()), 0);
    assert_eq!(
        pages.gradient([MAX_CELL_SIDE as i16, 35], 0, |_| unreachable!()),
        0
    );
    assert_ne!(pages.gradient(at, 0, flat), 0);
    assert_ne!(pages.gradient([32, 47], 0, |_| unreachable!()), 0);
    assert_eq!(pages.words.len(), WORDS);
    for change in 0..6 {
        let center = [80 + change * SIDE as i16, 80];
        let lookup = |coord| {
            let mut sample = flat(coord);
            if coord == [center[0] - 1, center[1]] {
                match change {
                    0 => sample.coord = [0, 0],
                    1 => sample.is_dummy = true,
                    2 => sample.flags = 0x100,
                    3 => sample.flags = 0x400,
                    4 => sample.flags = 0x10000,
                    _ => sample.low_bridge = true,
                }
            }
            sample
        };
        for _ in 0..=WARMUP {
            assert_eq!(pages.gradient(center, 0, lookup), 0);
        }
        assert_eq!(pages.gradient(center, 0, |_| unreachable!()), 0);
        assert_eq!(pages.words.len(), WORDS);
    }
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn voxel_shader_depth_matches_cpu_across_pages_and_facings() {
    use wgpu::util::DeviceExt;
    let lookup = |[x, y]: CellCoord| {
        let v = i32::from(x) * 33 + i32::from(y) * 13;
        DepthCell {
            level: (v % 11 - 5) as i8,
            ramp: u8::from(v % 17 == 0),
            overlay_rock: match v % 5 {
                0 => Some(true),
                1 => Some(false),
                _ => None,
            },
            tmp_height: if v % 7 == 0 { 37 } else { 36 },
            ..flat([x, y])
        }
    };
    let mut pages = DepthPages::default();
    let mut inputs = Vec::new();
    let mut expected = Vec::new();
    for page in 0..PAGES {
        let x = (1 + page % 16) as i16 * SIDE as i16;
        let y = (1 + page / 16) as i16 * SIDE as i16;
        for _ in 0..WARMUP {
            pages.gradient([x, y], 0, lookup);
        }
        for dy in 0..SIDE as i16 {
            for dx in 0..SIDE as i16 {
                for facing in 0..8 {
                    let context = FootDepthContext {
                        cell: [x + dx, y + dy],
                        facing_u16: facing << 13,
                        ..Default::default()
                    };
                    let key = pages.gradient(context.cell, context.facing_u16, lookup);
                    assert_ne!(key, 0);
                    inputs.push(key);
                    expected.push(foot_depth_terms(context, Default::default(), lookup).z_adjust);
                }
            }
        }
    }
    for _ in 0..=WARMUP {
        assert_eq!(pages.gradient([700, 700], 0, flat), 0);
    }
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let device = &gpu.device;
    let texture = texture(device);
    let mut pool = crate::render::batch::InstanceBufferPool::new();
    let view = texture.create_view(&Default::default());
    let mut source =
        crate::render::tactical_shader::world_source(crate::render::batch::VOXEL_SPRITE_SHADER);
    source.push_str(
        r#"
        @group(0) @binding(8) var<storage, read_write> data: array<u32>;
        @compute @workgroup_size(64)
        fn probe(@builtin(global_invocation_id) pos: vec3u) {
            if (pos.x < arrayLength(&data)) {
                data[pos.x] = bitcast<u32>(i32(terrain_z(data[pos.x])));
            }
        }
    "#,
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Compare voxel terrain depth"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("probe"),
        compilation_options: Default::default(),
        cache: None,
    });
    let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&inputs),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: output.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    pool.record_uploads(device, &mut encoder)
        .texture_rows(&texture, pages.rows());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups((inputs.len() as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &read, 0, output.size());
    let _ = gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let data = read.slice(..).get_mapped_range().unwrap();
    assert_eq!(data.len(), expected.len() * 4);
    for (i, bytes) in data.as_chunks::<4>().0.iter().enumerate() {
        assert_eq!(
            i32::from_le_bytes(*bytes),
            expected[i],
            "terrain key {}",
            inputs[i]
        );
    }
}

#[test]
fn depth_pages_do_not_keep_old_cells_or_light_after_the_picture() {
    let mut pages = DepthPages::default();
    let at = [42, 35];
    let warm = |pages: &mut DepthPages| {
        for _ in 0..WARMUP {
            assert_eq!(pages.gradient(at, 0, flat), 0);
        }
        pages.gradient(at, 0, flat)
    };
    let first = warm(&mut pages);
    assert_ne!(first, 0);
    assert!(!pages.set_light(0, || unreachable!()));
    assert!(!pages.set_light(u32::MAX, || unreachable!()));
    assert!(!pages.set_light(first, || i32::MIN));
    assert!(pages.set_light(first, || -743));
    assert!(pages.set_light(first, || unreachable!()));
    let index = (at[1] as usize % SIDE + 1) * PITCH + at[0] as usize % SIDE + 1;
    assert_eq!((pages.words[index] >> 12) as i32 - 524288, -743);
    pages.clear();
    assert!(pages.rows().is_empty());
    let second = (0..8)
        .find_map(|_| {
            let key = pages.gradient(at, 0, flat);
            (key != 0).then_some(key)
        })
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(pages.words[index], 0);
    assert_eq!(pages.flat_level(second), Some(0));
    pages.clear();
    for _ in 0..WARMUP {
        assert_eq!(pages.gradient(at, 0, |_| unreachable!()), 0);
    }
    let key = pages.gradient(at, 0, |coord| DepthCell {
        ramp: 3,
        ..flat(coord)
    });
    assert_eq!(pages.flat_level(key), None);
}

#[test]
fn bounded_views_keep_the_full_depth_range_in_hardware() {
    use crate::render::native_z::{ZGradient, pack_voxel_z_gradient, voxel_depth_range};
    let limit = MAX_ADJUST;
    let grad = pack_voxel_z_gradient(ZGradient::Vertical, false);
    for height in [1, 2, 3, 50, limit, 8640, 16_768, 18_400] {
        let max_pan = (24_544 * 3 - height * 4) / 3;
        for pan in [-max_pan, 0, max_pan] {
            assert!(bounded_view(height as f32, pan as f32));
            for z in [-limit - 2, limit + 22] {
                let [min, max] =
                    voxel_depth_range([-500, height + 1000], grad, z, -pan, [0, height]).unwrap();
                assert!(min >= 0 && max <= i32::from(u16::MAX));
            }
        }
        assert!(!bounded_view(height as f32, (max_pan + 1) as f32));
    }
    assert!(!bounded_view(0., 0.));
    assert!(!bounded_view(20_000., 0.));
    assert!(!bounded_view(120., -25_000.));
    assert!(!bounded_view(f32::NAN, 0.));
}
