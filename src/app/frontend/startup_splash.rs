// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Retail process-start splash composition and presentation.
//!
//! This is intentionally separate from `app::loading`: the native GLS splash is
//! process initialization chrome, not selected-scenario loading presentation.
//! Any window other than the two sizes gamemd's shell runs at shows it fitted
//! like the menus, so it lines up with the menu that follows it.
//!
//! It also carries VERA20K's own legal notice, which gamemd's splash lacks; see
//! [`legal_notice`].

use crate::util::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::assets::asset_manager::AssetManager;
use crate::assets::csf_file::CsfFile;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::hd_interface::{HdPage, Packed};
use crate::render::shell_surface_present::ShellSurfacePresenter;
use crate::render::shell_ui_style_assets::{
    ShellUiAssetLocator, ShellUiAssetPair, ShellUiAssetResolver, decode_ui_shp, mod_art_candidates,
    read_client_png,
};
use crate::ui::shell::geom::{RectPx, SHELL_BASE_H, SHELL_BASE_W};

use super::shell_layout::window_takes_fitted_shell;

/// One game's startup splash art: its palette, the shape drawn at exactly 640
/// pixels wide, and the shape drawn at every other width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SplashArt {
    palette: &'static str,
    small: &'static str,
    large: &'static str,
}

impl SplashArt {
    fn shape_for_width(self, client_width: u32) -> &'static str {
        if client_width == 640 {
            self.small
        } else {
            self.large
        }
    }
}

// Native YR 1.11 gamemd.exe, GZF 2026-10-15, VA 0x005312a0
// (source record D:\ra2mdpost\Init.CPP; called from Init_Game at 0x0052ba60):
// load GLSMD.PAL, then GLSSMD.SHP at exactly 640 pixels wide or GLSLMD.SHP at
// every other width. If the optional SHP is unavailable, native still draws
// its text, presents the surface, and arms the 5-second deadline. The palette
// gets the shared `raw << 2` conversion (`Palette::from_bytes`) and a
// ConvertClass, and CC_Draw_Shape SHAPE_NORMAL skips only index 0
// (`ShpFile::frame_to_rgba`).
const YR_SPLASH: SplashArt = SplashArt {
    palette: "GLSMD.PAL",
    small: "GLSSMD.SHP",
    large: "GLSLMD.SHP",
};

/// Default Red Alert 2 splash art: the unsuffixed originals in
/// `ra2.mix -> local.mix`, the same single-frame 640x480 and 800x600 shapes
/// with a matching palette, chosen by the same width rule.
const RA2_SPLASH: SplashArt = SplashArt {
    palette: "GLS.PAL",
    small: "GLSS.SHP",
    large: "GLSL.SHP",
};

const fn splash_art(yr_original_style: bool) -> SplashArt {
    if yr_original_style {
        YR_SPLASH
    } else {
        RA2_SPLASH
    }
}
/// How long the splash stays up at least: 6 s, the maintainer's choice.
const MINIMUM_VISIBLE_TIME: Duration = Duration::from_millis(6000);
const TEXT_TINT: [f32; 3] = [1.0, 1.0, 1.0];

const COPYRIGHT_KEY: &str = "TXT_COPYRIGHT";
const COPYRIGHT_FALLBACK: &str = "© 2000, 2001 ELECTRONIC ARTS INC. ALL RIGHTS RESERVED";
const BRAND_KEY: &str = "GUI:WWBrand";
const BRAND_FALLBACK: &str = "WESTWOOD STUDIOS\u{99} IS AN ELECTRONIC ARTS\u{99} BRAND";
const LOADING_KEY: &str = "GUI:LoadingEx";
const LOADING_FALLBACK: &str = "Loading...";

/// VERA20K's GPLv3 "Appropriate Legal Notices" (sections 0 and 5(d)): the
/// copyright, the right to share under the license, no warranty, and where to
/// read the license and get the source (a release build names its commit;
/// build.rs), in the language in use. Drawn bottom left. Because the program
/// shows them, modified versions must keep showing such a notice. The Bink
/// decoder and the sidebar's xBR scaler, ported from FFmpeg, are under the GPLv3
/// too, as section 3 of FFmpeg's LGPL 2.1 allows, so FFmpeg's copyright needs no
/// line of its own here.
fn legal_notice() -> [String; 3] {
    [
        crate::i18n::tr("VERA:LegalCopyright"),
        crate::i18n::tr("VERA:LegalShare"),
        crate::i18n::tr_fill("VERA:LegalSource", &[("source", &env!("VERA20K_SOURCE"))]),
    ]
}

/// The minimum on-screen hold, anchored at the first successful present.
///
/// Native anchors its timestamp *after* the blit and lets the rules/type
/// initialization that follows run inside that window, so the hold is
/// `max(work-after-present, MINIMUM_VISIBLE_TIME)` and never an added sleep.
/// Arming exactly once is what makes that true: the per-frame re-present would
/// otherwise push the deadline forward on every frame and hold the splash up
/// forever.
#[derive(Debug, Default)]
struct VisibleHold {
    deadline: Option<Instant>,
}

impl VisibleHold {
    fn mark_presented(&mut self, now: Instant) {
        if self.deadline.is_none() {
            self.deadline = Some(now + MINIMUM_VISIBLE_TIME);
        }
    }

