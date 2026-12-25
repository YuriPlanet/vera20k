//! Overlap-ordered stages through the production object replay: a base of
//! animated buildings, and combat lights and surface stores between sprites,
//! must replay in a fixed number of passes, with colour and Z identical to
//! strict parent order. Renderer controls, not native scenes.

use super::draw_plan_lowering::{
    ObjectBodyDraw, ObjectPieceInstance, OwnedPlannedObject, lower_object_instances,
};
use super::merge_passes::{ObjectDrawPhase, draw_native_object_pass};
use super::object_stages::SERIAL;
use crate::render::batch::{BatchRenderer, InstanceBufferPool, SpriteInstance};
use crate::render::combat_light::{CombatLightDrawRecord, CombatLightRenderer};
use crate::render::draw_state::DrawState;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::surface_line::{SurfaceDraw, SurfaceLineViewport};
use crate::render::tactical_draw_plan::{
    BlitPolicy, ObjectDraw, RenderZPolicy, SpriteEncoding, TacticalLayer,
};
use crate::render::terrain_draw::{TerrainDrawRenderer, TerrainPiece};
use crate::render::terrain_draw_gpu_tests::{Gpu, GpuFrameTimer, camera, clear, sprite};
use crate::sim::projectile::ProjectileCoord;

use super::draw_plan_lowering::ObjectTexture;

const SIZE: [u32; 2] = [1024, 768];
const GROUPS: usize = 24;
const CHAIN_LINKS: usize = 12;

fn parent(id: u64, pieces: Vec<ObjectPieceInstance>) -> OwnedPlannedObject {
    OwnedPlannedObject::object(
        ObjectDraw {
            id,
            layer: TacticalLayer(2),
            display_order: id,
            policy: BlitPolicy::z_read(SpriteEncoding::Plain),
        },
        pieces,
    )
}

fn piece(
    target: ObjectTexture,
    render_z: RenderZPolicy,
    instance: SpriteInstance,
) -> ObjectPieceInstance {
    ObjectPieceInstance {
        target,
        render_z,
        instance,
    }
}

/// Each group: a Z-writing building, then an Anim parent with a translucent
/// body (25, 50 or 75% by group) and its shadow, both Z-tested on even
/// groups and no-Z on odd. A last sprite lands on the first Anim and must
/// stay above it.
fn base_scene() -> Vec<OwnedPlannedObject> {
    let mut parents = Vec::new();
    for group in 0..GROUPS {
        let x = 20.0 + (group % 8) as f32 * 120.0;
        let y = 40.0 + (group / 8) as f32 * 200.0;
        parents.push(parent(
            2 * group as u64,
            vec![piece(
                ObjectTexture::ShpPage(0),
                RenderZPolicy::ReadWrite,
                sprite([x, y], [64.0, 64.0], -10.0),
            )],
        ));
        let mut body = sprite([x + 12.0, y - 20.0], [40.0, 48.0], -2.0);
        body.draw_state = DrawState::from_native_selector(0, [2, 4, 6][group % 3]);
        let render_z = if group % 2 == 0 {
            RenderZPolicy::ReadOnly
        } else {
            RenderZPolicy::None
        };
        let mut shadow = sprite([x + 24.0, y + 30.0], [40.0, 24.0], -3.0);
        shadow.draw_state = DrawState::from_native_selector(0, 1);
        parents.push(parent(
            2 * group as u64 + 1,
            vec![
                piece(ObjectTexture::ShpPage(1), render_z, body),
                piece(
                    ObjectTexture::SpriteAtlasEdit(2, TerrainPiece::Shadow),
                    render_z,
                    shadow,
                ),
            ],
        ));
    }
    parents.push(parent(
        2 * GROUPS as u64,
        vec![piece(
            ObjectTexture::ShpPage(0),
            RenderZPolicy::None,
            sprite([40.0, 30.0], [16.0, 16.0], 0.0),
        )],
    ));
    parents
}

#[test]
#[ignore = "requires GPU; production object replay of a 24-Anim base, overlap stages against strict order"]
fn animated_base_replays_in_fixed_passes_with_strict_order_pixels() {
    let gpu = Gpu::with_features(wgpu::Features::TIMESTAMP_QUERY);
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    batch.write_camera(&gpu.queue, camera(SIZE));
    let color = gpu.target(SIZE, format);
    let cv = color.create_view(&Default::default());
    let depth = gpu.target(SIZE, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
    terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
    let page = |rgba: &[u8], index: &[u8]| {
        batch.create_texture_on_device(&gpu.device, &gpu.queue, rgba, 2, 1, Some(index))
    };
    let atlas = SpriteAtlas::from_test_pages(vec![
        page(&[40, 90, 200, 255, 30, 160, 60, 255], &[1, 2]),
        page(&[240, 200, 40, 255, 200, 40, 40, 255], &[3, 4]),
        page(&[0, 0, 0, 255, 0, 0, 0, 255], &[1, 0]),
    ]);
    let layers = lower_object_instances(base_scene().into());
    let layer = &layers[2];
    let mut pool = InstanceBufferPool::new();
    pool.upload_on_device(&gpu.device, &gpu.queue, "base", &layer.instances);
    let timer = GpuFrameTimer::new(&gpu);
    let mut replay = |serial: bool| -> (usize, f64, Vec<Vec<u8>>) {
        SERIAL.set(serial);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            0,
            wgpu::LoadOp::Clear(wgpu::Color::WHITE),
        );
        let _ = gpu.queue.submit([encoder.finish()]);
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        let (_, _, gpu_ms) = timer.measure(&gpu, |encoder| {
            draw_native_object_pass(
                encoder,
                ObjectDrawPhase::Display,
                &cv,
                &dv,
                &mut terrain,
                [0, 0, SIZE[0], SIZE[1]],
                &batch,
                pool.get("base"),
                layer,
                None,
                None,
                None,
                Some(&atlas),
                None,
                batch.default_zshape_bind_group(),
                None,
                None,
            )
        });
        SERIAL.set(false);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        let passes = terrain.closed_passes();
        (passes, gpu_ms, gpu.finish(encoder, &reads, SIZE))
    };
    let (serial, serial_ms, expected) = replay(true);
    let (staged, staged_ms, output) = replay(false);
    eprintln!(
        "serial: {} passes, {serial_ms:.3} ms; staged: {} passes, {staged_ms:.3} ms",
        serial, staged
    );
    assert!(
        expected[0] != vec![255; expected[0].len()],
        "the scene draws"
    );
    assert!(
        output[0] == expected[0],
        "colour equals strict parent order"
    );
    assert!(output[1] == expected[1], "Z equals strict parent order");
    // Ordinary buildings, translucent SHP bodies of every selector and Z policy
    // (one wave: 2 passes on every backend, no stencil pass), Z-tested shadows
    // (a read-only interval: 3 passes, 4 where WebGL2 reduces it), no-Z shadows
    // (packed), the last sprite: one transaction each, independent of the Anim
    // count. The no-Z shadows' resolve joins the last sprite's pass.
    let (packed, read_only) = if crate::render::gpu::webgl_fallback(&gpu.device) {
        (3, 4)
    } else {
        (2, 3)
    };
    assert!(serial > GROUPS * 5, "strict order: {serial}");
    assert_eq!(staged, 1 + 2 + read_only + (packed - 1) + 1);
}

