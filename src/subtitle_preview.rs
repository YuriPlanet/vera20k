//! Offline PNG contact sheets for movie subtitles, for reviewing issue 5381.
//!
//! This renders cues through the very same path the game uses —
//! [`crate::app::frontend::fullscreen_movie::subtitle_draws`] builds the glyph
//! instances and their scissor from a production [`BitFont`], and
//! [`crate::render::shell_text::draw_clipped`] clips and draws them in one
//! batch pass — then reads the finished texture back to a PNG. Nothing is
//! reimplemented in a drawing library, so the sheet shows the game's own
//! drawing: the top rows a tight scissor used to cut, the widened copy
//! rectangle that keeps them, and the optional dark stroke over dark and
//! light movie frames.
//!
//! The font is [`BitFont::without_fnt`]: the bundled fallback faces that draw
//! Hangul, Hanzi and Thai, with GAME.FNT's style standing in for its own
//! letters. It needs no retail install, so the tool runs on a bare checkout.
//! Run it with
//!
//! ```text
//! cargo run --bin subtitle-preview -- --out target/subtitle-preview.png
//! ```

use std::path::Path;
use std::time::Duration;

use crate::app::frontend::fullscreen_movie::SUBTITLE_MARGIN;
use crate::app::movie_subtitles::{BAND_HEIGHT, BAND_WIDTH, Subtitle, movie_subtitles};
use crate::render::batch::{BatchRenderer, DepthAxis};
use crate::render::bit_font::BitFont;
use crate::render::frame_readback::PendingTextureReadback;
use crate::render::gpu::GpuContext;
use crate::render::shell_text::{ScissorRect, ShellTextDraw, draw_clipped};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
/// Cells are rendered at the movie's own size (1:1, the retail unscaled copy)
/// so glyph pixels are exactly what a player sees, then cropped to the band.
const MOVIE_W: i32 = 800;
const MOVIE_H: i32 = 600;
/// The crop shown per cell: the bottom of the subtitle band, where cues sit.
const CROP_Y: u32 = (MOVIE_H as u32) - BAND_HEIGHT as u32;
const CELL_W: u32 = BAND_WIDTH as u32;
const CELL_H: u32 = BAND_HEIGHT as u32;

/// UTF-16 subtitle files shipped with the game's language packs, embedded so
/// the tool works from any working directory in a checkout.
const LANGUAGE_FILES: &[(&str, &[u8])] = &[
    ("Korean", include_bytes!("i18n/vera20k.ko.subtitles.txt")),
    ("Thai", include_bytes!("i18n/vera20k.th.subtitles.txt")),
    (
        "Vietnamese",
        include_bytes!("i18n/vera20k.vi.subtitles.txt"),
    ),
];

/// A sample cue and where it came from, for one sheet row.
struct Sample {
    language: &'static str,
    movie: String,
    cue: Subtitle,
}

/// The three ways a cue is drawn, side by side for every sample:
/// the old tight copy, the widened copy, and the widened copy with the
/// opt-in dark stroke. Each is shown over a dark and a light frame.
#[derive(Clone, Copy)]
enum Mode {
    Tight,
    Widened,
    Outlined,
}

const MODES: [Mode; 3] = [Mode::Tight, Mode::Widened, Mode::Outlined];

/// Pick a few real cues per language that exercise each script and colour.
/// Cues are taken from the shipped files verbatim — no test strings — so the
/// sheet reflects the text, timing colours and line positions players get.
fn samples() -> Vec<Sample> {
    let mut out = Vec::new();
    for (language, file) in LANGUAGE_FILES {
        // The files hold many `BeginMovie` blocks. Pick the first movie that
        // has cues, then spread the samples across its lines.
        let Some(movie) = first_movie(file) else {
            continue;
        };
        let Some(cues) = movie_subtitles(file, &movie) else {
            continue;
        };
        let step = (cues.len() / 4).max(1);
        for cue in cues.iter().step_by(step).take(4) {
            if cue.text.as_deref().is_some_and(|text| !text.is_empty()) {
                out.push(Sample {
                    language,
                    movie: movie.clone(),
                    cue: cue.clone(),
                });
            }
        }
    }
    out
}