    /// An unarmed hold is still active, so a first present that failed on a
    /// transient surface acquisition is retried instead of skipped.
    fn is_active(&self, now: Instant) -> bool {
        self.deadline.is_none_or(|deadline| now < deadline)
    }
}

pub struct StartupSplashPresentation {
    texture: BatchTexture,
    /// The text in composition pixels, drawn over the art at the current surface size.
    lines: Vec<SplashLine>,
    hold: VisibleHold,
}

/// One line of splash text with its top-left in composition pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SplashLine {
    text: String,
    x: i32,
    y: i32,
}

impl StartupSplashPresentation {
    pub fn build(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
        csf: Option<&CsfFile>,
        font: &BitFont,
        client_width: u32,
        client_height: u32,
        yr_original_style: bool,
    ) -> Result<Self> {
        anyhow::ensure!(
            client_width > 0 && client_height > 0,
            "startup splash requires a non-zero client size"
        );

        let ([width, height], _) = splash_placement(client_width, client_height);
        let rgba =
            compose_startup_splash(assets, width as usize, height as usize, yr_original_style)?;
        let lines = splash_lines(csf, font, width as i32, height as i32);
        let mut texture = batch.create_texture(gpu, &rgba, width, height);
        // VERA's HD art draws the splash too.
        let picture = Packed {
            name: "splash",
            size: [width, height],
            rgba: &rgba,
            origin: [0, 0],
        };
        let twin = HdPage::new("Startup splash", &texture.view, width, [picture]);
        batch.keep_hd_page(&mut texture, twin);
        Ok(Self {
            texture,
            lines,
            hold: VisibleHold::default(),
        })
    }

    /// The text's glyphs at the window's resolution: each line keeps its
    /// composition position, scaled with the art onto the window.
    fn text_instances(&self, font: &BitFont, placement: RectPx) -> Vec<SpriteInstance> {
        let scale = placement.w as f32 / self.texture.width as f32;
        let mut instances = Vec::new();
        for line in &self.lines {
            instances.extend(font.build_text(
                &line.text,
                placement.x as f32 + line.x as f32 * scale,
                placement.y as f32 + line.y as f32 * scale,
                scale,
                0.0,
                TEXT_TINT,
                [0.0, 0.0],
            ));
        }
        instances
    }

    pub fn mark_presented(&mut self, now: Instant) {
        self.hold.mark_presented(now);
    }

    /// Whether a present reached the screen and anchored the hold deadline.
    pub fn hold_armed(&self) -> bool {
        self.hold.deadline.is_some()
    }

    pub fn is_active(&self, now: Instant) -> bool {
        self.hold.is_active(now)
    }
}

/// Draw and present the splash, or with `None` the black frame the startup
/// logo starts from. Returns whether it reached the screen: a surface with no
/// frame to give this time leaves the hold unarmed for the next redraw.
/// `simulation_cpu` is for the performance panel
/// (`PerformanceOverlay::encode`).
pub fn render_and_present(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    presenter: &ShellSurfacePresenter,
    depth: &wgpu::TextureView,
    performance_overlay: &crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    font: &BitFont,
    splash: Option<&StartupSplashPresentation>,
    simulation_cpu: Duration,
) -> Result<bool> {
    let Some(output) = gpu
        .acquire_frame()
        .context("acquire startup splash surface")?
    else {
        return Ok(false);
    };
    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Retail Startup Splash"),
        });
    if splash.is_some() {
        batch.follow_hd_interface(gpu, true);
    }
    let draws = splash.map(|splash| {
        // The window can enter fullscreen while the startup logo is playing.
        // Fit both art and text to the surface this pass actually presents.
        let (_, placement) = splash_placement(gpu.config().width, gpu.config().height);
        let art = SpriteInstance {
            position: [placement.x as f32, placement.y as f32],
            size: [placement.w as f32, placement.h as f32],
            uv_size: [1.0, 1.0],
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..SpriteInstance::default()
        };
        [
            TexturedDraw {
                texture: &splash.texture,
                instances: vec![art],
            },
            TexturedDraw {
                texture: font.atlas(),
                instances: splash.text_instances(font, placement),
            },
        ]
    });
    let targets = (&presenter.source_render_view(), depth);
    let label = "Retail Startup Splash Composition";
    encode_sprite_pass(
        gpu,
        batch,
        &mut encoder,
        targets,
        label,
        draws.as_ref().map_or(&[], |d| d),
    );
    presenter.encode_present(&mut encoder, &output.texture);
    performance_overlay.encode(
        gpu,
        batch,
        &mut encoder,
        &output.texture,
        font,
        None,
        simulation_cpu,
    );
    // The splash presents outside the frame loop, so it uses the shared
    // frame-output filter too.
    gpu.encode_color_vision(&mut encoder, &output.texture);
    let _ = gpu.queue().submit(std::iter::once(encoder.finish()));
    output.present(gpu.queue());
    Ok(true)
}

// The compressed file limit alone does not bound the decoded image. This
// optional sprite is displayed at up to 176 pixels high.
#[cfg(any(target_os = "horizon", all(test, tests_app_leaf)))]
fn decode_progress_indicator(bytes: &[u8], device_limit: u32) -> Option<image::RgbaImage> {
    let mut reader = image::ImageReader::with_format(
        std::io::Cursor::new(bytes),
        image::ImageFormat::Png,
    );
    let mut limits = image::Limits::default();
    let side = device_limit.min(1024);
    limits.max_image_width = Some(side);
    limits.max_image_height = Some(side);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok().map(|image| image.into_rgba8())
}

