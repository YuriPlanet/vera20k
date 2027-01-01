//! The battlefield samples the ground actually drawn into the terrain depth
//! buffer. The minimap samples the same coverage fields in plan view. Neither
//! changes the game's depth buffer or the simulation.

use crate::render::batch::CameraUniform;
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

const SHADER: &str = concat!(
    include_str!("native_z.wgsl"),
    "\n",
    include_str!("radar_current.wgsl"),
    "\n",
    include_str!("radar_coverage.wgsl")
);

/// Two bytes of one Rgba16Uint component. The minimap shows the signal
/// even where a nearer terrace hides it on the battlefield.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CoverageSample {
    pub signal: u8,
    pub ground: u8,
}

/// One texel per cell holds coverage or elevation (i16) at its four corners.
/// Corners on different levels need not agree across a cliff.
#[derive(Clone, Copy)]
pub struct CoverageField<'a, T = CoverageSample> {
    pub origin: [u32; 2],
    pub width: u32,
    pub corners: &'a [[T; 4]],
    pub revision: u64,
}

impl CoverageField<'_> {
    fn window(self) -> [i32; 4] {
        let rows = self
            .corners
            .len()
            .checked_div(self.width as usize)
            .unwrap_or(0);
        [
            self.origin[0] as i32,
            self.origin[1] as i32,
            self.width as i32,
            rows as i32,
        ]
    }
}

/// What a contact is known to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ContactIcon {
    Unknown = 0,
    Infantry = 1,
    Vehicle = 2,
    Aircraft = 3,
    Ship = 4,
    Building = 5,
}

/// One contact as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ContactInstance {
    /// Where on the map it shows, in cells and levels of height.
    pub at: [f32; 3],
    pub icon: u32,
    /// Linear house colour and how much of the contact shows.
    pub color: [f32; 4],
    /// Seconds since acquisition.
    pub age: f32,
    /// How strongly the pointer lights it up, 0..1.
    pub hover: f32,
    /// Brief highlight on the latest sweep return, independent of acquisition.
    pub echo: f32,
}

/// Independent beam slots on one array. Keep in sync with View in the shader.
pub const MAX_AIR_TRACKS: usize = 3;

/// A selected array's displayed antenna and current air report, in cells on all axes.
#[derive(Clone, Copy, Debug)]
pub struct AirBeam {
    pub origin: [f32; 3],
    pub contact: [f32; 3],
    pub strength: f32,
}

/// Map-space origin and scan phase of the selected receiver. The station
/// texture owns the limits of both the sector and its terrain shadows.
#[derive(Clone, Copy, Debug)]
pub struct SelectedRadar {
    pub air_beams: [Option<AirBeam>; MAX_AIR_TRACKS],
    /// Suppress both coverage sheets, including while searching for a plane.
    pub air_only: bool,
    pub center: [f32; 2],
    /// Direction of the last scan, used for the minimap return.
    pub axis: [f32; 2],
    /// Direction of the displayed panel and the interpolated ground mask.
    pub ground_axis: [f32; 2],
    /// Zero for omnidirectional stations.
    pub half_angle: f32,
    pub sweep_radius: f32,
    /// Decorative pulse cycles. The whole part drives the array's slower ground effects.
    pub pulse_phase: f32,
}