/// A row of parents that each overlap the last: a shadow falling on the
/// bodies before it, then a body over that shadow. Z differs per link, so some
/// pieces are rejected; shadows overlap, so pixels halve twice; a page 3 body
/// has a transparent half, which keeps what lies under it. Every third body
/// only tests Z, and every fourth is a Z-writing edit, as a tree. Two adjacent
/// bodies follow the second link, and one translucent body mid-row has to
/// keep its own pass.
fn overlap_chain_scene() -> Vec<OwnedPlannedObject> {
    let mut parents = Vec::new();
    let mut add = |pieces| parents.push(parent(parents.len() as u64, pieces));
    for link in 0..CHAIN_LINKS {
        let x = 20.0 + link as f32 * 36.0;
        let z = [-10.0, 12.0, -30.0][link % 3];
        let mut shadow = sprite([x - 40.0, 120.0], [96.0, 48.0], z + 4.0);
        shadow.draw_state = DrawState::from_native_selector(0, 1);
        let shadow = piece(
            ObjectTexture::SpriteAtlasEdit(2, TerrainPiece::Shadow),
            RenderZPolicy::ReadOnly,
            shadow,
        );
        let instance = sprite([x, 100.0], [64.0, 64.0], z);
        let body = if link % 4 == 3 {
            let edit = ObjectTexture::SpriteAtlasEdit(3, TerrainPiece::Body);
            piece(edit, RenderZPolicy::ReadWrite, instance)
        } else if link % 3 == 2 {
            piece(ObjectTexture::ShpPage(3), RenderZPolicy::ReadOnly, instance)
        } else {
            let page = ObjectTexture::ShpPage(link % 2 * 3);
            piece(page, RenderZPolicy::ReadWrite, instance)
        };
        add(vec![shadow, body]);
        if link == 1 {
            for offset in [0.0, 20.0] {
                let adjacent = sprite([x + offset, 90.0], [28.0, 28.0], -40.0);
                add(vec![piece(
                    ObjectTexture::ShpPage(1),
                    RenderZPolicy::ReadWrite,
                    adjacent,
                )]);
            }
        }
        if link == CHAIN_LINKS / 2 - 1 {
            let mut translucent = sprite([x - 40.0, 96.0], [72.0, 72.0], -60.0);
            translucent.alpha = 0.5;
            add(vec![piece(
                ObjectTexture::ShpPage(1),
                RenderZPolicy::ReadOnly,
                translucent,
            )]);
        }
    }
    parents
}

#[test]
#[ignore = "requires GPU; production replay of overlapping bodies and shadows, overlap stages against strict order"]
fn overlapping_bodies_and_shadows_share_passes_with_strict_order_pixels() {
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    batch.write_camera(&gpu.queue, camera(SIZE));
    let color = gpu.target(SIZE, format);
    let cv = color.create_view(&Default::default());
    let depth = gpu.target(SIZE, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
    let page = |rgba: &[u8], index: &[u8]| {
        batch.create_texture_on_device(&gpu.device, &gpu.queue, rgba, 2, 1, Some(index))
    };
    let atlas = SpriteAtlas::from_test_pages(vec![
        page(&[40, 90, 200, 255, 30, 160, 60, 255], &[1, 2]),
        page(&[240, 200, 40, 255, 200, 40, 40, 255], &[3, 4]),
        page(&[0, 0, 0, 255, 0, 0, 0, 255], &[1, 0]),
        page(&[180, 120, 60, 255, 0, 0, 0, 0], &[5, 0]),
    ]);
    let layers = lower_object_instances(overlap_chain_scene().into());
    let layer = &layers[2];
    let mut pool = InstanceBufferPool::new();
    pool.upload_on_device(&gpu.device, &gpu.queue, "chain", &layer.instances);
    let mut replay = |serial: bool| -> (usize, Vec<Vec<u8>>) {
        SERIAL.set(serial);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            40000,
            wgpu::LoadOp::Clear(wgpu::Color::WHITE),
        );
        let _ = gpu.queue.submit([encoder.finish()]);
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        draw_native_object_pass(
            &mut encoder,
            ObjectDrawPhase::Display,
            &cv,
            &dv,
            &mut terrain,
            [0, 0, SIZE[0], SIZE[1]],
            &batch,
            pool.get("chain"),
            layer,
            None,
            None,
            None,
            Some(&atlas),
            None,
            batch.default_zshape_bind_group(),
            None,
            None,
        );
        SERIAL.set(false);
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        let passes = terrain.closed_passes();
        (passes, gpu.finish(encoder, &reads, SIZE))
    };
    let (serial, expected) = replay(true);
    let (staged, output) = replay(false);
    eprintln!("serial: {serial} passes; staged: {staged} passes");
    assert!(
        expected[0] != vec![255; expected[0].len()],
        "the scene draws"
    );
    assert!(
        output[0] == expected[0],
        "colour equals strict parent order"
    );
    assert!(output[1] == expected[1], "Z equals strict parent order");
    assert!(serial > CHAIN_LINKS * 3, "strict order: {serial}");
    // Both halves of the row are one interval each, the first's shadows
    // resolving in the translucent body's ordinary pass, however long the row:
    // bodies 2 passes, translucent 1, bodies 2, last resolve 1.
    if terrain.depth_tested_edits() {
        assert_eq!(staged, 2 + 1 + 2 + 1);
    }
}