#[cfg(any(target_os = "horizon", all(test, tests_app_leaf)))]
fn progress_bar_width(width: f32) -> f32 {
    let available = (width - 140.0).max(200.0).min(width);
    (width * 0.64).max(420.0).min(available).round()
}

#[cfg(any(target_os = "horizon", all(test, tests_app_leaf)))]
fn progress_icon_size(bar_width: f32, scale: f32, aspect: f32) -> [f32; 2] {
    let height = (88.0 * scale).min(bar_width / aspect);
    [(height * aspect).round().max(1.0), height.round().max(1.0)]
}

#[cfg(target_os = "horizon")]
const HORIZON_PROGRESS_WGSL: &str = r#"
struct Uniforms {
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Instance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) tint: vec3<f32>,
    @location(3) alpha: f32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec3<f32>,
    @location(2) alpha: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: Instance) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let uv = corners[vid];
    let px = inst.pos + uv * inst.size;
    let ndc = vec2<f32>(
        (px.x / u.screen_size.x) * 2.0 - 1.0,
        1.0 - (px.y / u.screen_size.y) * 2.0,
    );
    var out: VsOut;
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = uv;
    out.tint = inst.tint;
    out.alpha = inst.alpha;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let s = textureSample(tex, samp, in.uv);
    return vec4<f32>(s.rgb * in.tint, s.a * in.alpha);
}
"#;

#[cfg(target_os = "horizon")]
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ProgressQuad {
    pos: [f32; 2],
    size: [f32; 2],
    tint: [f32; 3],
    alpha: f32,
}

#[cfg(target_os = "horizon")]
struct ProgressTexture {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
}

/// Horizon-only cold-startup progress bar shown while shaders, MIX archives,
/// rules, and shell chrome load. Strictly gated to `target_os = "horizon"` so
/// desktop, Android, and WASM builds are unaffected.
///
/// Uses its own tiny 2D shader pipeline so the first frame appears immediately
/// after `GpuContext::new`, before `BatchRenderer`'s 20 match pipelines finish
/// compiling. If the player places an optional `progress_arrow.png` inside
/// their game directory, that sprite flies along the top edge of the bar.
#[cfg(target_os = "horizon")]
pub struct HorizonStartupProgress {
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pixel_texture: ProgressTexture,
    indicator: Option<(ProgressTexture, f32)>,
    text_engine: crate::render::text_engine::TextEngine,
    text_texture: Option<(u32, u32, ProgressTexture)>,
    label: String,
    started: Instant,
    displayed_progress: f32,
}

#[cfg(target_os = "horizon")]
impl HorizonStartupProgress {
    const OPTIONAL_INDICATOR_FILE: &'static str = "progress_arrow.png";
    const MAX_INDICATOR_BYTES: u64 = 2 * 1024 * 1024;