impl SelectedRadar {
    fn has_air_beams(&self) -> bool {
        self.air_beams.iter().any(Option::is_some)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CoverageMoment {
    pub selection: Option<SelectedRadar>,
    /// Front, tail, top, bottom, left and right in projected fog coordinates.
    pub satellite: Option<[f32; 6]>,
    /// Combined coverage on the field, independent of the selected beam.
    pub network_strength: f32,
    /// The mobile network keeps its own quiet or pinned display between selections.
    pub mobile_network: bool,
    /// Opacity of the current network in a transition from the previous one.
    pub change: f32,
    pub focus_strength: f32,
    pub focus_idle: f32,
}

/// Where a picture shows the map, in the pixels of its target.
#[derive(Clone, Copy, Debug)]
pub struct CoverageView {
    pub target_size: [f32; 2],
    /// Where the corner of cell (0, 0) shows, at height 0.
    pub origin: [f32; 2],
    /// How far right a step of x - y goes, and how far down one of x + y.
    pub cell: [f32; 2],
    /// How far up a level of height goes, 0 on the minimap.
    pub level: f32,
    /// The size of an interface pixel.
    pub ui_scale: f32,
    /// A contact icon's radius.
    pub icon_radius: f32,
    /// World row represented by the middle depth value. Unused in plan view.
    pub z_origin: i32,
}

impl CoverageView {
    /// The battlefield as `camera` shows it.
    pub fn battlefield(camera: &CameraUniform, ui_scale: f32, icon_radius: f32) -> Self {
        let zoom = camera.zoom;
        let origin = [0.0, 15.0];
        Self {
            target_size: camera.screen_size,
            origin: [0, 1].map(|axis| {
                (origin[axis] - camera.camera_pos[axis]) * zoom + camera.subpixel_offset[axis]
            }),
            cell: [30.0 * zoom, 15.0 * zoom],
            level: 15.0 * zoom,
            ui_scale,
            icon_radius,
            z_origin: (camera.camera_pos[1] + camera.native_z_origin_y).round_ties_even() as i32
                - camera.native_z_pan as i32,
        }
    }
}

/// A point of the map, in cells and leptons of height, in world pixels.
pub fn world_point([x, y]: [f32; 2], height: f32) -> [f32; 2] {
    [
        (x - y) * 30.0,
        (x + y) * 15.0 + 15.0 - height * (15.0 / GROUND_LEVEL_HEIGHT_LEPTONS as f32),
    ]
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct BeamUniform {
    origin: [f32; 4],
    contact: [f32; 4],
}

/// `View` in the shader.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ViewUniform {
    target_size: [f32; 2],
    origin: [f32; 2],
    cell: [f32; 2],
    level: f32,
    ui_scale: f32,
    icon_radius: f32,
    change: f32,
    focus_strength: f32,
    focus_idle: f32,
    z_origin: i32,
    pulse_phase: f32,
    satellite_limits: [f32; 2],
    windows: [[i32; 4]; 3],
    panel: [f32; 4],
    aperture: [f32; 4],
    satellite: [f32; 4],
    beams: [BeamUniform; MAX_AIR_TRACKS],
}
const _: () = assert!(std::mem::size_of::<ViewUniform>() == 256);

/// Each view has its own camera and surface projection.
struct Look {
    sheet: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bindings: wgpu::BindGroup,
}

impl Look {
    fn write(
        &self,
        queue: &wgpu::Queue,
        view: CoverageView,
        moment: CoverageMoment,
        windows: [[i32; 4]; 3],
    ) {
        let [front, tail, top, bottom, left, right] = moment.satellite.unwrap_or_default();
        let beams = moment.selection.map(|s| s.air_beams).unwrap_or_default();
        // Multiple beams overlap near the face. Keep the whole fan subdued.
        let gain = match beams.iter().flatten().count() {
            0 | 1 => 1.,
            2 => 0.9,
            _ => 0.8,
        };
        let row = ViewUniform {
            beams: beams.map(|beam| {
                beam.map_or(BeamUniform::default(), |b| {
                    let [x, y, z] = b.origin;
                    let [tx, ty, tz] = b.contact;
                    BeamUniform {
                        origin: [x, y, z, b.strength * gain],
                        contact: [tx, ty, tz, 256. / GROUND_LEVEL_HEIGHT_LEPTONS as f32],
                    }
                })
            }),
            target_size: view.target_size,
            origin: view.origin,
            cell: view.cell,
            level: view.level,
            ui_scale: view.ui_scale,
            icon_radius: view.icon_radius,
            change: moment.change,
            focus_strength: moment.focus_strength,
            focus_idle: moment.focus_idle,
            z_origin: view.z_origin,
            pulse_phase: moment.selection.map_or(-1., |s| s.pulse_phase),
            satellite_limits: [left, right],
            windows,
            satellite: [front, tail, top, bottom],
            panel: moment.selection.map_or([0.; 4], |b| {
                let [x, y] = if view.level == 0. {
                    b.axis
                } else {
                    b.ground_axis
                };
                [b.center[0], b.center[1], x, y]
            }),
            aperture: [
                moment.selection.map_or(0., |b| b.half_angle),
                moment.network_strength,
                moment.selection.map_or(0., |s| s.sweep_radius),
                if moment.mobile_network { 1. } else { 0. },
            ],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&row));
    }
}

/// A moving building preview changes only the selected station's mask.
/// The network and terrain textures stay resident across those changes.
struct FieldTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    revision: Option<u64>,
}

