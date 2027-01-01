//! The finished terrain layer, kept between frames.
//!
//! VERA scheduling only; no native counterpart. Terrain tiles, smudges,
//! remembered buildings and cell bodies are the frame's widest draws, and
//! their pixels are a pure function of [`TerrainInputs`] and [`TerrainDraws`]. While those hold still, the layer's colour
//! and depth come back by copy instead of being drawn again. The copy out
//! waits for the second equal frame.
//!
//! A moved camera reuses a kept copy of the ground, the tiles and smudges
//! under the cell bodies. At a whole zoom the move is whole pixels, the
//! world pixels moved times the zoom, so the ground moves with it unchanged:
//! the frame draws only the strips it exposed, and the depth moves through
//! [`DepthShift`] by as many rows as the Z seed's origin row moved (none
//! while the seed pans with the view, `native_z::ZSeed`). A fractional zoom
//! draws the ground in full. Remembered buildings and cell bodies stay out
//! of that copy and draw every frame. What the kept ground
//! was drawn from is compared with this frame's, over the pixels it still
//! shows; anything else in the frame that changed draws the ground in full.

use crate::render::batch::{CameraUniform, SpriteInstance};
use crate::render::depth_shift::DepthShift;
use crate::render::shroud_buffer::{KeptPlane, ShroudBuffer};
use crate::render::tactical_draw_plan::{DrawId, RenderZPolicy};

/// The atlas a body samples. Every body draws through the same SHP pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellBodyAtlas {
    /// Ordinary overlays (`OverlayAtlas`, primary 1x/2x page).
    Overlay,
    /// Compact 4x HD overlay page (`OverlayAtlas`, page 1).
    Overlay4x,
    /// High-bridge bodies (`BridgeAtlas`, primary 1x/2x page).
    Bridge,
    /// Compact 4x HD high-bridge body page (`BridgeAtlas`, page 1).
    Bridge4x,
}

/// How one uploaded body instance draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellBodyDraw {
    pub atlas: CellBodyAtlas,
    pub render_z: RenderZPolicy,
}

/// Texture/pipeline identity retained after native object ordering is decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectTexture {
    /// Ordered DSurface calls, fenced into this parent's native draw slot.
    SurfaceLines(usize),
    /// Temporary System62E280 Spotlight, in this parent's body slot.
    CombatLight(usize),
    /// Initial Building Extras status, sharing the late run's instance range.
    Status(usize),
    /// Per-piece native destination edit; never a texture-only coalesced draw.
    TerrainShp(crate::render::terrain_draw::TerrainPiece),
    /// Per-piece native destination edit from the compact 4x HD overlay page.
    TerrainShp4x(crate::render::terrain_draw::TerrainPiece),
    /// An atlas SHP whose source mask performs a native destination edit.
    SpriteAtlasEdit(usize, crate::render::terrain_draw::TerrainPiece),
    UnitAtlasPage(usize),
    /// Several ordinary voxel pieces on one page, instanced together.
    VoxelGroup(usize),
    UnitPosePage(usize),
    ShpPage(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectDrawRun {
    pub target: ObjectTexture,
    pub render_z: RenderZPolicy,
    /// Destination-dependent material is composed once per retained parent.
    /// Opaque runs leave this empty and retain cross-parent atlas batching.
    pub packed_parent: Option<DrawId>,
    pub start: u32,
    pub count: u32,
}

/// Every instance stream the terrain layer draws.
pub const TERRAIN_STREAMS: [&str; 4] = ["terrain", "smudge", "cell_body", "fogged_objects"];

const COPIES: wgpu::TextureUsages =
    wgpu::TextureUsages::COPY_SRC.union(wgpu::TextureUsages::COPY_DST);

/// The fewest frames between copies of the ground that could not be reused,
/// so one that changes every frame costs a fraction of a copy per frame.
const GROUND_KEEP_INTERVAL: u32 = 4;

/// What the terrain layer's pixels are drawn from, with its [`TerrainDraws`].
#[derive(PartialEq)]
pub struct TerrainInputs {
    /// The generation of each of [`TERRAIN_STREAMS`].
    pub streams: [u64; 4],
    pub camera: CameraUniform,
    /// Group 0 of the world pipelines, and the generation of the A plane and
    /// smooth lightmap it samples.
    pub camera_group: wgpu::BindGroup,
    pub a_plane: u64,
    pub smooth_light: u64,
    pub tactical: [u32; 4],
    /// The z-shape and atlas pages the remembered buildings' runs draw
    /// through.
    pub fogged_sources: Vec<wgpu::BindGroup>,
    pub atlases: [Option<wgpu::BindGroup>; 4],
    /// The generation of the tile and overlay atlases' HD art twins, whose
    /// art lands under the bindings in `atlases` (`RgbaTwin::generation`).
    pub twin_art: [u64; 2],
    /// The colour and depth targets it is drawn into.
    pub targets: [wgpu::Texture; 2],
}

/// This frame's cell bodies and remembered buildings' runs in the terrain
/// layer, borrowed from the frame: a frame equal to the last copies nothing.
#[derive(Clone, Copy)]
pub struct TerrainDraws<'a> {
    pub cell_bodies: &'a [CellBodyDraw],
    pub fogged_runs: &'a [ObjectDrawRun],
}