    pub fn new(
        gpu: &GpuContext,
        uses_noto: bool,
        game_dir: Option<&std::path::Path>,
    ) -> Self {
        use wgpu::util::DeviceExt as _;

        let device = gpu.device();
        let queue = gpu.queue();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Horizon Startup Progress Shader"),
            source: wgpu::ShaderSource::Wgsl(HORIZON_PROGRESS_WGSL.into()),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Horizon Startup Progress Uniform BGL"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(16),
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Horizon Startup Progress Texture BGL"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Horizon Startup Progress Pipeline Layout"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 8,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 16,
                shader_location: 2,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32,
                offset: 28,
                shader_location: 3,
            },
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Horizon Startup Progress Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ProgressQuad>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: gpu.surface_format(),
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: gpu.pipeline_cache(),
        });

        let screen = [gpu.config().width as f32, gpu.config().height as f32, 0.0, 0.0];
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Horizon Startup Progress Uniform"),
            contents: bytemuck::cast_slice(&screen),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Horizon Startup Progress Uniform BG"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Horizon Startup Progress Sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pixel_texture = Self::create_texture(
            device,
            queue,
            &texture_layout,
            &sampler,
            &[255, 255, 255, 255],
            1,
            1,
        );
        let indicator = game_dir.and_then(|dir| {
            Self::load_optional_indicator(device, queue, &texture_layout, &sampler, dir)
        });
        let mut text_engine = crate::render::text_engine::TextEngine::without_fnt(None);
        text_engine.set_noto(uses_noto);
        let label = crate::i18n::tr("VERA:StartupLoading");
        Self {
            pipeline,
            uniform_buffer,
            uniform_bind_group,
            texture_layout,
            sampler,
            pixel_texture,
            indicator,
            text_engine,
            text_texture: None,
            label,
            started: Instant::now(),
            displayed_progress: 0.0,
        }
    }

    fn create_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> ProgressTexture {
        use wgpu::util::DeviceExt as _;

        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Horizon Startup Progress Texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                texture_binding_view_dimension: None,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            rgba,
        );
        let view = texture.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Horizon Startup Progress Texture BG"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        ProgressTexture {
            _texture: texture,
            bind_group,
            width,
            height,
        }
    }

    fn load_optional_indicator(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        game_dir: &std::path::Path,
    ) -> Option<(ProgressTexture, f32)> {
        let path =
            crate::util::case_insensitive_path::find(game_dir, Self::OPTIONAL_INDICATOR_FILE)?;
        let bytes =
            crate::util::content_crypt::read_bounded(&path, Self::MAX_INDICATOR_BYTES).ok()?;
        let image = decode_progress_indicator(&bytes, device.limits().max_texture_dimension_2d)?;
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return None;
        }
        let texture = Self::create_texture(
            device,
            queue,
            layout,
            sampler,
            image.as_raw(),
            width,
            height,
        );
        Some((texture, width as f32 / height as f32))
    }

    pub fn elapsed_secs(&self) -> f32 {
        self.started.elapsed().as_secs_f32()
    }

    /// Advance the smoothed progress toward `target_progress` and present one frame.
    pub fn present(&mut self, gpu: &GpuContext, target_progress: f32) -> Result<bool> {
        let target = target_progress.clamp(self.displayed_progress, 1.0);
        let delta = target - self.displayed_progress;
        if delta > 0.0 {
            let step = (delta * 0.18).max(0.0025_f32.min(delta));
            self.displayed_progress = (self.displayed_progress + step).min(target);
        }
        self.render_current(gpu)
    }

    /// Briefly glide the bar to 100% before handing off to the splash/menu.
    pub fn finish(&mut self, gpu: &GpuContext) {
        for step in 0..8 {
            let frac = (step + 1) as f32 / 8.0;
            self.displayed_progress += (1.0 - self.displayed_progress) * frac;
            if step == 7 {
                self.displayed_progress = 1.0;
            }
            let _ = self.render_current(gpu);
            if step < 7 {
                std::thread::sleep(Duration::from_millis(16));
            }
        }
    }

    fn srgb_channel_to_linear(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn rect_quad(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        tint: [f32; 3],
        alpha: f32,
        surface_is_srgb: bool,
    ) -> ProgressQuad {
        let tint = if surface_is_srgb {
            [
                Self::srgb_channel_to_linear(tint[0]),
                Self::srgb_channel_to_linear(tint[1]),
                Self::srgb_channel_to_linear(tint[2]),
            ]
        } else {
            tint
        };
        ProgressQuad {
            pos: [x, y],
            size: [w, h],
            tint,
            alpha,
        }
    }

    fn render_current(&mut self, gpu: &GpuContext) -> Result<bool> {
        use wgpu::util::DeviceExt as _;

        let Some(output) = gpu
            .acquire_frame()
            .context("acquire Horizon startup progress surface")?
        else {
            return Ok(false);
        };

        let w = gpu.config().width as f32;
        let h = gpu.config().height as f32;
        let ui_scale = (h / 720.0).clamp(0.75, 2.0);
        let p = self.displayed_progress.clamp(0.0, 1.0);
        let elapsed = self.started.elapsed().as_secs_f32();

        gpu.queue().write_buffer(
            &self.uniform_buffer,
            0,
            bytemuck::cast_slice(&[w, h, 0.0f32, 0.0f32]),
        );

        let bar_w = progress_bar_width(w);
        let bar_h = (18.0 * ui_scale).round();
        let bar_x = ((w - bar_w) * 0.5).round();
        let bar_y = (h * 0.57).round();
        let border = (2.0 * ui_scale).round().max(1.0);
        let inner_pad = (3.0 * ui_scale).round().max(2.0);
        let is_srgb = matches!(
            gpu.surface_format(),
            wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Bgra8UnormSrgb
        );

        let mut rects = Vec::with_capacity(14);
        rects.push(Self::rect_quad(
            0.0,
            0.0,
            w,
            h,
            [0.035, 0.043, 0.063],
            1.0,
            is_srgb,
        ));
        rects.push(Self::rect_quad(
            bar_x - border,
            bar_y - border,
            bar_w + border * 2.0,
            bar_h + border * 2.0,
            [0.64, 0.50, 0.25],
            1.0,
            is_srgb,
        ));
        rects.push(Self::rect_quad(
            bar_x,
            bar_y,
            bar_w,
            bar_h,
            [0.075, 0.086, 0.114],
            1.0,
            is_srgb,
        ));
        let track_x = bar_x + inner_pad;
        let track_y = bar_y + inner_pad;
        let track_w = (bar_w - inner_pad * 2.0).max(1.0);
        let track_h = (bar_h - inner_pad * 2.0).max(1.0);
        rects.push(Self::rect_quad(
            track_x,
            track_y,
            track_w,
            track_h,
            [0.11, 0.13, 0.17],
            1.0,
            is_srgb,
        ));

        let fill_w = (track_w * p).round();
        if fill_w > 0.5 {
            rects.push(Self::rect_quad(
                track_x,
                track_y,
                fill_w,
                track_h,
                [0.73, 0.13, 0.13],
                1.0,
                is_srgb,
            ));
            let hi_h = (track_h * 0.34).max(2.0);
            rects.push(Self::rect_quad(
                track_x,
                track_y,
                fill_w,
                hi_h,
                [0.92, 0.31, 0.24],
                0.85,
                is_srgb,
            ));
            let glow_w = (22.0 * ui_scale).min(fill_w);
            rects.push(Self::rect_quad(
                track_x + fill_w - glow_w,
                track_y,
                glow_w,
                track_h,
                [1.0, 0.76, 0.34],
                0.45,
                is_srgb,
            ));
        }

        let tick_w = (1.5 * ui_scale).max(1.0);
        for quarter in 1..=3 {
            let tx = (track_x + track_w * (quarter as f32 * 0.25)).round();
            rects.push(Self::rect_quad(
                tx,
                track_y,
                tick_w,
                track_h,
                [0.04, 0.05, 0.07],
                0.55,
                is_srgb,
            ));
        }

        let pct = (p * 100.0).round().clamp(0.0, 100.0) as u32;
        let scale_key = (ui_scale * 100.0).round() as u32;
        let needs_text_rebuild = self
            .text_texture
            .as_ref()
            .is_none_or(|(cached_pct, cached_scale, _)| {
                *cached_pct != pct || *cached_scale != scale_key
            });
        if needs_text_rebuild {
            let status_text = format!("{}  {pct}%", self.label);
            let text_scale = (1.35 * ui_scale).max(1.0);
            let shadow_off = (2.0 * ui_scale).round().max(1.0) as u32;
            let (tw, th, rgba) = self.text_engine.rasterize_rgba_line(
                &status_text,
                text_scale,
                [242, 232, 204],
                shadow_off,
            );
            let tex = Self::create_texture(
                gpu.device(),
                gpu.queue(),
                &self.texture_layout,
                &self.sampler,
                &rgba,
                tw,
                th,
            );
            self.text_texture = Some((pct, scale_key, tex));
        }

        let rect_buf = gpu.device().create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Horizon Progress Rect Quads"),
            contents: bytemuck::cast_slice(&rects),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let icon_buf = self.indicator.as_ref().map(|(_, aspect)| {
            let [icon_w, icon_h] = progress_icon_size(bar_w, ui_scale, *aspect);
            let bob_y = (elapsed * 3.2).sin() * 4.5 * ui_scale;
            let head_x = track_x + track_w * p;
            let icon_x = (head_x - icon_w * 0.62)
                .clamp(bar_x - icon_w * 0.30, bar_x + bar_w - icon_w * 0.62);
            let icon_y = (bar_y - icon_h - 10.0 * ui_scale + bob_y).round();
            let quad = Self::rect_quad(icon_x, icon_y, icon_w, icon_h, [1.0, 1.0, 1.0], 1.0, false);
            gpu.device().create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Horizon Progress Icon Quad"),
                contents: bytemuck::bytes_of(&quad),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        let text_buf = self.text_texture.as_ref().map(|(_, _, tex)| {
            let tw = tex.width as f32;
            let th = tex.height as f32;
            let text_x = ((w - tw) * 0.5).round();
            let text_y = (bar_y + bar_h + 18.0 * ui_scale).round();
            let quad = Self::rect_quad(text_x, text_y, tw, th, [1.0, 1.0, 1.0], 1.0, false);
            gpu.device().create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Horizon Progress Text Quad"),
                contents: bytemuck::bytes_of(&quad),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });

        let target_view = output.texture.create_view(&Default::default());
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Horizon Startup Progress"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Horizon Startup Progress Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.set_bind_group(1, &self.pixel_texture.bind_group, &[]);
            pass.set_vertex_buffer(0, rect_buf.slice(..));
            pass.draw(0..6, 0..rects.len() as u32);
            if let (Some((indicator_tex, _)), Some(buf)) = (&self.indicator, &icon_buf) {
                pass.set_bind_group(1, &indicator_tex.bind_group, &[]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..6, 0..1);
            }
            if let (Some((_, _, text_tex)), Some(buf)) = (&self.text_texture, &text_buf) {
                pass.set_bind_group(1, &text_tex.bind_group, &[]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..6, 0..1);
            }
        }
        gpu.encode_color_vision(&mut encoder, &output.texture);
        let _ = gpu.queue().submit(std::iter::once(encoder.finish()));
        output.present(gpu.queue());
        Ok(true)
    }
}

/// The size the splash is composed at and where it sits in the window. The two
/// windows gamemd's shell runs at keep its 1:1 composition at the window size.
/// Any other window gets the 800x600 composition scaled the way the menus scale
/// their page: the largest uniform fit, centred, with the spare width or height
/// left to the black clear. gamemd itself draws 1:1, centred, at every size.
fn splash_placement(client_width: u32, client_height: u32) -> ([u32; 2], RectPx) {
    if window_takes_fitted_shell((client_width, client_height)) {
        let scale = crate::ui::shell::geom::shell_scale(client_width as i32, client_height as i32);
        (
            [SHELL_BASE_W as u32, SHELL_BASE_H as u32],
            scale.dialog_rect(),
        )
    } else {
        let window = RectPx::new(0, 0, client_width as i32, client_height as i32);
        ([client_width, client_height], window)
    }
}

/// gamemd's splash art for a `client_width` x `client_height` client, centred
/// 1:1; [`splash_lines`] places its text.
fn compose_startup_splash(
    assets: &AssetManager,
    client_width: usize,
    client_height: usize,
    yr_original_style: bool,
) -> Result<Vec<u8>> {
    let mut canvas = vec![0u8; client_width * client_height * 4];
    for pixel in canvas.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    if draw_mod_splash(
        assets,
        &mut canvas,
        client_width,
        client_height,
        yr_original_style,
    ) {
        return Ok(canvas);
    }

    let art = splash_art(yr_original_style);
    let resolver = ShellUiAssetResolver::new(assets, yr_original_style);
    let shape_name = art.shape_for_width(client_width as u32);
    let palette_result = resolver.resolve(splash_asset_pair(art.palette));
    let shape_result = resolver.resolve(splash_asset_pair(shape_name));
    if let (Ok(palette_asset), Ok(shape_asset)) = (&palette_result, &shape_result) {
        match (
            Palette::from_bytes(palette_asset.bytes),
            ShpFile::from_bytes(shape_asset.bytes),
        ) {
            (Ok(palette), Ok(shp)) => {
                paint_splash_shape(&mut canvas, client_width, client_height, &shp, &palette)
                    .context("decode startup splash SHP frame 0")?
            }
            (Err(err), _) => log::warn!("Could not parse {}: {err}", art.palette),
            (_, Err(err)) => log::warn!(
                "Could not parse {}: {err}",
                art.shape_for_width(client_width as u32)
            ),
        }
    } else {
        if let Err(err) = palette_result {
            log::warn!(
                "Retail startup splash palette {} unavailable: {err:#}",
                art.palette
            );
        }
        if let Err(err) = shape_result {
            log::warn!("Retail startup splash shape {shape_name} unavailable: {err:#}");
        }
        log::warn!("Drawing startup splash text over black without its art");
    }

    Ok(canvas)
}

fn splash_asset_pair(name: &str) -> ShellUiAssetPair<'_> {
    ShellUiAssetPair::new(
        ShellUiAssetLocator::archive(name, "ra2.mix -> local.mix"),
        ShellUiAssetLocator::active(name),
    )
}