impl FieldTexture {
    fn new(device: &wgpu::Device, width: u32, height: u32, format: wgpu::TextureFormat) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Radar coverage by cell"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        Self {
            texture,
            view,
            revision: None,
        }
    }

    /// Whether the texture binding changed.
    fn update<T: bytemuck::Pod>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        field: CoverageField<'_, T>,
    ) -> bool {
        if self.revision == Some(field.revision) {
            return false;
        }
        if field.corners.is_empty() {
            self.revision = Some(field.revision);
            return false;
        }
        let width = field.width;
        let height = field.corners.len() as u32 / width;
        let grow = self.texture.width() < width || self.texture.height() < height;
        if grow {
            *self = Self::new(
                device,
                width.next_power_of_two(),
                height.next_power_of_two(),
                self.texture.format(),
            );
        }
        queue.write_texture(
            self.texture.as_image_copy(),
            bytemuck::cast_slice(field.corners),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(std::mem::size_of::<[T; 4]>() as u32 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.revision = Some(field.revision);
        grow
    }
}

struct Resources {
    battlefield: Look,
    minimap: Look,
    fields: [FieldTexture; 3],
    heights: FieldTexture,
    fields_layout: wgpu::BindGroupLayout,
    fields_binding: Option<wgpu::BindGroup>,
    depth_layout: wgpu::BindGroupLayout,
    depth: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    glyph_pipeline: wgpu::RenderPipeline,
    beam_pipeline: wgpu::RenderPipeline,
    contacts: Option<wgpu::Buffer>,
}

impl Resources {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Radar coverage view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let fields_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Radar coverage fields"),
            entries: &[0, 1, 2, 3].map(|i| {
                let kind = if i == 3 {
                    wgpu::TextureSampleType::Sint
                } else {
                    wgpu::TextureSampleType::Uint
                };
                texture(i, kind)
            }),
        });
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Radar terrain depth"),
            entries: &[texture(0, wgpu::TextureSampleType::Depth)],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Radar coverage"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |vertex,
                        fragment,
                        layouts: &[Option<&wgpu::BindGroupLayout>],
                        buffers: &[Option<wgpu::VertexBufferLayout>],
                        depth_compare: Option<wgpu::CompareFunction>| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Radar coverage pipeline layout"),
                bind_group_layouts: layouts,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: depth_compare.map(|compare| wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let view = |sidebar: bool| {
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Radar coverage camera"),
                size: std::mem::size_of::<ViewUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let groups = [Some(&layout), Some(&fields_layout), Some(&depth_layout)];
            Look {
                sheet: if sidebar {
                    pipeline(
                        "vs_surface",
                        "fs_minimap",
                        &groups[..2],
                        &[],
                        Some(wgpu::CompareFunction::Always),
                    )
                } else {
                    pipeline("vs_surface", "fs_ground", &groups, &[], None)
                },
                bindings: device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Radar coverage camera"),
                    layout: &layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    }],
                }),
                uniform,
            }
        };
        Self {
            battlefield: view(false),
            minimap: view(true),
            fields: std::array::from_fn(|_| {
                FieldTexture::new(device, 1, 1, wgpu::TextureFormat::Rgba16Uint)
            }),
            heights: FieldTexture::new(device, 1, 1, wgpu::TextureFormat::Rgba16Sint),
            fields_layout: fields_layout.clone(),
            fields_binding: None,
            depth_layout,
            depth: None,
            beam_pipeline: pipeline(
                "vs_air_beam",
                "fs_air_beam",
                &[Some(&layout)],
                &[],
                Some(wgpu::CompareFunction::LessEqual),
            ),
            // Both views already have a depth attachment when drawing contacts.
            // Share the same non-writing pipeline and the same instance buffer.
            glyph_pipeline: pipeline(
                "vs_contact",
                "fs_contact",
                &[Some(&layout), Some(&fields_layout)],
                &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ContactInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x3, 1 => Uint32, 2 => Float32x4, 3 => Float32x3
                    ],
                })],
                Some(wgpu::CompareFunction::Always),
            ),
            contacts: None,
        }
    }

    fn update_fields(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        fields: [CoverageField<'_>; 3],
        heights: CoverageField<'_, i16>,
    ) {
        for (texture, field) in self.fields.iter_mut().zip(fields) {
            if texture.update(device, queue, field) {
                self.fields_binding = None;
            }
        }
        // The network also follows the terrain before a station is selected.
        if fields.iter().any(|f| !f.corners.is_empty())
            && self.heights.update(device, queue, heights)
        {
            self.fields_binding = None;
        }
        self.fields_binding.get_or_insert_with(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Radar coverage masks"),
                layout: &self.fields_layout,
                entries: &[0, 1, 2, 3].map(|binding| {
                    let texture = self.fields.get(binding as usize).unwrap_or(&self.heights);
                    wgpu::BindGroupEntry {
                        binding,
                        resource: wgpu::BindingResource::TextureView(&texture.view),
                    }
                }),
            })
        });
    }

    fn update_contacts(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        contacts: &[ContactInstance],
    ) {
        if contacts.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(contacts);
        let needed = bytes.len() as u64;
        if self
            .contacts
            .as_ref()
            .is_none_or(|buffer| buffer.size() < needed)
        {
            self.contacts = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Radar contacts"),
                size: needed.next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.contacts {
            queue.write_buffer(buffer, 0, bytes);
        }
    }

    fn glyphs(&self, pass: &mut wgpu::RenderPass<'_>, view: &Look, count: u32) {
        if let Some(buffer) = self.contacts.as_ref().filter(|_| count > 0)
            && let Some(fields) = &self.fields_binding
        {
            pass.set_pipeline(&self.glyph_pipeline);
            pass.set_bind_group(0, &view.bindings, &[]);
            pass.set_bind_group(1, fields, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..6, 0..count);
        }
    }
}

