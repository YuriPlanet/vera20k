//! VERA's HD art: the pictures of the menus, the loading screens and the
//! score pages.
//!
//! VERA-only presentation extension (docs/en/hd-art.md "HD interface"). Those
//! screens draw their art from pages `render::chrome_atlas` packs, made for a
//! window 600 pixels high and stretched to the window's. With an HD art pack
//! each page has an HD twin ([`HdPage`]): its pictures at the size the window
//! shows them, from the pack's `interface` folder (`<hash>.png`, 4x the
//! picture, the hash being `hd_art::frame_hash` of its size and RGBA) or,
//! where the pack has none, from the picture's own pixels through xBR. While
//! HD art is on (`hd_switch::interface`) the page's draws read the twin
//! (`batch_shader.wgsl` `fs_shell_hd`), one texel to a pixel where a picture
//! is drawn at the menus' scale.
//!
//! The pack readers (`render::hd_loader`) bring the pictures and fit them to
//! their size; until all are in, a page draws its own pixels.
//! `VERA20K_HD_DUMP_INTERFACE=<folder>` writes every picture the pack lacks as
//! `<hash>.rgba` (u16 width, u16 height, RGBA) for an offline upscaler, and a
//! line for each in `manifest.tsv`: hash, page, picture, width and height.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::batch::BatchRenderer;
use super::hd_art::{frame_hash, pack_subdir, read_at_once};
use super::hd_loader::HdLoader;
use crate::assets::movie_media::{MovieMedia, REPLACEMENTS};

/// The pack's folders of interface pictures, the sidebar's last (its frame
/// pieces surround the in-game menus too), and their size over the originals'.
const FOLDERS: [&str; 2] = ["interface", "sidebar"];
const PICTURE_SCALE: u32 = 4;

/// The height the shells' art is made for: a menu stretches it over the
/// window's.
const SHELL_HEIGHT: f32 = 600.0;

/// The most rows a picture of the original's interface can have: it was drawn
/// for windows up to 1024x768 (`BKGDLG.SHP`, behind the in-game menus, has 736).
const ORIGINAL_ROWS: u32 = 768;

/// Below this scale a page's own pixels are as good as a twin.
const LEAST_SCALE: f32 = 1.05;

/// Lobes of the resampling kernel.
const LOBES: f32 = 3.0;

/// One picture of a page.
struct Picture {
    hash: u64,
    rgba: Arc<Vec<u8>>,
    origin: [u32; 2],
    size: [u32; 2],
}

impl Picture {
    /// Its rectangle on a twin `scale` times the page: whole texels, as the
    /// shader rounds a draw's own (`fs_shell_hd`).
    fn place(&self, scale: f32) -> ([u32; 2], [u32; 2]) {
        let edge = |at: u32| (at as f32 * scale).round() as u32;
        let low = self.origin.map(edge);
        let high: [u32; 2] = std::array::from_fn(|axis| edge(self.origin[axis] + self.size[axis]));
        (
            low,
            std::array::from_fn(|axis| (high[axis] - low[axis]).max(1)),
        )
    }
}

/// What a page packs, as [`HdPage::new`] takes it: the picture's name, its
/// size, RGBA and place.
pub struct Packed<'a> {
    pub name: &'a str,
    pub size: [u32; 2],
    pub rgba: &'a [u8],
    pub origin: [u32; 2],
}

/// A page's pictures, and its HD twin once they are in.
pub struct HdPage {
    name: String,
    /// The 1x page: its width tells the shader the twin's scale.
    page: wgpu::TextureView,
    width: u32,
    pictures: Vec<Picture>,
    /// [`Self::ask_scale`]'s last word, as bits; 0 without one.
    scale: AtomicU32,
    twin: Mutex<Twin>,
}

#[derive(Default)]
struct Twin {
    /// The twin drawn from: its width and its binding.
    shown: Option<(u32, wgpu::BindGroup)>,
    /// The next one, while its pictures come in.
    making: Option<Making>,
}