fn paint_splash_shape(
    canvas: &mut [u8],
    width: usize,
    height: usize,
    shp: &ShpFile,
    palette: &Palette,
) -> Result<(), crate::assets::error::AssetError> {
    if let Some(frame) = shp.frames.first() {
        blit_rgba_clipped(
            canvas,
            width,
            height,
            &shp.frame_to_rgba(0, palette)?,
            frame.frame_width as usize,
            frame.frame_height as usize,
            centered_offset(width as i32, shp.width as i32) + i32::from(frame.frame_x),
            centered_offset(height as i32, shp.height as i32) + i32::from(frame.frame_y),
        );
    }
    Ok(())
}

fn draw_mod_splash(
    assets: &AssetManager,
    canvas: &mut [u8],
    width: usize,
    height: usize,
    yr_style: bool,
) -> bool {
    if !assets.mod_selected() {
        return false;
    }
    if let Some(path) = assets
        .client_install()
        .and_then(|client| client.theme.startup_splash.as_deref())
        && let Some(image) = read_client_png(path)
    {
        paint_fitted_splash(canvas, width, height, image);
        log::info!("Startup splash uses client artwork {}", path.display());
        return true;
    }

    // VERA's fallback style matters when both variants are shipped. Each
    // SHP always takes the palette of its own native family.
    for art in [splash_art(yr_style), splash_art(!yr_style)] {
        let base = ShellUiAssetResolver::new(assets, art == YR_SPLASH);
        let mod_palette = mod_art_candidates(assets, art.palette).find_map(|asset| {
            Palette::from_bytes(asset.bytes)
                .ok()
                .map(|palette| (palette, asset.source))
        });
        let names = if width == 640 {
            [art.small, art.large]
        } else {
            [art.large, art.small]
        };
        let decode = |asset: crate::render::shell_ui_style_assets::ShellUiAssetRef<'_>| {
            let shape = decode_ui_shp(asset.bytes).ok()?;
            if shape.width == 0 || shape.height == 0 || shape.frames.first()?.pixels.is_empty() {
                return None;
            }
            Some(shape)
        };
        let mod_shape = names.into_iter().find_map(|name| {
            mod_art_candidates(assets, name)
                .find_map(|asset| decode(asset).map(|shape| (shape, asset.source)))
        });
        if mod_palette.is_none() && mod_shape.is_none() {
            continue;
        }
        let palette = mod_palette.or_else(|| {
            let asset = base.resolve(splash_asset_pair(art.palette)).ok()?;
            Palette::from_bytes(asset.bytes)
                .ok()
                .map(|palette| (palette, asset.source))
        });
        let shape = mod_shape.or_else(|| {
            let asset = base.resolve(splash_asset_pair(names[0])).ok()?;
            decode(asset).map(|shape| (shape, asset.source))
        });
        if let (Some((palette, colors)), Some((shape, source))) = (palette, shape) {
            // Fit a larger alternate slot without losing its logo or author offsets.
            let (wide, high) = (u32::from(shape.width), u32::from(shape.height));
            let mut layer = image::RgbaImage::new(wide, high);
            if paint_splash_shape(&mut layer, wide as usize, high as usize, &shape, &palette)
                .is_ok()
            {
                paint_fitted_splash(canvas, width, height, layer);
                log::info!("Startup splash uses {source} with palette from {colors}");
                return true;
            }
        }
    }
    false
}