/// Resources are created only in a match displaying coverage.
pub struct RadarCoverageRenderer {
    format: wgpu::TextureFormat,
    gpu: Option<Box<Resources>>,
    moment: Option<CoverageMoment>,
    windows: [[i32; 4]; 3],
    count: u32,
}

impl RadarCoverageRenderer {
    pub fn new(format: wgpu::TextureFormat) -> Self {
        Self {
            format,
            gpu: None,
            moment: None,
            windows: [[0; 4]; 3],
            count: 0,
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "per-frame texture and contact uploads"
    )]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: CoverageView,
        moment: CoverageMoment,
        fields: [CoverageField<'_>; 3],
        heights: CoverageField<'_, i16>,
        contacts: &[ContactInstance],
    ) {
        self.count = contacts.len() as u32;
        // A dedicated air view has no field to project on either surface.
        // Keep the uniform live even if the aircraft is directly visible
        // and there are no contact glyphs or ground sheets to draw.
        self.windows = if moment.selection.is_some_and(|s| s.air_only) {
            [[0; 4]; 3]
        } else {
            fields.map(CoverageField::window)
        };
        self.moment = Some(moment);
        if !self.has_minimap_sheet()
            && !self.has_contacts()
            && !moment.selection.is_some_and(|s| s.has_air_beams())
        {
            return;
        }
        let gpu = self
            .gpu
            .get_or_insert_with(|| Box::new(Resources::new(device, self.format)));
        gpu.update_fields(device, queue, fields, heights);
        gpu.update_contacts(device, queue, contacts);
        gpu.battlefield.write(queue, view, moment, self.windows);
    }