/// The [`TerrainDraws`] of the last frame's layer, refilled in place when a
/// frame changes them.
#[derive(Default)]
struct DrawnDraws {
    cell_bodies: Vec<CellBodyDraw>,
    fogged_runs: Vec<ObjectDrawRun>,
}

impl DrawnDraws {
    fn matches(&self, draws: TerrainDraws<'_>) -> bool {
        self.cell_bodies == draws.cell_bodies && self.fogged_runs == draws.fogged_runs
    }

    fn record(&mut self, draws: TerrainDraws<'_>) {
        self.cell_bodies.clear();
        self.cell_bodies.extend_from_slice(draws.cell_bodies);
        self.fogged_runs.clear();
        self.fogged_runs.extend_from_slice(draws.fogged_runs);
    }
}

/// This frame's instances and A plane under the ground.
#[derive(Clone, Copy)]
pub struct GroundFrame<'a> {
    pub terrain: &'a [SpriteInstance],
    pub smudge: &'a [SpriteInstance],
    pub a_plane: Option<&'a ShroudBuffer>,
}

/// How a frame gets its terrain layer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TerrainStep {
    /// Draw it, keeping a copy of the ground and of the whole layer.
    Draw { keep_ground: bool, keep_whole: bool },
    /// [`TerrainPicture::shift`] the kept ground in, then draw its
    /// [`GroundShift::strips`] and the cell bodies.
    Shift(GroundShift),
    /// [`TerrainPicture::restore`] the kept copy.
    Restore,
}

impl TerrainStep {
    /// The target rects, some possibly empty, this step draws ground into.
    pub fn ground_areas(self, tactical: [u32; 4]) -> [[u32; 4]; 2] {
        match self {
            Self::Draw { .. } => [tactical, [0; 4]],
            Self::Shift(shift) => shift.strips,
            Self::Restore => [[0; 4]; 2],
        }
    }
}

/// How the kept ground lands in the targets under a moved camera. Rects are
/// x, y, width, height in target pixels.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GroundShift {
    /// The target pixels the kept ground still shows.
    overlap: [u32; 4],
    /// The target pixel `p` shows the kept pixel `p + offset`: the camera's
    /// move in world pixels times the zoom.
    offset: [i32; 2],
    /// What the kept depth gains: the rows the Z seed's origin row moved
    /// (`CameraUniform::native_z_origin_row`).
    rows: i32,
    /// The rest of the tactical rect, which the kept ground lacks; either
    /// may be empty.
    strips: [[u32; 4]; 2],
    /// Target pixels per world pixel: the camera's zoom, a whole number.
    zoom: i32,
}

impl GroundShift {
    /// The shift for the camera `kept` moved to `now` over the tactical rect,
    /// if only its position moved, at a whole zoom, and the kept ground still
    /// shows at least three quarters of the rect.
    ///
    /// The camera's owner rounds its position to whole world pixels
    /// (`BatchRenderer::update_cameras`), the world blitters snap every
    /// corner to whole world pixels from it, and a world pixel is a block
    /// `zoom` target pixels wide (`world_block_corner` in tactical_a.wgsl).
    /// At a whole zoom every quad and A plane read then moves by the world
    /// pixels moved times the zoom, whole target pixels, and the ground with
    /// them unchanged but for its Z (`rows`). A fractional zoom moves the
    /// blocks' edges by fractions of a pixel. HD art's twins, sampled
    /// linearly, also need the GPU to interpolate a moved quad's UVs alike,
    /// or a rare pixel's colour rounds one step apart.
    fn for_cameras(tactical: [u32; 4], kept: &CameraUniform, now: &CameraUniform) -> Option<Self> {
        let unmoved = |camera: &CameraUniform| CameraUniform {
            camera_pos: [0.0; 2],
            native_z_pan: 0.0,
            subpixel_offset: [0.0; 2],
            ..*camera
        };
        let whole_offset = |offset: [f32; 2]| {
            offset
                .into_iter()
                .all(|value| value.is_finite() && value.fract() == 0.0)
        };
        if unmoved(now) != unmoved(kept)
            || now.zoom < 1.0
            || now.zoom.fract() != 0.0
            || !whole_offset(kept.subpixel_offset)
            || !whole_offset(now.subpixel_offset)
        {
            return None;
        }
        let zoom = now.zoom as i32;
        let offset = |axis: usize| {
            let world_delta = (now.camera_pos[axis] - kept.camera_pos[axis]) as i32;
            let subpixel_delta =
                (now.subpixel_offset[axis] - kept.subpixel_offset[axis]) as i32;
            world_delta
                .saturating_mul(zoom)
                .saturating_sub(subpixel_delta)
        };
        Self::between_pixels(
            tactical,
            [offset(0), offset(1)],
            zoom,
            now.native_z_origin_row()
                .wrapping_sub(kept.native_z_origin_row()),
        )
    }