fn paint_fitted_splash(canvas: &mut [u8], width: usize, height: usize, image: image::RgbaImage) {
    let fit =
        (width as f64 / f64::from(image.width())).min(height as f64 / f64::from(image.height()));
    let image = if fit < 1.0 {
        image::imageops::resize(
            &image,
            (f64::from(image.width()) * fit).round().max(1.0) as u32,
            (f64::from(image.height()) * fit).round().max(1.0) as u32,
            image::imageops::FilterType::Triangle,
        )
    } else {
        image
    };
    blit_rgba_clipped(
        canvas,
        width,
        height,
        image.as_raw(),
        image.width() as usize,
        image.height() as usize,
        centered_offset(width as i32, image.width() as i32),
        centered_offset(height as i32, image.height() as i32),
    );
}

/// gamemd's splash text (0x005312a0) for a `client_width` x `client_height`
/// composition, anchored to its corners: the copyright and brand bottom right
/// and "Loading..." top left. gamemd also draws its trademark lines
/// (`GUI:TradeMarkTop`, `GUI:TradeMarkBottom`) bottom left; VERA leaves them
/// out, the maintainer's choice, and puts VERA20K's notice there instead. It
/// ends on the brand's row and moves up a row at a time while one of its lines
/// would come within 10 px of EA's line on its row, as long translations and
/// the 640x480 composition do.
fn splash_lines(
    csf: Option<&CsfFile>,
    font: &BitFont,
    client_width: i32,
    client_height: i32,
) -> Vec<SplashLine> {
    let copyright = csf_text(csf, COPYRIGHT_KEY, COPYRIGHT_FALLBACK);
    let brand = csf_text(csf, BRAND_KEY, BRAND_FALLBACK);
    let loading = csf_text(csf, LOADING_KEY, LOADING_FALLBACK);

    let row = 3 + font.cell_height() as i32;
    let first_bottom_y = client_height - 40;
    let second_bottom_y = first_bottom_y + row;
    let width = |text: &str| font.text_width(text) as i32;
    let right = |text: &str| client_width - width(text) - 10;
    let line = |text: &str, x: i32, y: i32| SplashLine {
        text: text.to_owned(),
        x,
        y,
    };

    let ea_lines = [
        line(&copyright, right(&copyright), first_bottom_y),
        line(&brand, right(&brand), second_bottom_y),
    ];
    let notices = legal_notice();
    let clear_of_ea_lines = |top: i32| {
        notices.iter().enumerate().all(|(index, notice)| {
            let y = top + index as i32 * row;
            ea_lines
                .iter()
                .all(|ea| ea.y != y || 10 + width(notice) + 10 <= ea.x)
        })
    };
    let mut top = second_bottom_y - (notices.len() as i32 - 1) * row;
    while !clear_of_ea_lines(top) {
        top -= row;
    }

    let mut lines = Vec::from(ea_lines);
    lines.push(line(&loading, 10, 10));
    for (index, notice) in notices.iter().enumerate() {
        lines.push(line(notice, 10, top + index as i32 * row));
    }
    lines
}