struct Making {
    width: u32,
    texture: wgpu::Texture,
    loader: HdLoader,
    left: usize,
    started: crate::util::time::Instant,
}

impl HdPage {
    /// The page `name`, `width` pixels wide with `page` its view, holding
    /// `pictures`; None without an HD art pack, or when they are large enough
    /// as they are ([`already_large`]). Dumps what the pack lacks.
    pub fn new<'a>(
        name: &str,
        page: &wgpu::TextureView,
        width: u32,
        pictures: impl IntoIterator<Item = Packed<'a>>,
    ) -> Option<Arc<Self>> {
        let dump = std::env::var_os("VERA20K_HD_DUMP_INTERFACE").map(std::path::PathBuf::from);
        if !super::hd_art::pack_available() && dump.is_none() {
            return None;
        }
        let pictures: Vec<Packed> = pictures
            .into_iter()
            .filter(|picture| !picture.size.contains(&0))
            .collect();
        if already_large(&pictures) {
            return None;
        }
        let pictures: Vec<Picture> = pictures
            .into_iter()
            .map(|picture| {
                let [width, height] = picture.size;
                let hash = frame_hash(width, height, picture.rgba);
                if let Some(dump) = &dump {
                    dump_picture(dump, hash, name, &picture);
                }
                Picture {
                    hash,
                    rgba: Arc::new(picture.rgba.to_vec()),
                    origin: picture.origin,
                    size: picture.size,
                }
            })
            .collect();
        (super::hd_art::pack_available() && !pictures.is_empty()).then(|| {
            Arc::new(Self {
                name: name.to_owned(),
                page: page.clone(),
                width,
                pictures,
                scale: AtomicU32::default(),
                twin: Mutex::default(),
            })
        })
    }

    /// Keep the twin `scale` times the page from now on, for a page that is
    /// not drawn at the menus' scale.
    pub fn ask_scale(&self, scale: f32) {
        self.scale.store(scale.to_bits(), Ordering::Relaxed);
    }

    /// What the page's draws bind while HD art is on; None until its twin is
    /// ready.
    pub fn binding(&self) -> Option<wgpu::BindGroup> {
        let twin = self.twin.lock().unwrap_or_else(PoisonError::into_inner);
        twin.shown.as_ref().map(|(_, binding)| binding.clone())
    }

    /// Keep the twin at the size a window `height` pixels high asks for: ask
    /// for its pictures and put those that are back on it. With `wait` a page's
    /// first twin is ready when this returns; the one of another size always
    /// comes in while the last one shows.
    pub fn follow(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        height: u32,
        wait: bool,
    ) {
        let mut twin = self.twin.lock().unwrap_or_else(PoisonError::into_inner);
        let twin = &mut *twin;
        let Some(width) = self.twin_width(height, device.limits().max_texture_dimension_2d) else {
            *twin = Twin::default();
            return;
        };
        let wait = wait && twin.shown.is_none() || read_at_once();
        if twin.making.as_ref().is_some_and(|next| next.width != width) {
            twin.making = None;
        }
        if twin.making.is_none() {
            if twin.shown.as_ref().is_some_and(|(at, _)| *at == width) {
                return;
            }
            twin.making = Some(self.start(device, width));
        }
        let Some(next) = &mut twin.making else {
            return;
        };
        let scale = width as f32 / self.width as f32;
        while next.left > 0 {
            let Some(loaded) = next.loader.take() else {
                if !wait {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            };
            next.left -= 1;
            if let Some(texels) = loaded.rgba {
                let (origin, size) = self.pictures[loaded.key as usize].place(scale);
                super::atlas_growth::write_texels(queue, &next.texture, origin, size, 4, &texels);
            }
        }
        let view = next.texture.create_view(&Default::default());
        log::info!(
            "HD art: {} twin {}x{}, {} pictures in {} ms",
            self.name,
            next.texture.width(),
            next.texture.height(),
            self.pictures.len(),
            next.started.elapsed().as_millis()
        );
        let binding = batch.create_hd_interface_binding(device, &view, &self.page);
        *twin = Twin {
            shown: Some((width, binding)),
            making: None,
        };
    }

    /// The width of the twin for a window `height` pixels high, or at the
    /// scale asked for, on a device whose textures have at most `most` texels
    /// a side; None when the page's own pixels do.
    fn twin_width(&self, height: u32, most: u32) -> Option<u32> {
        let rows = self.rows() as f32;
        let asked = f32::from_bits(self.scale.load(Ordering::Relaxed));
        let scale = if asked > 0.0 {
            asked
        } else {
            height as f32 / SHELL_HEIGHT
        };
        let scale = scale
            .min(PICTURE_SCALE as f32)
            .min(most as f32 / self.width as f32)
            .min((most as f32 - 1.0) / rows);
        (scale >= LEAST_SCALE).then_some((self.width as f32 * scale) as u32)
    }

    /// The rows of the page its pictures take.
    fn rows(&self) -> u32 {
        let ends = self.pictures.iter().map(|p| p.origin[1] + p.size[1]);
        ends.max().unwrap_or(1)
    }

    fn start(&self, device: &wgpu::Device, width: u32) -> Making {
        let scale = width as f32 / self.width as f32;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("HD art interface"),
            size: wgpu::Extent3d {
                width,
                height: (self.rows() as f32 * scale).ceil() as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // A page's pictures are all wanted at once: half the processor's threads.
        let threads = std::thread::available_parallelism().map_or(2, std::num::NonZeroUsize::get);
        let mut loader = HdLoader::with_readers("HD interface reader", (threads / 2).clamp(2, 8));
        for (key, picture) in self.pictures.iter().enumerate() {
            let (_, to) = picture.place(scale);
            let (own, size) = (picture.rgba.clone(), picture.size);
            let from = size.map(|side| side * PICTURE_SCALE);
            loader.request_prepared(
                key as u64,
                picture_path(picture.hash).unwrap_or_default(),
                from,
                Box::new(move |art| {
                    let art = art.unwrap_or_else(|| {
                        let [width, height] = size.map(|side| side as usize);
                        super::xbr::scale(&own, width, height, PICTURE_SCALE as usize)
                    });
                    Some(resample(&art, from, to))
                }),
            );
        }
        Making {
            width,
            texture,
            loader,
            left: self.pictures.len(),
            started: crate::util::time::Instant::now(),
        }
    }
}

/// Whether a page has a picture larger than any of the original's: one of
/// today's, such as a dropship loadout's backdrop, whose own pixels are about
/// the window's. Scaling it up as pixel art would only soften it.
fn already_large(pictures: &[Packed]) -> bool {
    pictures
        .iter()
        .any(|picture| picture.size[1] > ORIGINAL_ROWS)
}

/// The pack's picture of the one `hash` names, as `hd_loader::resolve` finds
/// it.
fn picture_path(hash: u64) -> Option<PathBuf> {
    let name = format!("{hash:016x}.png");
    let picture = |folder: &&str| super::hd_loader::resolve(&pack_subdir(folder)?.join(&name));
    FOLDERS.iter().find_map(picture)
}

/// The pack's file `interface/<hash>.<extension>` for the game's file `bytes`,
/// the hash being `hd_art::frame_hash` of 0, 0 and the file.
fn copy_of(hash: u64, extension: &str) -> Option<(PathBuf, Vec<u8>)> {
    let name = format!("{hash:016x}.{extension}");
    let path = pack_subdir(FOLDERS[0])?.join(name);
    let path = if extension == "png" {
        super::hd_loader::resolve(&path)?
    } else {
        path
    };
    let file =
        crate::util::content_crypt::read_bounded(&path, super::hd_loader::MAX_HD_PICTURE_BYTES)
            .ok()?;
    Some((path, file))
}

/// The pack's picture of the pointers', pips' or markers' SHP `bytes`: its
/// frames in order, a whole number of times its canvas
/// (`render::interface_picture`). None without one.
pub fn picture_of(bytes: &[u8]) -> Option<Vec<u8>> {
    Some(copy_of(frame_hash(0, 0, bytes), "png")?.1)
}

/// The pack's HD copy of the menu movie whose file is `bytes`: the same
/// pictures at the same rate, larger (docs/en/webm-movies.md has the format).
/// None without one.
pub fn movie(bytes: &[u8]) -> Option<MovieMedia> {
    let hash = frame_hash(0, 0, bytes);
    REPLACEMENTS.iter().find_map(|format| {
        let (path, file) = copy_of(hash, format.extension())?;
        format
            .open(&file)
            .inspect_err(|err| log::warn!("HD art: skipping {}: {err}", path.display()))
            .ok()
    })
}

/// Write `picture` and its line of the manifest to `dump`, unless the pack has
/// it or an earlier page wrote it.
fn dump_picture(dump: &std::path::Path, hash: u64, page: &str, picture: &Packed) {
    use std::io::Write;
    let stem = format!("{hash:016x}");
    let _ = std::fs::create_dir_all(dump);
    let path = dump.join(format!("{stem}.rgba"));
    if picture_path(hash).is_some() || path.exists() {
        return;
    }
    let [width, height] = picture.size;
    let mut bytes = Vec::with_capacity(4 + picture.rgba.len());
    bytes.extend_from_slice(&(width as u16).to_le_bytes());
    bytes.extend_from_slice(&(height as u16).to_le_bytes());
    bytes.extend_from_slice(picture.rgba);
    let _ = std::fs::write(path, bytes);
    if let Ok(mut manifest) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dump.join("manifest.tsv"))
    {
        let _ = writeln!(
            manifest,
            "{stem}\t{page}\t{}\t{width}\t{height}",
            picture.name
        );
    }
}