/// One light record whose quad centre projects to `center` under a zero
/// camera: `project_combat_light_anchor` adds 15 rows to the planar point.
fn light_at(center: [i32; 2], surface_index: i32) -> CombatLightDrawRecord {
    let difference = center[0] * 256 / 30;
    let sum = (center[1] - 15) * 256 / 15;
    CombatLightDrawRecord {
        coord: ProjectileCoord::new((sum + difference) / 2, (sum - difference) / 2, 0),
        surface_index,
        flags: 1,
    }
}

fn effect_parent(id: u64, body: ObjectBodyDraw) -> OwnedPlannedObject {
    let mut parent = parent(id, Vec::new());
    parent.body_draw = Some(body);
    parent
}

/// Twelve disjoint groups: a Z-writing building, a combat light over it, a
/// surface store over both and a later sprite above the light. Then an
/// offscreen light and an unsupported native index, neither visible.
fn effect_scene() -> Vec<OwnedPlannedObject> {
    let mut parents = Vec::new();
    for group in 0..12 {
        let [cx, cy] = [150 + (group % 3) * 350, 90 + (group / 3) * 190];
        let [x, y] = [cx as f32, cy as f32];
        let id = 4 * group as u64;
        parents.push(parent(
            id,
            vec![piece(
                ObjectTexture::ShpPage(0),
                RenderZPolicy::ReadWrite,
                sprite([x - 32.0, y - 32.0], [64.0, 64.0], -10.0),
            )],
        ));
        parents.push(effect_parent(
            id + 1,
            ObjectBodyDraw::CombatLight(light_at([cx, cy], 40)),
        ));
        parents.push(effect_parent(
            id + 2,
            ObjectBodyDraw::Surface(SurfaceDraw::OpaqueRect {
                rect: [cx - 8, cy - 40, 48, 24],
                word: 0xf800,
            }),
        ));
        parents.push(parent(
            id + 3,
            vec![piece(
                ObjectTexture::ShpPage(0),
                RenderZPolicy::None,
                sprite([x + 20.0, y - 10.0], [40.0, 30.0], 0.0),
            )],
        ));
    }
    parents.push(effect_parent(
        100,
        ObjectBodyDraw::CombatLight(light_at([-2000, 300], 40)),
    ));
    parents.push(effect_parent(
        101,
        ObjectBodyDraw::CombatLight(light_at([500, 280], -1)),
    ));
    parents
}

#[test]
#[ignore = "requires GPU; production replay of lights and surface stores between sprites, overlap stages against strict order"]
fn effects_between_sprites_replay_in_fixed_passes_with_strict_order_pixels() {
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    batch.write_camera(&gpu.queue, camera(SIZE));
    let mut lights = CombatLightRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let mut layers = lower_object_instances(effect_scene().into());
    let layer = &mut layers[2];
    assert_eq!(layer.light_records.len(), 14);
    lights.prepare_with_device(
        &gpu.device,
        &gpu.queue,
        &layer.light_records,
        SIZE.map(|extent| extent as f32),
        [0.0; 2],
        1.0,
    );
    // An owned handle: the replay below draws the lights through `&mut`.
    let color = lights.composition_texture().clone();
    let cv = lights.composition_view();
    let depth = gpu.target(SIZE, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
    terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
    terrain.begin_surface_lines();
    let viewport = SurfaceLineViewport {
        camera: [0; 2],
        clip: [0, 0, SIZE[0] as i32, SIZE[1] as i32],
        z_origin_y: 0,
        zoom: 1.0,
    };
    layer.line_batches = layer
        .surface_draws
        .iter()
        .map(|draws| {
            terrain.prepare_surface_lines(
                &gpu.device,
                &gpu.queue,
                std::iter::empty(),
                draws.iter().copied(),
                &[],
                &[],
                &[],
                viewport,
                |_| false,
            )
        })
        .collect();
    assert_eq!(layer.line_batches.len(), 12, "each store follows a light");
    let layer = &layers[2];
    let page = |rgba: &[u8], index: &[u8]| {
        batch.create_texture_on_device(&gpu.device, &gpu.queue, rgba, 2, 1, Some(index))
    };
    let atlas =
        SpriteAtlas::from_test_pages(vec![page(&[40, 90, 200, 255, 30, 160, 60, 255], &[1, 2])]);
    let mut pool = InstanceBufferPool::new();
    pool.upload_on_device(&gpu.device, &gpu.queue, "effects", &layer.instances);
    let mut replay = |serial: bool| -> (usize, Vec<Vec<u8>>) {
        SERIAL.set(serial);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            0,
            wgpu::LoadOp::Clear(wgpu::Color {
                r: 0.25,
                g: 0.3,
                b: 0.2,
                a: 1.0,
            }),
        );
        let _ = gpu.queue.submit([encoder.finish()]);
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        draw_native_object_pass(
            &mut encoder,
            ObjectDrawPhase::Display,
            &cv,
            &dv,
            &mut terrain,
            [0, 0, SIZE[0], SIZE[1]],
            &batch,
            pool.get("effects"),
            layer,
            None,
            None,
            None,
            Some(&atlas),
            None,
            batch.default_zshape_bind_group(),
            None,
            Some(&mut lights),
        );
        SERIAL.set(false);
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        let passes = terrain.closed_passes();
        (passes, gpu.finish(encoder, &reads, SIZE))
    };
    let (serial, expected) = replay(true);
    let (staged, output) = replay(false);
    assert!(
        output[0] == expected[0],
        "colour equals strict parent order"
    );
    assert!(output[1] == expected[1], "Z equals strict parent order");
    // Strict order: per group one light pass and a snapshot/blend pair, with
    // each later sprite joining the next building's pass.
    assert_eq!(serial, 12 * 4 + 1);
    // Staged: buildings, all lights, all stores (one pair), later sprites.
    // The offscreen light and the unsupported index draw nothing.
    assert_eq!(staged, 1 + 1 + 2 + 1);
}