    /// The shift for a camera moved by `moved` world pixels at the whole
    /// zoom `zoom` over the tactical rect, if the kept ground still shows at
    /// least three quarters of it.
    #[cfg(test)]
    fn between(
        tactical: [u32; 4],
        moved: [i32; 2],
        zoom: i32,
        rows: i32,
    ) -> Option<Self> {
        Self::between_pixels(tactical, moved.map(|world| world.saturating_mul(zoom)), zoom, rows)
    }

    /// The shift for a target-pixel delta `[dx, dy]` at whole `zoom` over the
    /// tactical rect, if the kept ground still shows at least three quarters
    /// of it.
    fn between_pixels(
        [x, y, width, height]: [u32; 4],
        [dx, dy]: [i32; 2],
        zoom: i32,
        rows: i32,
    ) -> Option<Self> {
        let (width, height) = (width as i32, height as i32);
        let (left, right) = (dx.saturating_neg().max(0), width - dx.max(0));
        let (top, bottom) = (dy.saturating_neg().max(0), height - dy.max(0));
        if right <= left || bottom <= top {
            return None;
        }
        let tactical = i64::from(width) * i64::from(height);
        let shown = i64::from(right - left) * i64::from(bottom - top);
        if (tactical - shown) * 4 > tactical {
            return None;
        }
        let rect = |l: i32, t: i32, r: i32, b: i32| {
            [x + l as u32, y + t as u32, (r - l) as u32, (b - t) as u32]
        };
        Some(Self {
            overlap: rect(left, top, right, bottom),
            offset: [dx, dy],
            rows,
            strips: [
                if dx > 0 {
                    rect(right, 0, width, height)
                } else {
                    rect(0, 0, left, height)
                },
                if dy > 0 {
                    rect(left, bottom, right, height)
                } else {
                    rect(left, 0, right, top)
                },
            ],
            zoom,
        })
    }

    /// The world pixels (left, top, right, bottom) `overlap` shows under
    /// `camera` and its integer `subpixel_offset`
    /// (`BatchRenderer::update_cameras`): target pixel `p` shows world pixel
    /// `camera + (p - subpixel_offset).div_euclid(zoom)`.
    fn world_area(&self, camera: [f32; 2], subpixel_offset: [f32; 2]) -> [i32; 4] {
        let [x, y, width, height] = self.overlap.map(|side| side as i32);
        let [camera_x, camera_y] = camera.map(|side| side as i32);
        let [sub_x, sub_y] = subpixel_offset.map(|side| side as i32);
        // `between_pixels` never leaves the overlap empty: `start + length - 1`
        // is its last pixel.
        let world = |start: i32, length: i32, sub: i32| {
            [start, start + length - 1].map(|pixel| (pixel - sub).div_euclid(self.zoom))
        };
        let ([left, last_column], [top, last_row]) = (world(x, width, sub_x), world(y, height, sub_y));
        [
            left + camera_x,
            top + camera_y,
            last_column + 1 + camera_x,
            last_row + 1 + camera_y,
        ]
    }
}

/// Whether two instance lists draw the same on the world pixels `area`
/// (left, top, right, bottom): the same quads over it, in the same order.
/// The quads' edges snap to whole world pixels as the shaders snap them at
/// every zoom (`world_block_corner`), so this is exact.
fn same_quads_over(area: [i32; 4], kept: &[SpriteInstance], now: &[SpriteInstance]) -> bool {
    let over = |quad: &&SpriteInstance| {
        let snapped = |axis: usize| {
            let (start, end) = (quad.position[axis], quad.position[axis] + quad.size[axis]);
            let (start, end) = ((start + 0.5).floor(), (end + 0.5).floor());
            (start.min(end), start.max(end))
        };
        let (left, right) = snapped(0);
        let (top, bottom) = snapped(1);
        left < area[2] as f32
            && right > area[0] as f32
            && top < area[3] as f32
            && bottom > area[1] as f32
    };
    kept.iter()
        .filter(over)
        .map(bytemuck::bytes_of)
        .eq(now.iter().filter(over).map(bytemuck::bytes_of))
}

fn fits(kept: &wgpu::Texture, target: &wgpu::Texture) -> bool {
    kept.size() == target.size() && kept.format() == target.format()
}

fn kept_texture(
    device: &wgpu::Device,
    label: &str,
    target: &wgpu::Texture,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some(label),
        size: target.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: target.format(),
        usage,
        view_formats: &[],
    })
}