fn centered_offset(client_extent: i32, art_extent: i32) -> i32 {
    (client_extent - art_extent) / 2
}

fn csf_text<'a>(csf: Option<&'a CsfFile>, key: &str, fallback: &'a str) -> String {
    match csf {
        Some(table) => table.text(key).into_owned(),
        None => fallback.to_string(),
    }
}

fn blit_rgba_clipped(
    destination: &mut [u8],
    destination_width: usize,
    destination_height: usize,
    source: &[u8],
    source_width: usize,
    source_height: usize,
    destination_x: i32,
    destination_y: i32,
) {
    for source_y in 0..source_height {
        let target_y = destination_y + source_y as i32;
        if !(0..destination_height as i32).contains(&target_y) {
            continue;
        }
        for source_x in 0..source_width {
            let target_x = destination_x + source_x as i32;
            if !(0..destination_width as i32).contains(&target_x) {
                continue;
            }
            let source_offset = (source_y * source_width + source_x) * 4;
            let alpha = source.get(source_offset + 3).copied().unwrap_or(0);
            if alpha == 0 {
                continue;
            }
            let destination_offset =
                (target_y as usize * destination_width + target_x as usize) * 4;
            destination[destination_offset..destination_offset + 4]
                .copy_from_slice(&source[source_offset..source_offset + 4]);
        }
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn startup_indicator_rejects_large_or_damaged_png_before_upload() {
        use image::ImageEncoder;
        let png = |width: u32, height: u32| {
            let mut bytes = Vec::new();
            image::codecs::png::PngEncoder::new(&mut bytes)
                .write_image(
                    &vec![255; (width * height) as usize],
                    width,
                    height,
                    image::ExtendedColorType::L8,
                )
                .unwrap();
            bytes
        };
        let ok = png(32, 8);
        assert_eq!(decode_progress_indicator(&ok, 64).unwrap().dimensions(), (32, 8));
        assert!(decode_progress_indicator(&ok, 16).is_none());
        assert!(decode_progress_indicator(&png(1025, 1), 4096).is_none());
        assert!(decode_progress_indicator(&png(1, 1025), 4096).is_none());
        assert!(decode_progress_indicator(&ok[..12], 4096).is_none());
    }

    #[test]
    fn startup_progress_fits_narrow_surfaces_and_wide_icons() {
        assert_eq!(progress_bar_width(1280.0), 819.0);
        assert_eq!(progress_icon_size(819.0, 1.0, 2.0), [176.0, 88.0]);
        for width in [160.0, 320.0, 480.0, 640.0, 1280.0] {
            let bar = progress_bar_width(width);
            assert!(bar > 0.0 && bar <= width);
            for aspect in [1.0 / 1024.0, 1.0, 32.0, 1024.0] {
                let [w, h] = progress_icon_size(bar, 2.0, aspect);
                assert!(w >= 1.0 && w <= bar && h >= 1.0 && h <= 176.0);
            }
        }
    }

    /// VERA20K's notice fills the bottom left down to the brand's row in place
    /// of gamemd's trademark lines; "Loading..." stays top left.
    #[test]
    fn legal_notice_fills_the_bottom_left_down_to_the_brands_row() {
        let font = crate::render::bit_font::tests::make_test_font(&[], 4);
        let lines = splash_lines(None, &font, 800, 600);
        let mut left: Vec<_> = lines
            .iter()
            .filter(|line| line.x == 10)
            .map(|line| (line.text.as_str(), line.y))
            .collect();
        left.sort_by_key(|&(_, y)| y);

        let [copyright, share, source] = legal_notice();
        assert_eq!(
            left,
            [
                (LOADING_FALLBACK, 10),
                (copyright.as_str(), 540),
                (share.as_str(), 560),
                (source.as_str(), 580),
            ]
        );
    }

    /// At 640x480 the share line would run into EA's copyright on its row, so
    /// the notice moves up until each of its lines keeps 10 px clear of EA's.
    #[test]
    fn legal_notice_moves_up_rather_than_run_into_eas_lines() {
        let font = crate::render::bit_font::tests::make_test_font(&[], 4);
        let lines = splash_lines(None, &font, 640, 480);
        let find = |text: &str| lines.iter().find(|line| line.text == text).expect(text);

        let ea_copyright = find(COPYRIGHT_FALLBACK);
        let [_, share, _] = legal_notice();
        assert!(find(&share).y < ea_copyright.y);
        for ea in [ea_copyright, find(BRAND_FALLBACK)] {
            for notice in lines.iter().filter(|line| line.x == 10 && line.y == ea.y) {
                let end = notice.x + font.text_width(&notice.text) as i32;
                assert!(end + 10 <= ea.x, "{} runs into {}", notice.text, ea.text);
            }
        }
    }

    #[test]
    fn exact_640_selects_small_every_other_width_selects_large() {
        for yr_original_style in [false, true] {
            let art = splash_art(yr_original_style);
            assert_eq!(art.shape_for_width(640), art.small);
            assert_eq!(art.shape_for_width(639), art.large);
            assert_eq!(art.shape_for_width(800), art.large);
            assert_eq!(art.shape_for_width(1920), art.large);
        }
        // The unchecked default uses RA2's unsuffixed artwork; the option selects YR.
        assert_eq!(splash_art(false).large, "GLSL.SHP");
        assert_eq!(splash_art(true).large, "GLSLMD.SHP");
    }

    #[test]
    fn fitted_windows_scale_the_800x600_splash_onto_the_menu_page() {
        // The two windows gamemd's shell runs at keep its 1:1 composition.
        for (width, height) in [(800, 600), (640, 480)] {
            assert_eq!(
                splash_placement(width, height),
                (
                    [width, height],
                    RectPx::new(0, 0, width as i32, height as i32)
                )
            );
        }
        // Any other window scales the 800x600 composition to the largest
        // centred fit, with black bars on the spare sides.
        assert_eq!(
            splash_placement(1920, 1080),
            ([800, 600], RectPx::new(240, 0, 1440, 1080))
        );
        assert_eq!(
            splash_placement(1280, 1024),
            ([800, 600], RectPx::new(0, 32, 1280, 960))
        );
        // That is where the fitted main menu puts its page, so the menu that
        // follows the splash lines up with it.
        for (width, height) in [(1920, 1080), (1024, 768), (3024, 1964), (640, 400)] {
            let menu = crate::ui::shell::geom::fit_window(
                width,
                height,
                crate::ui::main_menu_shell::compute_layout,
            );
            assert_eq!(
                splash_placement(width, height),
                ([800, 600], menu.scale.dialog_rect())
            );
        }
    }

    #[test]
    fn centered_offset_uses_signed_truncation_toward_zero() {
        assert_eq!(centered_offset(800, 800), 0);
        assert_eq!(centered_offset(801, 800), 0);
        assert_eq!(centered_offset(799, 800), 0);
        assert_eq!(centered_offset(798, 800), -1);
        assert_eq!(centered_offset(806, 800), 3);
    }

    #[test]
    fn clipped_blit_preserves_black_border_and_skips_transparent_pixels() {
        let mut destination = vec![0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
        let source = vec![
            10, 20, 30, 255, 40, 50, 60, 0, 70, 80, 90, 255, 100, 110, 120, 255,
        ];
        blit_rgba_clipped(&mut destination, 2, 2, &source, 2, 2, -1, 0);
        assert_eq!(&destination[0..4], &[0, 0, 0, 255]);
        assert_eq!(&destination[8..12], &[100, 110, 120, 255]);
    }

    #[test]
    fn the_hold_anchors_at_the_first_present_and_never_rearms() {
        let start = Instant::now();
        let mut hold = VisibleHold::default();
        // Unarmed: still active, so a transient first-present failure retries
        // rather than dropping the splash.
        assert!(hold.is_active(start + Duration::from_secs(600)));

        hold.mark_presented(start);
        // The per-frame re-present calls this again on every frame; if it
        // re-armed, the splash would never expire.
        hold.mark_presented(start + Duration::from_secs(3));
        hold.mark_presented(start + MINIMUM_VISIBLE_TIME);

        assert!(hold.is_active(start));
        assert!(hold.is_active(start + MINIMUM_VISIBLE_TIME - Duration::from_millis(1)));
        // The hold is measured from the present, so initialization work that
        // runs after it is spent inside the hold, not added to it.
        assert!(!hold.is_active(start + MINIMUM_VISIBLE_TIME));
        assert!(!hold.is_active(start + MINIMUM_VISIBLE_TIME + Duration::from_secs(1)));
    }
}