/// The movie names a shipped subs file actually declares, in order. The
/// parser reads one `BeginMovie`, so try each in turn until one yields cues.
fn first_movie(file: &[u8]) -> Option<String> {
    let text = String::from_utf16_lossy(
        &file
            .get(2..)?
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>(),
    );
    for line in text.lines() {
        let line = line.trim().trim_start_matches('/');
        if let Some(name) = line.strip_prefix("BeginMovie") {
            let name = name.trim();
            if !name.is_empty() && movie_subtitles(file, name).is_some() {
                return Some(name.to_owned());
            }
        }
    }
    None
}

/// A headless renderer with a production font, holding only what one text
/// pass needs. No window, no retail assets, no app state.
struct Preview {
    gpu: GpuContext,
    batch: BatchRenderer,
    font: BitFont,
}

impl Preview {
    fn new() -> anyhow::Result<Self> {
        let gpu =
            GpuContext::new_offscreen((MOVIE_W as u32, MOVIE_H as u32), wgpu::Backends::all())?;
        let batch = BatchRenderer::new_with_device(gpu.device(), gpu.queue(), FORMAT);
        let font = BitFont::without_fnt(gpu.device(), gpu.queue(), &batch);
        Ok(Self { gpu, batch, font })
    }

    /// Draw one cue into one cell. `background` is a dark or light movie
    /// frame; `mode` selects the copy rectangle and stroke. Returns RGBA8
    /// rows and the scissor that was applied, in cell pixels.
    fn render(
        &self,
        cue: &Subtitle,
        background: [f32; 4],
        mode: Mode,
    ) -> anyhow::Result<(Vec<u8>, ScissorRect)> {
        let margin = match mode {
            Mode::Tight => 0,
            Mode::Widened | Mode::Outlined => SUBTITLE_MARGIN,
        };
        let draws: Vec<ShellTextDraw> = crate::app::frontend::fullscreen_movie::subtitle_draws_ex(
            &self.font,
            cue,
            MOVIE_W,
            MOVIE_H,
            MOVIE_W,
            MOVIE_H,
            matches!(mode, Mode::Outlined),
            margin,
        );
        let device = self.gpu.device();
        let color = device.create_texture(&wgpu::TextureDescriptor {
            #[cfg(not(target_os = "horizon"))]
            texture_binding_view_dimension: None,
            label: Some("Subtitle Preview Cell"),
            size: wgpu::Extent3d {
                width: MOVIE_W as u32,
                height: MOVIE_H as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            #[cfg(not(target_os = "horizon"))]
            texture_binding_view_dimension: None,
            label: None,
            size: wgpu::Extent3d {
                width: MOVIE_W as u32,
                height: MOVIE_H as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        self.batch.update_camera(
            &self.gpu,
            MOVIE_W as f32,
            MOVIE_H as f32,
            0.0,
            0.0,
            1.0,
            DepthAxis::NONE,
        );
        let buffers: Vec<_> = draws
            .iter()
            .map(|draw| {
                self.batch
                    .create_instance_buffer(&self.gpu, &draw.instances)
            })
            .collect();
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Subtitle Preview"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(background[0]),
                            g: f64::from(background[1]),
                            b: f64::from(background[2]),
                            a: 1.0,
                        }),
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
            });
            draw_clipped(
                &mut pass,
                &self.batch,
                self.font.atlas(),
                &draws,
                &buffers,
                (MOVIE_W as u32, MOVIE_H as u32),
            );
        }
        let readback = PendingTextureReadback::encode(
            device,
            &mut encoder,
            &color,
            FORMAT,
            MOVIE_W as u32,
            MOVIE_H as u32,
        )?;
        let submission = self.gpu.queue().submit([encoder.finish()]);
        let bgra = readback.finish(device, submission.into(), Duration::from_secs(20))?;
        // Crop to the subtitle band and convert BGRA -> RGBA. PendingTextureReadback
        // returns tightly packed rows (its padding is stripped on finish).
        let band_x = (MOVIE_W - BAND_WIDTH) / 2;
        let mut rgba = Vec::with_capacity((CELL_W * CELL_H * 4) as usize);
        for row in CROP_Y..(CROP_Y + CELL_H) {
            let row_start = (row * MOVIE_W as u32 + band_x as u32) as usize * 4;
            for pixel in bgra[row_start..row_start + CELL_W as usize * 4].chunks_exact(4) {
                rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
            }
        }
        // Scissor in cell-local pixels, for the review outline.
        let scissor = draws
            .first()
            .map(|draw| ScissorRect {
                x: draw.scissor.x.saturating_sub(band_x as u32),
                y: draw.scissor.y.saturating_sub(CROP_Y),
                w: draw.scissor.w.min(CELL_W),
                h: draw.scissor.h.min(CELL_H),
            })
            .unwrap_or_default();
        Ok((rgba, scissor))
    }
}