/// Where each of `to` output pixels takes its value from among `from` source
/// pixels: the first one and the weights from there on, a windowed sinc as
/// wide as an output pixel.
fn kernel(from: u32, to: u32) -> Vec<(usize, Vec<f32>)> {
    let step = from as f32 / to as f32;
    let wide = step.max(1.0);
    let sinc = |x: f32| {
        let x = x * std::f32::consts::PI;
        if x.abs() < 1e-4 { 1.0 } else { x.sin() / x }
    };
    (0..to)
        .map(|at| {
            let middle = (at as f32 + 0.5) * step;
            let first = ((middle - LOBES * wide).floor().max(0.0)) as usize;
            let last = ((middle + LOBES * wide).ceil() as usize).min(from as usize);
            let mut weights: Vec<f32> = (first..last)
                .map(|source| {
                    let x = (source as f32 + 0.5 - middle) / wide;
                    if x.abs() < LOBES {
                        sinc(x) * sinc(x / LOBES)
                    } else {
                        0.0
                    }
                })
                .collect();
            let sum: f32 = weights.iter().sum();
            for weight in &mut weights {
                *weight /= sum;
            }
            (first, weights)
        })
        .collect()
}

/// `picture` (`from` pixels of encoded RGBA) at `to` pixels, its colours
/// weighed by their coverage.
fn resample(picture: &[u8], from: [u32; 2], to: [u32; 2]) -> Vec<u8> {
    let (across, down) = (from[0] as usize, to[1] as usize);
    // Down first: whole rows at a time, and the fewer for it to go across.
    let mut rows = vec![0.0f32; across * down * 4];
    let mut lines: Vec<Vec<(usize, f32)>> = vec![Vec::new(); from[1] as usize];
    for (out, (first, weights)) in kernel(from[1], to[1]).into_iter().enumerate() {
        for (offset, weight) in weights.into_iter().enumerate() {
            lines[first + offset].push((out, weight));
        }
    }
    let mut line = vec![0.0f32; across * 4];
    for (source, uses) in picture.chunks_exact(across * 4).zip(lines) {
        for (texel, out) in source.chunks_exact(4).zip(line.chunks_exact_mut(4)) {
            let alpha = f32::from(texel[3]) / 255.0;
            for channel in 0..3 {
                out[channel] = f32::from(texel[channel]) * alpha;
            }
            out[3] = f32::from(texel[3]);
        }
        for (out, weight) in uses {
            let target = &mut rows[out * across * 4..(out + 1) * across * 4];
            for (sum, value) in target.iter_mut().zip(&line) {
                *sum += value * weight;
            }
        }
    }
    let columns = kernel(from[0], to[0]);
    let mut out = Vec::with_capacity((to[0] * to[1] * 4) as usize);
    for row in rows.chunks_exact(across * 4) {
        for (first, weights) in &columns {
            let mut sum = [0.0f32; 4];
            for (texel, weight) in row[first * 4..].chunks_exact(4).zip(weights) {
                for (sum, value) in sum.iter_mut().zip(texel) {
                    *sum += value * weight;
                }
            }
            let alpha = sum[3].clamp(0.0, 255.0);
            let cover = (alpha / 255.0).max(1e-3);
            for value in &sum[..3] {
                out.push((value / cover).round().clamp(0.0, 255.0) as u8);
            }
            out.push(alpha.round() as u8);
        }
    }
    out
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    /// A picture shrunk keeps its flat colours, its coverage and an edge
    /// between two colours in its place.
    #[test]
    fn a_resampled_picture_keeps_its_colours_and_edges() {
        let (red, clear) = ([200u8, 40, 10, 255], [0u8; 4]);
        let from = [40, 20];
        let picture: Vec<u8> = (0..from[0] * from[1])
            .flat_map(|at| if at % from[0] < 20 { red } else { clear })
            .collect();
        let to = [18, 9];
        let small = resample(&picture, from, to);
        assert_eq!(small.len(), (to[0] * to[1] * 4) as usize);
        for y in 0..to[1] {
            for x in 0..to[0] {
                let at = ((y * to[0] + x) * 4) as usize;
                let texel = &small[at..at + 4];
                match x {
                    0..=5 => assert!(texel[3] > 235, "{x}: {texel:?}"),
                    12.. => assert!(texel[3] < 20, "{x}: {texel:?}"),
                    _ => {}
                }
                // No colour of the clear part comes into the edge.
                if texel[3] > 60 {
                    let far = texel[..3].iter().zip(&red).map(|(a, b)| a.abs_diff(*b));
                    assert!(far.max() <= Some(3), "{x}: {texel:?}");
                }
            }
        }
        // At its own size it is itself.
        assert_eq!(resample(&picture, from, from), picture);
    }

    /// A shell's own art gets a twin, a page with a larger picture on it none.
    #[test]
    fn only_the_originals_art_gets_a_twin() {
        let page = |sizes: &[[u32; 2]]| {
            let packed = |&size: &[u32; 2]| Packed {
                name: "",
                size,
                rgba: &[],
                origin: [0, 0],
            };
            already_large(&sizes.iter().map(packed).collect::<Vec<_>>())
        };
        assert!(!page(&[[800, 600], [32, 32]]));
        assert!(!page(&[[856, 736]]));
        assert!(page(&[[32, 32], [1448, 1086]]));
    }

    /// Pictures side by side on the page keep apart on the twin at any scale,
    /// and each takes the texels the shader reads for it.
    #[test]
    fn pictures_keep_apart_on_the_twin() {
        let at = |origin: [u32; 2], size: [u32; 2]| Picture {
            hash: 0,
            rgba: Arc::default(),
            origin,
            size,
        };
        // Two pixels apart, as the shelf packer lays them.
        let (left, right) = (at([3, 7], [18, 22]), at([23, 7], [1, 1]));
        for percent in (105..400).step_by(7) {
            let scale = percent as f32 / 100.0;
            let ((a, size), (b, small)) = (left.place(scale), right.place(scale));
            assert!(a[0] + size[0] < b[0], "at {scale}");
            assert!(small.iter().all(|side| *side >= 1));
            for axis in 0..2 {
                let drawn = (left.size[axis] as f32 * scale).round() as i32;
                assert!((size[axis] as i32 - drawn).abs() <= 1, "at {scale}");
            }
        }
    }
}