/// Heavy overlapping translucent smoke plume through production object replay:
/// mixed 25/50/75% selectors, mixed Z-tested and no-Z draws, transparent
/// borders, an interleaved opaque fence in the middle of the plume, and a
/// second disjoint plume, tested at zoom 1.0 (both sRGB formats) and zoomed
/// 1.5 with fractional camera scroll. Output must be bit-exact to strict
/// parent order (`SERIAL = true`) in a tiny fixed pass count.
#[test]
#[ignore = "requires GPU; overlapping translucent smoke plume matches strict parent order in minimal passes"]
fn overlapping_translucent_smoke_plume_matches_strict_order_in_minimal_passes() {
    let gpu = Gpu::new();
    let tex_w = 64u32;
    let tex_h = 32u32;
    let mut indices = vec![0u8; (tex_w * tex_h) as usize];
    let mut rgba = vec![0u8; (tex_w * tex_h * 4) as usize];
    for y in 0..tex_h {
        for x in 0..tex_w {
            let i = (y * tex_w + x) as usize;
            let idx = if x < 32 {
                let dx = x as i32 - 15;
                let dy = y as i32 - 15;
                if dx * dx + dy * dy <= 13 * 13 {
                    1 + ((x * 7 + y * 13) % 60) as u8
                } else {
                    0
                }
            } else {
                // Solid opaque block in the right half [32..64, 0..32] for
                // background Z-writing building and mid-plume fence sprite.
                61 + ((x + y) % 8) as u8
            };
            indices[i] = idx;
            if idx != 0 {
                let base = i * 4;
                rgba[base] = (80 + (idx as u32 * 3) % 150) as u8;
                rgba[base + 1] = (70 + (idx as u32 * 5) % 160) as u8;
                rgba[base + 2] = (65 + (idx as u32 * 7) % 170) as u8;
                rgba[base + 3] = 255;
            }
        }
    }

    let make_scene = |source_palette: u32| -> Vec<OwnedPlannedObject> {
        let mut parents = Vec::new();
        let mut add = |pieces| parents.push(parent(parents.len() as u64, pieces));
        let half_sprite = |pos: [f32; 2], size: [f32; 2], z: f32, right_half: bool| {
            let mut s = sprite(pos, size, z);
            s.uv_origin = [if right_half { 0.5 } else { 0.0 }, 0.0];
            s.uv_size = [size[0] / tex_w as f32, size[1] / tex_h as f32];
            s.source_palette = source_palette;
            s
        };
        // Background Z-writing building so some Z-tested smoke puffs pass depth
        // and others are occluded behind it.
        add(vec![piece(
            ObjectTexture::ShpPage(0),
            RenderZPolicy::ReadWrite,
            half_sprite([120.0, 110.0], [32.0, 32.0], -10.0, true),
        )]);
        // 36 heavily overlapping puffs in plume A + 12 overlapping puffs in
        // disjoint plume B, emitted in interleaved order.
        for step in 0..36usize {
            let x = 110.0 + (step % 6) as f32 * 5.0;
            let y = 100.0 + (step / 6) as f32 * 4.0;
            let mut puff = half_sprite([x, y], [32.0, 32.0], [-40.0, 20.0, -5.0][step % 3], false);
            puff.draw_state = DrawState::from_native_selector(0, [2, 4, 6][step % 3]);
            let render_z = if step % 4 == 0 {
                RenderZPolicy::None
            } else {
                RenderZPolicy::ReadOnly
            };
            add(vec![piece(ObjectTexture::ShpPage(0), render_z, puff)]);
            if step < 12 {
                let mut disjoint = half_sprite(
                    [360.0 + step as f32 * 3.0, 120.0],
                    [32.0, 32.0],
                    -20.0,
                    false,
                );
                disjoint.draw_state = DrawState::from_native_selector(0, [4, 6][step % 2]);
                add(vec![piece(
                    ObjectTexture::ShpPage(0),
                    RenderZPolicy::ReadOnly,
                    disjoint,
                )]);
            }
            // Interleaved opaque sprite over the middle of plume A acts as an
            // exact ordering fence between earlier and later smoke puffs.
            if step == 17 {
                add(vec![piece(
                    ObjectTexture::ShpPage(0),
                    RenderZPolicy::None,
                    half_sprite([124.0, 112.0], [16.0, 16.0], 0.0, true),
                )]);
            }
        }
        parents
    };

    for (format, zoom, cam_pos, indexed) in [
        (
            wgpu::TextureFormat::Bgra8UnormSrgb,
            1.0f32,
            [0.0f32, 0.0],
            false,
        ),
        (
            wgpu::TextureFormat::Rgba8UnormSrgb,
            1.0f32,
            [0.0f32, 0.0],
            true,
        ),
        (
            wgpu::TextureFormat::Bgra8UnormSrgb,
            1.5f32,
            [12.25f32, 7.75],
            false,
        ),
    ] {
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let mut cam = camera(SIZE);
        cam.zoom = zoom;
        cam.camera_pos = cam_pos;
        batch.write_camera(&gpu.queue, cam);
        let color = gpu.target(SIZE, format);
        let cv = color.create_view(&Default::default());
        let depth = gpu.target(SIZE, wgpu::TextureFormat::Depth32Float);
        let dv = depth.create_view(&Default::default());
        let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
        let (atlas, source_palette) = if indexed {
            let palette = crate::assets::pal_file::Palette::from_rgb(|idx| {
                [
                    (80 + (idx as u32 * 3) % 150) as u8,
                    (70 + (idx as u32 * 5) % 160) as u8,
                    (65 + (idx as u32 * 7) % 170) as u8,
                ]
            });
            SpriteAtlas::from_test_indexed_page(
                &gpu.device,
                &gpu.queue,
                &batch,
                [tex_w, tex_h],
                &indices,
                &palette,
            )
        } else {
            let smoke_page = batch.create_texture_on_device(
                &gpu.device,
                &gpu.queue,
                &rgba,
                tex_w,
                tex_h,
                Some(&indices),
            );
            (SpriteAtlas::from_test_pages(vec![smoke_page]), 0)
        };
        let layers = lower_object_instances(make_scene(source_palette).into());
        let layer = &layers[2];
        let mut pool = InstanceBufferPool::new();
        pool.upload_on_device(&gpu.device, &gpu.queue, "smoke", &layer.instances);
        let mut replay = |serial: bool| -> (usize, Vec<Vec<u8>>) {
            SERIAL.set(serial);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            clear(
                &mut encoder,
                &cv,
                &dv,
                50000,
                wgpu::LoadOp::Clear(wgpu::Color {
                    r: 0.35,
                    g: 0.45,
                    b: 0.3,
                    a: 1.0,
                }),
            );
            let _ = gpu.queue.submit([encoder.finish()]);
            terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            draw_native_object_pass(
                &mut encoder,
                ObjectDrawPhase::Display,
                &cv,
                &dv,
                &mut terrain,
                [0, 0, SIZE[0], SIZE[1]],
                &batch,
                pool.get("smoke"),
                layer,
                None,
                None,
                None,
                Some(&atlas),
                None,
                batch.default_zshape_bind_group(),
                None,
                None,
            );
            SERIAL.set(false);
            let reads = [
                gpu.read(&mut encoder, &color),
                gpu.read(&mut encoder, &depth),
            ];
            let passes = terrain.closed_passes();
            (passes, gpu.finish(encoder, &reads, SIZE))
        };
        let (serial, expected) = replay(true);
        let (staged, output) = replay(false);
        assert!(
            output[0] == expected[0],
            "colour equals strict parent order (format={format:?}, zoom={zoom}, indexed={indexed})"
        );
        assert!(
            output[1] == expected[1],
            "Z equals strict parent order (format={format:?}, zoom={zoom}, indexed={indexed})"
        );
        // Strict order emits a packed snapshot+resolve pair per smoke puff (48 puffs => ~96+ passes).
        // Staged replay collapses before/after fence into 2 translucent stages (1 wave each; first
        // wave's live pass folds into the fence ordinary pass -> 5 passes total!).
        assert!(
            serial >= 90,
            "strict order expected >= 90 passes, got {serial}"
        );
        assert!(
            staged <= 6,
            "overlapping translucent smoke must collapse passes (got {staged}, serial={serial})"
        );
    }
}