/// A copy of the ground, and what it was drawn from.
struct KeptGround {
    /// Colour and depth.
    textures: [wgpu::Texture; 2],
    /// The [`DepthShift`] binding of the depth.
    depth_binding: wgpu::BindGroup,
    camera: CameraUniform,
    camera_group: wgpu::BindGroup,
    smooth_light: u64,
    tactical: [u32; 4],
    atlases: [Option<wgpu::BindGroup>; 4],
    twin_art: [u64; 2],
    terrain: Vec<SpriteInstance>,
    smudge: Vec<SpriteInstance>,
    a_plane: Option<KeptPlane>,
}

impl KeptGround {
    fn record(&mut self, inputs: &TerrainInputs, ground: GroundFrame<'_>) {
        self.camera = inputs.camera;
        self.camera_group.clone_from(&inputs.camera_group);
        self.smooth_light = inputs.smooth_light;
        self.tactical = inputs.tactical;
        self.atlases.clone_from(&inputs.atlases);
        self.twin_art = inputs.twin_art;
        self.terrain.clear();
        self.terrain.extend_from_slice(ground.terrain);
        self.smudge.clear();
        self.smudge.extend_from_slice(ground.smudge);
        self.a_plane = ground.a_plane.map(|plane| {
            let mut kept = self.a_plane.take().unwrap_or_default();
            plane.keep(&mut kept);
            kept
        });
    }

    /// How a frame drawing `inputs` and `ground` can reuse this copy, if it
    /// can: the camera only moved, at a whole zoom
    /// ([`GroundShift::for_cameras`]), and everything drawn on the pixels the
    /// copy still shows is what it was.
    fn shift_for(&self, inputs: &TerrainInputs, ground: GroundFrame<'_>) -> Option<GroundShift> {
        if inputs.camera_group != self.camera_group
            || inputs.smooth_light != self.smooth_light
            || inputs.tactical != self.tactical
            || inputs.atlases != self.atlases
            || inputs.twin_art != self.twin_art
            || !fits(&self.textures[0], &inputs.targets[0])
            || !fits(&self.textures[1], &inputs.targets[1])
        {
            return None;
        }
        let shift = GroundShift::for_cameras(inputs.tactical, &self.camera, &inputs.camera)?;
        let camera = inputs.camera.camera_pos;
        let area = shift.world_area(camera, inputs.camera.subpixel_offset);
        // A plane rounded apart from the camera addresses one pixel over at
        // the view's edge, so neither end may be.
        let tracks = |origin: [i32; 2], camera: [f32; 2]| origin.map(|v| v as f32) == camera;
        let plane_same = match (&self.a_plane, ground.a_plane) {
            (Some(kept), Some(plane)) => {
                tracks(kept.origin(), self.camera.camera_pos)
                    && tracks(plane.world_origin(), camera)
                    && plane.shows_kept(kept, area)
            }
            (None, None) => true,
            _ => false,
        };
        (plane_same
            && same_quads_over(area, &self.terrain, ground.terrain)
            && same_quads_over(area, &self.smudge, ground.smudge))
        .then_some(shift)
    }
}

#[derive(Default)]
pub struct TerrainPicture {
    /// The inputs of the last frame's layer.
    drawn: Option<TerrainInputs>,
    /// The draws of that layer; they describe it only while `drawn` is set.
    drawn_draws: DrawnDraws,
    /// Separate whole-layer textures only when fogged objects or cell
    /// bodies were added after the ground. A valid plain layer uses ground.
    kept: Option<[wgpu::Texture; 2]>,
    /// Whether `kept` holds the layer `drawn` describes.
    valid: bool,
    ground: Option<KeptGround>,
    depth_shift: Option<DepthShift>,
    /// Frames since `ground` was last copied.
    frames_since_keep: u32,
}

impl TerrainPicture {
    /// Drop cached terrain textures and atlas bind groups when leaving or
    /// replacing a match, while keeping the compiled depth-shift pipeline.
    pub fn clear(&mut self) {
        self.drawn = None;
        self.drawn_draws = DrawnDraws::default();
        self.kept = None;
        self.valid = false;
        self.ground = None;
        self.frames_since_keep = 0;
    }

    /// How this frame gets its layer. The WebGL fallback and a target that
    /// cannot be copied always draw it.
    pub fn step(
        &mut self,
        device: &wgpu::Device,
        inputs: TerrainInputs,
        draws: TerrainDraws<'_>,
        ground: GroundFrame<'_>,
    ) -> TerrainStep {
        let copyable = !crate::render::gpu::webgl_fallback(device)
            && inputs
                .targets
                .iter()
                .all(|target| target.usage().contains(COPIES));
        if !copyable {
            self.valid = false;
            self.drawn = None;
            return TerrainStep::Draw {
                keep_ground: false,
                keep_whole: false,
            };
        }
        if self.drawn.as_ref() == Some(&inputs) && self.drawn_draws.matches(draws) {
            return if self.valid {
                TerrainStep::Restore
            } else {
                TerrainStep::Draw {
                    keep_ground: true,
                    keep_whole: true,
                }
            };
        }
        self.valid = false;
        self.frames_since_keep = self.frames_since_keep.saturating_add(1);
        let shift = self
            .ground
            .as_ref()
            .and_then(|kept| kept.shift_for(&inputs, ground));
        self.drawn = Some(inputs);
        self.drawn_draws.record(draws);
        match shift {
            Some(shift) => TerrainStep::Shift(shift),
            None => TerrainStep::Draw {
                keep_ground: self.frames_since_keep >= GROUND_KEEP_INTERVAL,
                keep_whole: false,
            },
        }
    }