/// The whole sheet: every sample on a row, six cells per row (dark/light for
/// tight, widened, outlined), with the scissor outline burned into each cell.
fn write_sheet(preview: &Preview, samples: &[Sample], out: &Path) -> anyhow::Result<()> {
    use image::RgbaImage;

    const BACKGROUNDS: [[f32; 4]; 2] = [[0.05, 0.06, 0.10, 1.0], [0.90, 0.90, 0.86, 1.0]];
    let cell_w = CELL_W as usize;
    let cell_h = CELL_H as usize;
    let cols = MODES.len() * BACKGROUNDS.len();
    let header = 4usize;
    let sheet_w = cell_w * cols;
    let sheet_h = (cell_h + header) * samples.len();
    let mut sheet = vec![0u8; sheet_w * sheet_h * 4];
    for (row, sample) in samples.iter().enumerate() {
        for (col, mode) in MODES.iter().enumerate() {
            for (bi, background) in BACKGROUNDS.iter().enumerate() {
                let (pixels, scissor) = preview.render(&sample.cue, *background, *mode)?;
                let cell_col = col * BACKGROUNDS.len() + bi;
                let x0 = cell_col * cell_w;
                let y0 = row * (cell_h + header) + header;
                blit(&mut sheet, sheet_w, x0, y0, cell_w, cell_h, &pixels);
                outline_scissor(&mut sheet, sheet_w, x0, y0, &scissor, [255, 0, 0, 255]);
            }
        }
    }
    let image = RgbaImage::from_raw(sheet_w as u32, sheet_h as u32, sheet)
        .ok_or_else(|| anyhow::anyhow!("sheet buffer size mismatch"))?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image.save_with_format(out, image::ImageFormat::Png)?;
    // A tiny sidecar maps each row to its source, so a reviewer can find the
    // cue in the shipped subtitle file from the picture alone.
    let mut manifest = String::from("row\tlanguage\tmovie\tcolor\ttext\n");
    for (i, sample) in samples.iter().enumerate() {
        let [r, g, b] = sample.cue.rgb();
        manifest.push_str(&format!(
            "{}\t{}\t{}\t{}:{}:{}\t{}\n",
            i + 1,
            sample.language,
            sample.movie,
            r,
            g,
            b,
            sample.cue.text.as_deref().unwrap_or("")
        ));
    }
    std::fs::write(out.with_extension("tsv"), manifest)?;
    Ok(())
}

fn blit(sheet: &mut [u8], sheet_w: usize, x0: usize, y0: usize, w: usize, h: usize, src: &[u8]) {
    for row in 0..h {
        let dst = ((y0 + row) * sheet_w + x0) * 4;
        let src_row = row * w * 4;
        sheet[dst..dst + w * 4].copy_from_slice(&src[src_row..src_row + w * 4]);
    }
}

/// Burn a one-pixel outline of the applied scissor into the sheet, so the
/// reviewer can see exactly which glyph rows the old rectangle cut off.
fn outline_scissor(
    sheet: &mut [u8],
    sheet_w: usize,
    x0: usize,
    y0: usize,
    rect: &ScissorRect,
    color: [u8; 4],
) {
    let (left, top) = (x0 + rect.x as usize, y0 + rect.y as usize);
    let (right, bottom) = (left + rect.w as usize, top + rect.h as usize);
    for x in left..=right {
        for y in [top, bottom] {
            let at = (y * sheet_w + x) * 4;
            if at + 4 <= sheet.len() {
                sheet[at..at + 4].copy_from_slice(&color);
            }
        }
    }
    for y in top..=bottom {
        for x in [left, right] {
            let at = (y * sheet_w + x) * 4;
            if at + 4 <= sheet.len() {
                sheet[at..at + 4].copy_from_slice(&color);
            }
        }
    }
}

/// Entry point called by `src/bin/subtitle-preview.rs`.
pub fn run(out: &Path) -> anyhow::Result<()> {
    let preview = Preview::new()?;
    let samples = samples();
    anyhow::ensure!(
        !samples.is_empty(),
        "no subtitles found in the shipped files"
    );
    eprintln!(
        "Rendering {} subtitle samples x {} modes x 2 backgrounds to {}",
        samples.len(),
        MODES.len(),
        out.display()
    );
    write_sheet(&preview, &samples, out)
}