/// Multi-wave handoff (> MAX_REPLAY stacked puffs), multi-atlas page switching,
/// disjoint-record packing beside replaying windows, negative signed Z, inset
/// tactical scissor, and near-1.0 zoom (`0.9991`, where `world_block_corner`
/// shifts by `ZOOM_BLOCK_SHIFT`) must all match strict parent order bit-for-bit.
#[test]
#[ignore = "requires GPU; multi-wave, multi-atlas, near-1.0 zoom and negative Z translucent SHP parity"]
fn multi_wave_multi_atlas_and_near_one_zoom_translucent_shps_match_strict_order() {
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let tex_w = 32u32;
    let tex_h = 32u32;
    let make_page = |batch: &BatchRenderer, seed: u8| {
        let mut indices = vec![0u8; (tex_w * tex_h) as usize];
        let mut rgba = vec![0u8; (tex_w * tex_h * 4) as usize];
        for y in 0..tex_h {
            for x in 0..tex_w {
                let i = (y * tex_w + x) as usize;
                let dx = x as i32 - 15;
                let dy = y as i32 - 15;
                if dx * dx + dy * dy <= 14 * 14 {
                    let idx = 1 + ((x * 5 + y * 9 + u32::from(seed) * 17) % 60) as u8;
                    indices[i] = idx;
                    let b = i * 4;
                    rgba[b] = (70 + (idx as u32 * 3 + u32::from(seed) * 29) % 170) as u8;
                    rgba[b + 1] = (60 + (idx as u32 * 5 + u32::from(seed) * 19) % 170) as u8;
                    rgba[b + 2] = (80 + (idx as u32 * 7 + u32::from(seed) * 11) % 160) as u8;
                    rgba[b + 3] = 255;
                }
            }
        }
        batch.create_texture_on_device(&gpu.device, &gpu.queue, &rgba, tex_w, tex_h, Some(&indices))
    };

    let make_scene = || -> Vec<OwnedPlannedObject> {
        let mut parents = Vec::new();
        let mut add = |pieces| parents.push(parent(parents.len() as u64, pieces));
        let puff = |pos: [f32; 2], z: f32, selector: u8| {
            let mut s = sprite(pos, [32.0, 32.0], z);
            s.draw_state = DrawState::from_native_selector(0, selector);
            s
        };
        // 56 stacked overlapping puffs on page 0 (> MAX_REPLAY=48 -> forces
        // multi-wave LiveTail flush between wave 0 and wave 1), including a
        // negative signed Z candidate and a small-to-large merge bridge.
        add(vec![piece(
            ObjectTexture::ShpPage(0),
            RenderZPolicy::ReadOnly,
            puff([100.0, 100.0], -40000.0, 4),
        )]);
        add(vec![piece(
            ObjectTexture::ShpPage(0),
            RenderZPolicy::ReadOnly,
            puff([134.0, 100.0], -10.0, 2),
        )]);
        // Bridges the two disjoint puffs above into one merged window.
        add(vec![piece(
            ObjectTexture::ShpPage(0),
            RenderZPolicy::ReadOnly,
            puff([116.0, 100.0], -5.0, 6),
        )]);
        for i in 0..54usize {
            let x = 112.0 + (i % 4) as f32 * 3.0;
            let y = 100.0 + (i / 18) as f32 * 3.0;
            // Page 1 at i == 25 forces an atlas-page wave break mid-stack.
            let page = if i == 25 { 1 } else { 0 };
            add(vec![piece(
                ObjectTexture::ShpPage(page),
                if i % 5 == 0 {
                    RenderZPolicy::None
                } else {
                    RenderZPolicy::ReadOnly
                },
                puff([x, y], -10.0, [2, 4, 6][i % 3]),
            )]);
        }
        // Disjoint single puffs on page 0 and page 1 (exercising disjoint
        // packing alongside replaying windows and atlas switching).
        for j in 0..6usize {
            let x = 525.0 + j as f32 * 48.0;
            add(vec![piece(
                ObjectTexture::ShpPage(j % 2),
                RenderZPolicy::ReadOnly,
                puff([x, 120.0], -10.0, [2, 4, 6][j % 3]),
            )]);
        }
        parents
    };

    for (zoom, cam_pos, tactical, expect_collapsed) in [
        (1.0f32, [0.0f32, 0.0], [16u32, 16, 900, 700], true),
        (0.9991f32, [0.5f32, 0.5], [16u32, 16, 900, 700], false),
    ] {
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let mut cam = camera(SIZE);
        cam.zoom = zoom;
        cam.camera_pos = cam_pos;
        batch.write_camera(&gpu.queue, cam);
        let color = gpu.target(SIZE, format);
        let cv = color.create_view(&Default::default());
        let depth = gpu.target(SIZE, wgpu::TextureFormat::Depth32Float);
        let dv = depth.create_view(&Default::default());
        let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
        let atlas = SpriteAtlas::from_test_pages(vec![make_page(&batch, 1), make_page(&batch, 7)]);
        let layers = lower_object_instances(make_scene().into());
        let layer = &layers[2];
        let mut pool = InstanceBufferPool::new();
        pool.upload_on_device(&gpu.device, &gpu.queue, "multi", &layer.instances);
        let mut replay = |serial: bool| -> (usize, Vec<Vec<u8>>, usize, usize) {
            SERIAL.set(serial);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            clear(
                &mut encoder,
                &cv,
                &dv,
                40000,
                wgpu::LoadOp::Clear(wgpu::Color {
                    r: 0.2,
                    g: 0.3,
                    b: 0.4,
                    a: 1.0,
                }),
            );
            let _ = gpu.queue.submit([encoder.finish()]);
            terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            draw_native_object_pass(
                &mut encoder,
                ObjectDrawPhase::Display,
                &cv,
                &dv,
                &mut terrain,
                tactical,
                &batch,
                pool.get("multi"),
                layer,
                None,
                None,
                None,
                Some(&atlas),
                None,
                batch.default_zshape_bind_group(),
                None,
                None,
            );
            SERIAL.set(false);
            let reads = [
                gpu.read(&mut encoder, &color),
                gpu.read(&mut encoder, &depth),
            ];
            let passes = terrain.closed_passes();
            let packed_stats = terrain.packed_frame_stats();
            (
                passes,
                gpu.finish(encoder, &reads, SIZE),
                packed_stats.waves,
                packed_stats.pieces,
            )
        };
        let (serial, expected, _, _) = replay(true);
        let (staged, output, waves, pieces) = replay(false);
        assert!(
            output[0] == expected[0],
            "colour equals strict parent order (zoom={zoom})"
        );
        assert!(
            output[1] == expected[1],
            "Z equals strict parent order (zoom={zoom})"
        );
        assert_eq!(
            pieces, 63,
            "all 63 translucent SHPs accounted in perf stats"
        );
        if expect_collapsed {
            assert!(
                waves >= 3,
                "multi-wave + page break exercised ({waves} waves)"
            );
            assert!(
                staged <= 10 && serial >= 120,
                "multi-wave translucent SHPs collapse passes (staged={staged}, serial={serial})"
            );
        }
    }
}