    /// Copy the ground just drawn out of its targets. No pass may be open.
    pub fn keep_ground(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        ground: GroundFrame<'_>,
    ) {
        let inputs = self
            .drawn
            .as_ref()
            .expect("the ground to keep was just stepped");
        let targets = &inputs.targets;
        let shifter = self
            .depth_shift
            .get_or_insert_with(|| DepthShift::new(device, targets[1].format()));
        let mut kept = self
            .ground
            .take()
            .filter(|kept| {
                fits(&kept.textures[0], &targets[0]) && fits(&kept.textures[1], &targets[1])
            })
            .unwrap_or_else(|| {
                let textures = [
                    kept_texture(device, "Kept ground colour", &targets[0], COPIES),
                    kept_texture(
                        device,
                        "Kept ground depth",
                        &targets[1],
                        COPIES | wgpu::TextureUsages::TEXTURE_BINDING,
                    ),
                ];
                let depth_binding = shifter.bind(device, &textures[1]);
                KeptGround {
                    textures,
                    depth_binding,
                    camera: inputs.camera,
                    camera_group: inputs.camera_group.clone(),
                    tactical: inputs.tactical,
                    atlases: inputs.atlases.clone(),
                    twin_art: inputs.twin_art,
                    smooth_light: inputs.smooth_light,
                    terrain: Vec::new(),
                    smudge: Vec::new(),
                    a_plane: None,
                }
            });
        for (target, kept) in targets.iter().zip(&kept.textures) {
            encoder.copy_texture_to_texture(
                target.as_image_copy(),
                kept.as_image_copy(),
                target.size(),
            );
        }
        kept.record(inputs, ground);
        self.ground = Some(kept);
        self.frames_since_keep = 0;
    }