    pub fn prepare_minimap(&self, queue: &wgpu::Queue, view: CoverageView) {
        if let (Some(gpu), Some(moment)) = (&self.gpu, self.moment) {
            gpu.minimap.write(queue, view, moment, self.windows);
        }
    }

    pub fn clear(&mut self) {
        self.count = 0;
        self.moment = None;
        self.windows = [[0; 4]; 3];
        if let Some(gpu) = &mut self.gpu {
            for field in &mut gpu.fields {
                field.revision = None;
            }
            gpu.heights.revision = None;
            gpu.depth = None;
        }
    }

    pub fn has_ground_sheet(&self) -> bool {
        self.windows.iter().any(|window| window[2] > 0)
    }

    pub fn has_minimap_sheet(&self) -> bool {
        self.has_ground_sheet() || self.moment.is_some_and(|moment| moment.satellite.is_some())
    }

    pub fn has_contacts(&self) -> bool {
        self.count > 0
    }

    /// Read only the completed ground Z. Keep the coverage out of the cached
    /// terrain picture and leave world sprites and structures to draw over it.
    pub fn draw_sheet(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        area: [u32; 4],
    ) {
        let Some(gpu) = &mut self.gpu else { return };
        let Some(fields) = &gpu.fields_binding else {
            return;
        };
        if gpu.depth.as_ref().is_none_or(|(old, _)| old != depth) {
            gpu.depth = Some((
                depth.clone(),
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Terrain depth for radar"),
                    layout: &gpu.depth_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(depth),
                    }],
                }),
            ));
        }
        let mut pass = surface(encoder, target, area);
        pass.set_pipeline(&gpu.battlefield.sheet);
        pass.set_bind_group(0, &gpu.battlefield.bindings, &[]);
        pass.set_bind_group(1, fields, &[]);
        pass.set_bind_group(2, &gpu.depth.as_ref().unwrap().1, &[]);
        pass.draw(0..3, 0..1);
    }

    pub fn draw_air_beams(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(gpu) = &self.gpu
            && self
                .moment
                .and_then(|m| m.selection)
                .is_some_and(|s| s.has_air_beams())
        {
            pass.set_pipeline(&gpu.beam_pipeline);
            pass.set_bind_group(0, &gpu.battlefield.bindings, &[]);
            pass.draw(0..6, 0..MAX_AIR_TRACKS as u32);
        }
    }

    pub fn draw_contacts(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(gpu) = &self.gpu {
            gpu.glyphs(pass, &gpu.battlefield, self.count);
        }
    }

    pub fn draw_minimap(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(gpu) = &self.gpu else { return };
        if self.has_minimap_sheet()
            && let Some(fields) = &gpu.fields_binding
        {
            pass.set_pipeline(&gpu.minimap.sheet);
            pass.set_bind_group(0, &gpu.minimap.bindings, &[]);
            pass.set_bind_group(1, fields, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.glyphs(pass, &gpu.minimap, self.count);
    }
}

fn surface<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    [x, y, width, height]: [u32; 4],
) -> wgpu::RenderPass<'a> {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Radar coverage"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_scissor_rect(x, y, width, height);
    pass
}

#[cfg(all(test, tests_render_a_r))]
#[path = "radar_coverage_tests.rs"]
mod tests;