#[test]
#[ignore = "requires GPU; disjoint warping composites batch while halo-adjacent and overlapping warps match strict parent order"]
fn disjoint_and_halo_overlapping_warping_composites_match_strict_order() {
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    batch.write_camera(&gpu.queue, camera(SIZE));
    let color = gpu.target(SIZE, format);
    let cv = color.create_view(&Default::default());
    let depth = gpu.target(SIZE, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
    let page = |rgba: &[u8], index: &[u8]| {
        batch.create_texture_on_device(&gpu.device, &gpu.queue, rgba, 2, 1, Some(index))
    };
    let atlas = SpriteAtlas::from_test_pages(vec![
        page(&[40, 120, 220, 255, 220, 180, 40, 255], &[1, 2]),
        page(&[220, 60, 180, 255, 60, 220, 100, 255], &[3, 4]),
    ]);

    let mut parents = Vec::new();
    let mut id = 0u64;
    // Background stripes so warp horizontal displacement reads distinct words.
    for stripe in 0..16 {
        let mut bg = sprite([10.0 + stripe as f32 * 60.0, 20.0], [56.0, 320.0], -5.0);
        bg.draw_state = DrawState::from_native_selector(0, 0);
        parents.push(parent(
            id,
            vec![piece(
                ObjectTexture::ShpPage(stripe % 2),
                RenderZPolicy::ReadWrite,
                bg,
            )],
        ));
        id += 1;
    }
    // 8 widely spaced disjoint warping composites (selector 8 | 4 = 12, ReadOnly):
    // all 8 must share one packed wave.
    for k in 0..8 {
        let x = 20.0 + k as f32 * 116.0;
        let mut warp = sprite([x, 40.0], [40.0, 40.0], -10.0);
        warp.draw_state = DrawState::from_native_selector(0, 8 | 4);
        parents.push(parent(
            id,
            vec![piece(
                ObjectTexture::ShpPage(k % 2),
                RenderZPolicy::ReadOnly,
                warp,
            )],
        ));
        id += 1;
    }
    // Two composites separated by 2 px horizontally: the left warp's 3 px read
    // halo intersects the right composite, so they must stay strictly ordered.
    let mut right_first = sprite([162.0, 140.0], [40.0, 40.0], -12.0);
    right_first.draw_state = DrawState::from_native_selector(0, 8 | 2);
    parents.push(parent(
        id,
        vec![piece(
            ObjectTexture::ShpPage(1),
            RenderZPolicy::ReadOnly,
            right_first,
        )],
    ));
    id += 1;
    let mut left_reads_right = sprite([120.0, 140.0], [40.0, 40.0], -14.0);
    left_reads_right.draw_state = DrawState::from_native_selector(0, 8 | 6);
    parents.push(parent(
        id,
        vec![piece(
            ObjectTexture::ShpPage(0),
            RenderZPolicy::ReadOnly,
            left_reads_right,
        )],
    ));
    id += 1;
    // Directly overlapping warping composite over the left one.
    let mut overlap = sprite([130.0, 150.0], [40.0, 40.0], -16.0);
    overlap.draw_state = DrawState::from_native_selector(0, 8 | 4);
    parents.push(parent(
        id,
        vec![piece(
            ObjectTexture::ShpPage(1),
            RenderZPolicy::ReadOnly,
            overlap,
        )],
    ));

    let layers = lower_object_instances(parents.into());
    let layer = &layers[2];
    let mut pool = InstanceBufferPool::new();
    pool.upload_on_device(&gpu.device, &gpu.queue, "warps", &layer.instances);
    let mut replay = |serial: bool| -> (usize, usize, Vec<Vec<u8>>) {
        SERIAL.set(serial);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            40000,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        let _ = gpu.queue.submit([encoder.finish()]);
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        draw_native_object_pass(
            &mut encoder,
            ObjectDrawPhase::Display,
            &cv,
            &dv,
            &mut terrain,
            [0, 0, SIZE[0], SIZE[1]],
            &batch,
            pool.get("warps"),
            layer,
            None,
            None,
            None,
            Some(&atlas),
            None,
            batch.default_zshape_bind_group(),
            None,
            None,
        );
        SERIAL.set(false);
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        (
            terrain.closed_passes(),
            terrain.packed_frame_stats().waves,
            gpu.finish(encoder, &reads, SIZE),
        )
    };
    let (serial_passes, _, expected) = replay(true);
    let (staged_passes, waves, output) = replay(false);
    assert!(output[0] == expected[0], "warp colour equals strict order");
    assert!(output[1] == expected[1], "warp depth equals strict order");
    assert!(
        waves <= 4 && staged_passes < serial_passes / 2,
        "disjoint warping composites collapse waves (waves={waves}, staged={staged_passes}, serial={serial_passes})"
    );
}

#[test]
#[ignore = "requires GPU; cached ordinary sprite state binds and multi-replay translucent SHP windows match strict order"]
fn cached_ordinary_binds_and_packed_translucent_windows_match_strict_order() {
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let cam = camera(SIZE);
    batch.write_camera(&gpu.queue, cam);
    let color = gpu.target(SIZE, format);
    let cv = color.create_view(&Default::default());
    let depth = gpu.target(SIZE, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);

    let (tex_w, tex_h) = (24u32, 24u32);
    let make_page = |rgb: [u8; 3], idx: u8| {
        let mut rgba = vec![0u8; (tex_w * tex_h * 4) as usize];
        let mut indices = vec![0u8; (tex_w * tex_h) as usize];
        for y in 2..tex_h - 2 {
            for x in 2..tex_w - 2 {
                let p = (y * tex_w + x) as usize;
                rgba[p * 4..p * 4 + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                indices[p] = idx;
            }
        }
        batch.create_texture_on_device(&gpu.device, &gpu.queue, &rgba, tex_w, tex_h, Some(&indices))
    };
    let atlas = SpriteAtlas::from_test_pages(vec![
        make_page([210, 60, 40], 12),
        make_page([50, 175, 220], 24),
    ]);

    let make_sprite = |pos: [f32; 2], z_adjust: f32, selector: u8| {
        let mut s = sprite(pos, [tex_w as f32, tex_h as f32], z_adjust);
        if selector != 0 {
            s.draw_state = DrawState::from_native_selector(0, selector);
        }
        s
    };

    let mut parents = Vec::new();
    let mut id = 1u64;
    // 1) Alternating ordinary sprites across ShpPage(0)/ShpPage(1) and Z policies:
    //    mix of disjoint, overlapping same-key, and overlapping cross-key sprites.
    for i in 0..8u32 {
        let page = (i % 2) as usize;
        let x = 16.0 + (i as f32) * 28.0;
        let policy = if i % 3 == 0 {
            RenderZPolicy::ReadWrite
        } else {
            RenderZPolicy::ReadOnly
        };
        parents.push(parent(
            id,
            vec![piece(
                ObjectTexture::ShpPage(page),
                policy,
                make_sprite([x, 20.0], -10.0 - i as f32, 0),
            )],
        ));
        id += 1;
    }
    // Cross-key overlap chain on the same pixels (page 0 -> page 1 -> page 0).
    for (step, (page, policy, z)) in [
        (0, RenderZPolicy::ReadWrite, -12.0),
        (1, RenderZPolicy::ReadOnly, -12.0),
        (0, RenderZPolicy::ReadWrite, -12.0),
        (1, RenderZPolicy::None, 0.0),
    ]
    .into_iter()
    .enumerate()
    {
        parents.push(parent(
            id,
            vec![piece(
                ObjectTexture::ShpPage(page),
                policy,
                make_sprite([60.0 + step as f32 * 4.0, 80.0 + step as f32 * 3.0], z, 0),
            )],
        ));
        id += 1;
    }

    // 2) Disjoint translucent SHP sprites plus replaying plumes on mixed atlas
    //    pages so packed records cross the 32-bit `earlier.x -> earlier.y` lane
    //    boundary (`shift >= 32`) inside one shared 128-slot uniform buffer.
    for slot in 0..34u32 {
        let col = slot % 17;
        let row = slot / 17;
        let x = 20.0 + col as f32 * 56.0;
        let y = 140.0 + row as f32 * 56.0;
        parents.push(parent(
            id,
            vec![piece(
                ObjectTexture::ShpPage(0),
                RenderZPolicy::ReadOnly,
                make_sprite([x, y], -20.0, 2),
            )],
        ));
        id += 1;
    }
    for &(page, base_x, base_y) in &[
        (0usize, 30.0f32, 280.0f32),
        (1usize, 180.0f32, 280.0f32),
        (0usize, 330.0f32, 280.0f32),
    ] {
        for (k, selector) in [2u8, 4, 6].into_iter().enumerate() {
            parents.push(parent(
                id,
                vec![piece(
                    ObjectTexture::ShpPage(page),
                    RenderZPolicy::ReadOnly,
                    make_sprite(
                        [base_x + k as f32 * 6.0, base_y + k as f32 * 5.0],
                        -20.0,
                        selector,
                    ),
                )],
            ));
            id += 1;
        }
    }

    // 3) Disjoint warping packed composites mixing ReadOnly and ReadWrite in
    //    one wave to exercise `draw_packed_disjoint` and coalesced
    //    `snap_rects + clear_rects` and `read_scratch + write_scratch` uploads.
    for &(policy, x) in &[
        (RenderZPolicy::ReadOnly, 520.0f32),
        (RenderZPolicy::ReadWrite, 640.0f32),
    ] {
        let mut warp = make_sprite([x, 280.0], -15.0, 4);
        warp.draw_state = DrawState::from_native_selector(0, 4 | 8);
        parents.push(parent(
            id,
            vec![piece(ObjectTexture::ShpPage(0), policy, warp)],
        ));
        id += 1;
    }

    let layers = lower_object_instances(parents.into());
    let layer = &layers[2];
    let mut pool = InstanceBufferPool::new();
    pool.upload_on_device(&gpu.device, &gpu.queue, "ord_trans", &layer.instances);

    let mut replay = |serial: bool| -> Vec<Vec<u8>> {
        SERIAL.set(serial);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            45000,
            wgpu::LoadOp::Clear(wgpu::Color {
                r: 0.2,
                g: 0.3,
                b: 0.25,
                a: 1.0,
            }),
        );
        let _ = gpu.queue.submit([encoder.finish()]);
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        draw_native_object_pass(
            &mut encoder,
            ObjectDrawPhase::Display,
            &cv,
            &dv,
            &mut terrain,
            [0, 0, SIZE[0], SIZE[1]],
            &batch,
            pool.get("ord_trans"),
            layer,
            None,
            None,
            None,
            Some(&atlas),
            None,
            batch.default_zshape_bind_group(),
            None,
            None,
        );
        SERIAL.set(false);
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        gpu.finish(encoder, &reads, SIZE)
    };
    let expected = replay(true);
    let output = replay(false);
    assert!(
        output[0] == expected[0],
        "cached ordinary binds and multi-replay translucent colour must equal strict order"
    );
    assert!(
        output[1] == expected[1],
        "cached ordinary binds and multi-replay translucent depth must equal strict order"
    );
}