    /// Bring the kept ground into the cleared targets under the moved
    /// camera. No pass may be open.
    pub fn shift(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        shift: GroundShift,
    ) {
        let drawn = self.drawn.as_ref().expect("a shift has inputs");
        let kept = self.ground.as_ref().expect("a shift has a kept ground");
        let [x, y, width, height] = shift.overlap;
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: (x as i32 + shift.offset[0]) as u32,
                    y: (y as i32 + shift.offset[1]) as u32,
                    z: 0,
                },
                ..kept.textures[0].as_image_copy()
            },
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..drawn.targets[0].as_image_copy()
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.depth_shift
            .as_ref()
            .expect("a kept ground made its depth shift")
            .encode(
                queue,
                encoder,
                depth,
                &kept.depth_binding,
                shift.overlap,
                shift.offset,
                shift.rows,
            );
    }

    /// Copy the layer just drawn out of its targets. No pass may be open.
    pub fn keep(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        // A whole-layer keep follows keep_ground on the same frame. With
        // nothing between the two points the colour and depth already match.
        if self.frames_since_keep == 0
            && self.ground.is_some()
            && self.drawn_draws.cell_bodies.is_empty()
            && self.drawn_draws.fogged_runs.is_empty()
        {
            self.kept = None;
            self.valid = true;
            return;
        }
        let targets = &self
            .drawn
            .as_ref()
            .expect("the layer to keep was just stepped")
            .targets;
        if !self
            .kept
            .as_ref()
            .is_some_and(|kept| fits(&kept[0], &targets[0]) && fits(&kept[1], &targets[1]))
        {
            self.kept = Some(
                targets
                    .each_ref()
                    .map(|target| kept_texture(device, "Kept terrain layer", target, COPIES)),
            );
        }
        let kept = self.kept.as_ref().expect("kept textures were just ensured");
        for (target, kept) in targets.iter().zip(kept) {
            encoder.copy_texture_to_texture(
                target.as_image_copy(),
                kept.as_image_copy(),
                target.size(),
            );
        }
        self.valid = true;
    }

    /// Copy the kept layer into its targets. No pass may be open.
    pub fn restore(&self, encoder: &mut wgpu::CommandEncoder) {
        let targets = &self
            .drawn
            .as_ref()
            .expect("a kept layer has inputs")
            .targets;
        let kept = self
            .kept
            .as_ref()
            .or_else(|| self.ground.as_ref().map(|ground| &ground.textures))
            .expect("a kept layer has textures");
        for (target, kept) in targets.iter().zip(kept) {
            encoder.copy_texture_to_texture(
                kept.as_image_copy(),
                target.as_image_copy(),
                target.size(),
            );
        }
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::render::gpu::block_on;
    use bytemuck::Zeroable;

    const NO_GROUND: GroundFrame<'static> = GroundFrame {
        terrain: &[],
        smudge: &[],
        a_plane: None,
    };
    const NO_DRAWS: TerrainDraws<'static> = TerrainDraws {
        cell_bodies: &[],
        fogged_runs: &[],
    };
    const DRAW: TerrainStep = TerrainStep::Draw {
        keep_ground: false,
        keep_whole: false,
    };
    const DRAW_AND_KEEP: TerrainStep = TerrainStep::Draw {
        keep_ground: true,
        keep_whole: true,
    };

    #[test]
    fn a_camera_move_shows_the_kept_ground_and_exposes_strips() {
        let tactical = [10, 20, 100, 100];
        let shift = GroundShift::between(tactical, [10, -5], 1, 0).unwrap();
        assert_eq!(shift.overlap, [10, 25, 90, 95]);
        assert_eq!(shift.offset, [10, -5]);
        assert_eq!(shift.strips, [[100, 20, 10, 100], [10, 20, 90, 5]]);
        assert_eq!(
            shift.world_area([1000.0, 500.0], [0.0, 0.0]),
            [1010, 525, 1100, 620]
        );

        let shift = GroundShift::between(tactical, [-3, 7], 1, 0).unwrap();
        assert_eq!(shift.overlap, [13, 20, 97, 93]);
        assert_eq!(shift.strips, [[10, 20, 3, 100], [13, 113, 97, 7]]);

        let unmoved = GroundShift::between(tactical, [0, 0], 1, 0).unwrap();
        assert_eq!(unmoved.overlap, tactical);
        assert_eq!(unmoved.strips.map(|strip| strip[2] * strip[3]), [0, 0]);

        // Exactly a quarter exposed still reuses it; more draws it in full.
        assert!(GroundShift::between(tactical, [25, 0], 1, 0).is_some());
        assert!(GroundShift::between(tactical, [26, 0], 1, 0).is_none());
        assert!(GroundShift::between(tactical, [0, -100], 1, 0).is_none());
    }

    #[test]
    fn a_whole_zoom_moves_the_ground_by_the_camera_move_times_the_zoom() {
        // At 300% a world pixel is a 3x3 block; the battlefield starting a
        // pixel into the target cuts the blocks at its edge.
        let camera = |camera_pos, zoom| CameraUniform {
            camera_pos,
            zoom,
            ..CameraUniform::zeroed()
        };
        let tactical = [1, 0, 100, 60];
        let shift = GroundShift::for_cameras(
            tactical,
            &camera([100.0, 200.0], 3.0),
            &camera([102.0, 199.0], 3.0),
        )
        .expect("a scroll at a whole zoom reuses the ground");
        assert_eq!(shift.offset, [6, -3]);
        assert_eq!(shift.overlap, [1, 3, 94, 57]);
        assert_eq!(shift.strips, [[95, 0, 6, 60], [1, 0, 94, 3]]);
        // Target pixel 1 shows world column 102 + 1 / 3, and pixel 94, the
        // overlap's last, 102 + 94 / 3.
        assert_eq!(
            shift.world_area([102.0, 199.0], [0.0, 0.0]),
            [102, 200, 134, 219]
        );
        // At 150% the blocks' edges move by half pixels: drawn in full.
        assert!(
            GroundShift::for_cameras(
                tactical,
                &camera([100.0, 200.0], 1.5),
                &camera([102.0, 199.0], 1.5),
            )
            .is_none()
        );

        // Sub-world-pixel panning at whole zoom shifts by exact target pixels.
        let camera_sub = |camera_pos, zoom, subpixel_offset| CameraUniform {
            camera_pos,
            zoom,
            subpixel_offset,
            ..CameraUniform::zeroed()
        };
        let sub_shift = GroundShift::for_cameras(
            [0, 0, 100, 60],
            &camera_sub([300.0, 200.0], 4.0, [0.0, 0.0]),
            &camera_sub([300.0, 200.0], 4.0, [-1.0, 2.0]),
        )
        .expect("whole-target-pixel subpixel shift reuses kept ground");
        assert_eq!(sub_shift.offset, [1, -2]);
        assert_eq!(sub_shift.overlap, [0, 2, 99, 58]);
        // Pixel 0 with sub_x = -1 -> (0 - (-1)).div_euclid(4) + 300 = 300;
        // pixel 98 -> (98 - (-1)).div_euclid(4) + 300 = 324 -> exclusive 325.
        // Pixel 2 with sub_y = 2 -> (2 - 2).div_euclid(4) + 200 = 200;
        // pixel 59 -> (59 - 2).div_euclid(4) + 200 = 214 -> exclusive 215.
        assert_eq!(
            sub_shift.world_area([300.0, 200.0], [-1.0, 2.0]),
            [300, 200, 325, 215]
        );

        // Crossing 300.49 -> 300.51 at zoom 4.0 changes camera_pos +1 and
        // subpixel_offset -2 -> +2, producing zero target-pixel jump.
        let crossing = GroundShift::for_cameras(
            [0, 0, 100, 60],
            &camera_sub([300.0, 200.0], 4.0, [-2.0, 0.0]),
            &camera_sub([301.0, 200.0], 4.0, [2.0, 0.0]),
        )
        .expect("half-world crossing at zoom 4.0 is zero shift");
        assert_eq!(crossing.offset, [0, 0]);
        assert_eq!(crossing.overlap, [0, 0, 100, 60]);
        // Non-integer subpixel offsets are rejected safely.
        assert!(
            GroundShift::for_cameras(
                [0, 0, 100, 60],
                &camera_sub([300.0, 200.0], 4.0, [0.0, 0.0]),
                &camera_sub([300.0, 200.0], 4.0, [0.5, 0.0]),
            )
            .is_none()
        );
    }

    #[test]
    fn ground_quads_compare_over_the_kept_area_alone() {
        let quad = |x, y, tint| SpriteInstance {
            position: [x, y],
            size: [60.0, 30.0],
            tint: [tint; 3],
            ..Default::default()
        };
        let area = [100, 100, 200, 200];
        let (on, off) = (quad(90.0, 90.0, 1.0), quad(300.0, 90.0, 1.0));
        let same =
            |kept: &[SpriteInstance], now: &[SpriteInstance]| same_quads_over(area, kept, now);
        assert!(same(&[off, on], &[on]));
        assert!(!same(&[on], &[quad(90.0, 90.0, 0.5)]));
        assert!(!same(&[on], &[]));
        // The same two quads over the area in the other order draw otherwise.
        let other = quad(120.0, 120.0, 1.0);
        assert!(!same(&[on, other], &[other, on]));
        // Edges snap to the nearest pixel: one ending at 100.4 ends at 100,
        // short of the area, and one ending at 100.5 covers its first column.
        let ends_at = |x: f32| quad(x - 60.0, 120.0, 1.0);
        assert!(same(&[ends_at(100.4)], &[]));
        assert!(!same(&[ends_at(100.5)], &[]));
    }

    #[test]
    #[ignore = "requires a wgpu adapter; executes the production ground shift"]
    fn a_moved_camera_brings_back_the_ground_with_its_depth_moved() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("explicit terrain picture GPU test requires adapter");
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        const SIDE: u32 = 16;
        let color = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: None,
            size: wgpu::Extent3d {
                width: SIDE,
                height: SIDE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | COPIES,
            view_formats: &[],
        });
        let color_view = color.create_view(&Default::default());
        let (depth, depth_view) =
            crate::render::scaled_copy::create_depth_target(&device, "Test", (SIDE, SIDE));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[],
        });
        let inputs = |camera_pos, native_z_pan| TerrainInputs {
            streams: [0; 4],
            camera: CameraUniform {
                camera_pos,
                zoom: 1.0,
                native_z_pan,
                ..CameraUniform::zeroed()
            },
            camera_group: group.clone(),
            a_plane: 0,
            smooth_light: 0,
            tactical: [0, 0, SIDE, SIDE],
            fogged_sources: Vec::new(),
            atlases: [None, None, None, None],
            twin_art: [0; 2],
            targets: [color.clone(), depth.clone()],
        };
        let clear_depth = |encoder: &mut wgpu::CommandEncoder, z: f32| {
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(z),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            }));
        };

        // Each colour pixel holds its own coordinates.
        let pixels: Vec<u8> = (0..SIDE as u8)
            .flat_map(|y| (0..SIDE as u8).flat_map(move |x| [x, y, 0, 255]))
            .collect();
        queue.write_texture(
            color.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIDE * 4),
                rows_per_image: None,
            },
            color.size(),
        );
        // Keep a ground of one Z, shift its left half over an empty target
        // with the production pass, and keep that: Z on the left, empty on
        // the right.
        let stored = |z: i32| z as f32 / 65535.0;
        let mut picture = TerrainPicture::default();
        assert!(picture.step(&device, inputs([100.0, 200.0], 0.0), NO_DRAWS, NO_GROUND) == DRAW);
        assert!(
            picture.step(&device, inputs([100.0, 200.0], 0.0), NO_DRAWS, NO_GROUND)
                == DRAW_AND_KEEP
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        clear_depth(&mut encoder, stored(32773));
        picture.keep_ground(&device, &mut encoder, NO_GROUND);
        clear_depth(&mut encoder, 1.0);
        picture.shift(
            &queue,
            &mut encoder,
            &depth_view,
            GroundShift {
                overlap: [0, 0, SIDE / 2, SIDE],
                offset: [0, 0],
                rows: 0,
                strips: [[0; 4]; 2],
                zoom: 1,
            },
        );
        picture.keep_ground(&device, &mut encoder, NO_GROUND);
        let _ = queue.submit([encoder.finish()]);

        // The Z seed panned with the row the view moved down, so the kept
        // depth stays (`native_z::ZSeed`).
        let step = picture.step(&device, inputs([102.0, 201.0], 1.0), NO_DRAWS, NO_GROUND);
        let TerrainStep::Shift(shift) = step else {
            panic!("a small move of an unchanged ground reuses it");
        };
        assert_eq!(shift.overlap, [0, 0, SIDE - 2, SIDE - 1]);
        assert_eq!(
            shift.strips,
            [[SIDE - 2, 0, 2, SIDE], [0, SIDE - 1, SIDE - 2, 1]]
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        picture.shift(&queue, &mut encoder, &depth_view, shift);

        let readback = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 256 * u64::from(SIDE),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        };
        let (color_read, depth_read) = (readback("Colour"), readback("Depth"));
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(256),
            rows_per_image: None,
        };
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &color_read,
                layout,
            },
            color.size(),
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                aspect: wgpu::TextureAspect::DepthOnly,
                ..depth.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &depth_read,
                layout,
            },
            color.size(),
        );
        let _ = queue.submit([encoder.finish()]);
        for buffer in [&color_read, &depth_read] {
            buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        }
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let colors = color_read.slice(..).get_mapped_range().unwrap();
        let depths = depth_read.slice(..).get_mapped_range().unwrap();
        let at = |x: usize, y: usize| {
            let offset = y * 256 + x * 4;
            let word: [u8; 4] = depths[offset..offset + 4].try_into().unwrap();
            (
                colors[offset..offset + 4].to_vec(),
                (f32::from_ne_bytes(word) * 65535.0).round() as i32,
            )
        };
        // Target (5, 0) shows kept (7, 1), the left half's last column, at
        // the Z it had.
        assert_eq!(at(5, 0), (vec![7, 1, 0, 255], 32773));
        // Target (6, 0) shows kept (8, 1): nothing wrote its depth.
        assert_eq!(at(6, 0), (vec![8, 1, 0, 255], 65535));
        // The strips stay as the clear left them.
        assert_eq!(at(SIDE as usize - 1, 0), (vec![0, 0, 0, 255], 65535));
        assert_eq!(at(0, SIDE as usize - 1), (vec![0, 0, 0, 255], 65535));
    }

    #[test]
    #[ignore = "requires a wgpu adapter; executes the production terrain copies"]
    fn the_second_equal_frame_keeps_the_layer_and_the_third_restores_it() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("explicit terrain picture GPU test requires adapter");
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        let color = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: None,
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | COPIES,
            view_formats: &[],
        });
        let (depth, depth_view) =
            crate::render::scaled_copy::create_depth_target(&device, "Test", (4, 4));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[],
        });
        let inputs = |stream| TerrainInputs {
            streams: [stream, 0, 0, 0],
            camera: CameraUniform::zeroed(),
            camera_group: group.clone(),
            a_plane: 0,
            smooth_light: 0,
            tactical: [0, 0, 4, 4],
            fogged_sources: Vec::new(),
            atlases: [None, None, None, None],
            twin_art: [0; 2],
            targets: [color.clone(), depth.clone()],
        };
        let color_view = color.create_view(&Default::default());
        let clear = |encoder: &mut wgpu::CommandEncoder, g: f64, z: f32| {
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g,
                            b: 0.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(z),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            }));
        };

        let mut picture = TerrainPicture::default();
        assert!(picture.step(&device, inputs(1), NO_DRAWS, NO_GROUND) == DRAW);
        assert!(picture.step(&device, inputs(1), NO_DRAWS, NO_GROUND) == DRAW_AND_KEEP);
        let mut encoder = device.create_command_encoder(&Default::default());
        clear(&mut encoder, 1.0, 0.25);
        // Preserve the standalone path, then use the ground saved in this
        // frame. The separate pair should be released.
        picture.keep(&device, &mut encoder);
        assert!(picture.kept.is_some());
        picture.keep_ground(&device, &mut encoder, NO_GROUND);
        picture.keep(&device, &mut encoder);
        assert!(
            picture.kept.is_none(),
            "the ground already holds both planes"
        );
        clear(&mut encoder, 0.0, 0.75);
        assert!(picture.step(&device, inputs(1), NO_DRAWS, NO_GROUND) == TerrainStep::Restore);
        picture.restore(&mut encoder);

        let bytes = 256 * 4;
        let readback = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        };
        let (color_read, depth_read) = (readback("Colour"), readback("Depth"));
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(256),
            rows_per_image: None,
        };
        let size = color.size();
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &color_read,
                layout,
            },
            size,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                aspect: wgpu::TextureAspect::DepthOnly,
                ..depth.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &depth_read,
                layout,
            },
            size,
        );
        let _ = queue.submit([encoder.finish()]);
        for buffer in [&color_read, &depth_read] {
            buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        }
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_eq!(
            color_read.slice(..4).get_mapped_range().unwrap()[..],
            [0, 255, 0, 255]
        );
        assert_eq!(
            depth_read.slice(..4).get_mapped_range().unwrap()[..],
            0.25_f32.to_ne_bytes()
        );

        assert!(picture.step(&device, inputs(2), NO_DRAWS, NO_GROUND) == DRAW);
    }
}
