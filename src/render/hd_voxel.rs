//! HD pictures of voxel units: one picture for each of the 32 headings.
//!
//! VERA-only presentation extension, part of HD art (`render::hd_switch`,
//! docs/en/hd-art.md "Voxel pictures"). While the camera is at zoom 1 or in
//! (`hd_art::HD_MIN_ZOOM`) with HD art on, a level voxel body is drawn from
//! the pack's `voxels/<hash>.png` in place of its voxel raster, and the
//! turret and barrel on it from one picture of both
//! (`app::presentation::instances::hd_units`). The simulation, the shadow,
//! the light and the depth stay the voxel's. A tilted unit keeps its voxel
//! rasters, as does every unit until all its pictures are ready.
//!
//! The picture is an APNG (or animated WebP) of [`HEADINGS`] frames (or a
//! positive multiple of [`HEADINGS`] for multi-frame HVA animations, with each
//! animation frame holding [`HEADINGS`] headings in order) at [`SCALE`] pixels
//! a game pixel, its centre on the voxel's draw point, with an optional
//! `<hash>.mask.png` as a declared picture's (`render::picture_atlas`: red
//! marks house colour). The hash is FNV-1a 64 of the VXL file, or of the
//! turret's and then the barrel's, so a picture only replaces the model it was
//! drawn for.
//! One reader thread opens the files and finds each frame's drawn rectangle;
//! the frames then stream onto HD pages of the sprite atlas as declared
//! pictures' do (`render::picture_stream`), in a pool of their own. Nothing
//! reaches `sim/`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use smol_str::SmolStr;

use super::batch::{BatchRenderer, BatchTexture};
use super::picture_atlas::{
    GamePictureFrames, HdSource, PICTURE_HOUSE, PictureBytes, PictureFile, PictureFrameId,
};
use super::picture_stream::PictureStream;
use super::sprite_atlas::{ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey};
use crate::assets::mix_archive::SharedBytes;
use crate::assets::picture_file::PictureHeader;
use crate::rules::house_colors::HouseColorIndex;

/// The voxel facing steps (`vxl_raster::voxel_facing_step`), and the frames
/// of a picture.
pub const HEADINGS: usize = 32;

/// A picture's pixels per game pixel on each axis.
const SCALE: u32 = 4;

/// A picture's game pixels per side at most.
const MAX_SIDE: u32 = 256;

/// An HD page's mip levels: 4x and 2x. The pictures draw only at zoom 1 or
/// above (`hd_art::HD_MIN_ZOOM`), where a target pixel spans at most two
/// texels of the 2x level, so linear filtering still reads them all. With
/// the 1x level of a declared picture's pages, the zooms just above 1 would
/// magnify that level and look blurred.
const PAGE_LEVELS: u32 = 2;

/// The HD pages' byte budget, about two models a page. Half on a phone or
/// tablet, whose memory the whole app shares
/// (`picture_stream::DEFAULT_BUDGET_MB`).
#[cfg(not(target_os = "android"))]
const PAGE_BUDGET: u64 = 512 << 20;
#[cfg(target_os = "android")]
const PAGE_BUDGET: u64 = 256 << 20;

/// The picture frame of voxel facing `step`: frame 0 points up the screen
/// and each next one is a step clockwise. Facing step 0 (north) points to
/// the upper right, four steps after up.
fn frame_of_step(step: u8) -> usize {
    (usize::from(step) + 4) % HEADINGS
}

/// The VXL images one picture stands for, without the extension: a body, or
/// a turret and its barrel; the second is empty without one.
pub type Parts = [SmolStr; 2];

/// FNV-1a 64 of the bytes of VXL `files`, one after another.
fn vxl_hash<'a>(files: impl IntoIterator<Item = &'a [u8]>) -> u64 {
    files
        .into_iter()
        .flatten()
        .fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

/// A model's picture as the reader found it: its file, and each frame's
/// drawn rectangle (origin, size) in game pixels, None for an empty one.
struct Found {
    source: HdSource,
    frames: Vec<Option<([u32; 2], [u32; 2])>>,
}

/// One finished look: the VXL images, their picture's name, and what was
/// found (None without a usable picture).
struct Looked {
    parts: Parts,
    name: String,
    found: Option<Found>,
}

/// Look for the picture of VXL images `parts`, whose files are `files`, in
/// `dir`.
fn look(dir: &Path, parts: Parts, files: &[SharedBytes]) -> Looked {
    let name = format!("{:016x}", vxl_hash(files.iter().map(|file| &**file)));
    let images = parts.join(" ");
    let images = images.trim_end();
    let found = match read(dir, &name) {
        Ok(Some(found)) => Some(found),
        Ok(None) => {
            log::info!("HD art: no picture of {images} (voxels/{name}.png)");
            None
        }
        Err(problem) => {
            log::warn!("HD art: voxels/{name}.png ({images}) is not used: {problem}");
            None
        }
    };
    Looked { parts, name, found }
}

const MAX_HD_VOXEL_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// Picture `name` in `dir`; None when there is none.
fn read(dir: &Path, name: &str) -> Result<Option<Found>, String> {
    let file = |stem: &str| -> Option<SharedBytes> {
        ["png", "webp"].iter().find_map(|extension| {
            let bytes = crate::util::content_crypt::read_bounded(
                &dir.join(format!("{stem}.{extension}")),
                MAX_HD_VOXEL_FILE_BYTES,
            )
            .ok()?;
            Some(Arc::<[u8]>::from(bytes).into())
        })
    };
    let Some(picture) = file(name) else {
        return Ok(None);
    };
    let header = PictureHeader::read(&picture).map_err(|error| error.to_string())?;
    let size = [header.width, header.height];
    let canvas = size.map(|side| side / SCALE);
    let total = header.frames as usize;
    if total == 0
        || total % HEADINGS != 0
        || total > usize::from(u16::MAX)
        || canvas.map(|side| side * SCALE) != size
        || canvas.iter().any(|&side| side == 0 || side > MAX_SIDE)
    {
        return Err(format!(
            "{}x{} with {} frames; it must have a positive multiple of {HEADINGS} (up to {}), its sides multiples of {SCALE} up to {}",
            size[0],
            size[1],
            header.frames,
            u16::MAX,
            MAX_SIDE * SCALE
        ));
    }
    let bytes = PictureBytes {
        picture,
        mask: file(&format!("{name}.mask")),
    };
    let frames = GamePictureFrames::stream(bytes, Some(canvas)).map_err(|e| e.to_string())?;
    let Some(source) = frames.hd_source() else {
        return Ok(None);
    };
    let frames = (0..total).map(|frame| frames.drawn_rect(frame));
    Ok(Some(Found {
        source,
        frames: frames.collect(),
    }))
}

/// A thread that looks for pictures. Dropping it ends the thread once its
/// current picture is read.
struct Reader {
    jobs: Sender<(Parts, Vec<SharedBytes>)>,
    finished: Receiver<Looked>,
}

impl Reader {
    /// None where no thread runs (a browser build, or a failed spawn).
    fn spawn(dir: &Path) -> Option<Self> {
        let (jobs, queue) = channel::<(Parts, Vec<SharedBytes>)>();
        let (sender, finished) = channel();
        let dir = dir.to_owned();
        std::thread::Builder::new()
            .name("HD voxel reader".to_owned())
            .spawn(move || {
                while let Ok((parts, files)) = queue.recv() {
                    if sender.send(look(&dir, parts, &files)).is_err() {
                        return;
                    }
                }
            })
            .ok()?;
        Some(Self { jobs, finished })
    }
}

/// The pack's voxel pictures a match has drawn. Owned by the sprite atlas,
/// whose pages they stream onto.
pub struct HdVoxels {
    dir: PathBuf,
    /// VXL images → their model in `models`; None while it is being looked
    /// for and when it has no picture.
    parts: HashMap<Parts, Option<usize>>,
    /// Each model's frame keys, None for an empty frame.
    models: Vec<Vec<Option<ShpSpriteKey>>>,
    /// Images drawn and not yet looked for.
    demand: Mutex<HashSet<Parts>>,
    reader: Option<Mutex<Reader>>,
    /// Each key's placement; only its HD entry in `stream` is ever drawn.
    entries: HashMap<ShpSpriteKey, ShpSpriteEntry>,
    stream: PictureStream,
    active: bool,
}

impl HdVoxels {
    /// The pack's pictures, or None for a pack without a `voxels` folder.
    pub fn open() -> Option<Self> {
        let dir = super::hd_art::pack_subdir("voxels").filter(|dir| dir.is_dir())?;
        Some(Self::new(dir))
    }

    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            parts: HashMap::new(),
            models: Vec::new(),
            demand: Mutex::default(),
            reader: None,
            entries: HashMap::new(),
            stream: PictureStream::with_limits(PAGE_BUDGET, PAGE_LEVELS),
            active: false,
        }
    }

    /// The pictures of VXL images `parts` while they are drawn, for
    /// [`Self::entry`]; images not looked for yet are remembered for the
    /// next [`Self::frame`].
    pub fn model(&self, parts: Parts) -> Option<usize> {
        if !self.active {
            return None;
        }
        if let Some(model) = self.parts.get(&parts) {
            return *model;
        }
        self.demand
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(parts);
        None
    }

    /// `model`'s picture at voxel facing `step` and HVA `anim_frame` in
    /// `house`'s colour, once it is on an HD page: placed from the voxel's
    /// draw point. A 32-frame picture reuses its single animation frame; a
    /// `32 * N`-frame picture cycles across its `N` animation frames.
    pub fn entry(
        &self,
        model: usize,
        step: u8,
        anim_frame: u32,
        house: HouseColorIndex,
    ) -> Option<ShpSpriteEntry> {
        let keys = self.models.get(model)?;
        let anim_frames = keys.len() / HEADINGS;
        let idx = (anim_frame as usize % anim_frames) * HEADINGS + frame_of_step(step);
        let key = keys.get(idx)?.as_ref()?;
        Some(ShpSpriteEntry {
            custom_palette: false,
            source_palette: PICTURE_HOUSE | u32::from(house.0),
            ..*self.stream.entry(key)?
        })
    }

    /// The frame's hook, before the world's instances are built: while `on`,
    /// look for the pictures of the images drawn since the last call (`vxl`
    /// gives an image's VXL file), take the finished looks and stream their
    /// frames onto HD pages (`pages` and `picture_pages` are the atlas's).
    /// Returns whether a picture was added.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<BatchTexture>,
        picture_pages: &mut HashSet<usize>,
        on: bool,
        vxl: impl Fn(&str) -> Option<SharedBytes>,
    ) -> bool {
        self.active = on;
        let mut added = false;
        if on {
            let max_side = device.limits().max_texture_dimension_2d;
            for looked in self.look_for_demand(vxl) {
                added |= self.add(looked, max_side);
            }
        }
        // `on` already holds the camera's zoom (`hd_art::twins_on`).
        self.stream.frame(
            device,
            queue,
            batch,
            pages,
            picture_pages,
            &self.entries,
            on,
        );
        added
    }

    /// Hand the images drawn since the last call to the reader; the looks
    /// finished since then. A capture looks at once (`hd_art::read_at_once`).
    fn look_for_demand(&mut self, vxl: impl Fn(&str) -> Option<SharedBytes>) -> Vec<Looked> {
        let demand =
            std::mem::take(&mut *self.demand.lock().unwrap_or_else(PoisonError::into_inner));
        let mut finished = Vec::new();
        for parts in demand {
            if self.parts.contains_key(&parts) {
                continue;
            }
            self.parts.insert(parts.clone(), None);
            let images = parts.iter().filter(|image| !image.is_empty());
            let Some(files) = images.map(|image| vxl(image)).collect::<Option<Vec<_>>>() else {
                continue;
            };
            if super::hd_art::read_at_once() {
                finished.push(look(&self.dir, parts, &files));
                continue;
            }
            if self.reader.is_none() {
                self.reader = Reader::spawn(&self.dir).map(Mutex::new);
            }
            if let Some(reader) = &mut self.reader {
                let reader = reader.get_mut().unwrap_or_else(PoisonError::into_inner);
                let _ = reader.jobs.send((parts, files));
            }
        }
        if let Some(reader) = &mut self.reader {
            let reader = reader.get_mut().unwrap_or_else(PoisonError::into_inner);
            finished.extend(reader.finished.try_iter());
        }
        finished
    }

    /// Take a finished look; whether it found a picture.
    fn add(&mut self, looked: Looked, max_side: u32) -> bool {
        let Some(found) = looked.found else {
            return false;
        };
        let canvas = found.source.canvas;
        let file: PictureFile = (
            format!("voxels/{}", looked.name),
            Some(canvas.map(|side| side as i32)),
        );
        self.stream
            .add_whole_file(file.clone(), found.source, max_side);
        let mut keys = Vec::with_capacity(found.frames.len());
        for (frame, drawn) in found.frames.into_iter().enumerate() {
            let Some((origin, size)) = drawn else {
                keys.push(None);
                continue;
            };
            let id = PictureFrameId {
                file: file.0.clone(),
                size: file.1,
                frame,
                deferred: true,
            };
            let key = ShpSpriteKey {
                palette_context: ShpPaletteContext::GlobalAnim,
                type_id: looked.name.as_str().into(),
                facing: 0,
                frame: frame as u16,
                house_color: HouseColorIndex(0),
            };
            let entry = ShpSpriteEntry {
                custom_palette: false,
                uv_origin: [0.0; 2],
                uv_size: [0.0; 2],
                pixel_size: size.map(|side| side as f32),
                offset_x: origin[0] as f32 - (canvas[0] / 2) as f32,
                offset_y: origin[1] as f32 - (canvas[1] / 2) as f32,
                canvas_rect: [0.0; 4],
                extended: false,
                page: 0,
                source_palette: PICTURE_HOUSE,
            };
            self.stream.add_frame(&id, origin, size);
            self.stream.add_key(&key, &id, &entry);
            self.entries.insert(key.clone(), entry);
            keys.push(Some(key));
        }
        self.parts.insert(looked.parts, Some(self.models.len()));
        self.models.push(keys);
        true
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    fn parts(body: &str) -> Parts {
        [body.into(), SmolStr::default()]
    }

    fn file(bytes: &[u8]) -> SharedBytes {
        Arc::<[u8]>::from(bytes).into()
    }

    /// An 8x8 game pixel picture whose frame n draws game pixel (n % 8, 0).
    fn write_picture(dir: &Path, vxl: &[u8], frames: usize) {
        std::fs::create_dir_all(dir).unwrap();
        let frames: Vec<Vec<u8>> = (0..frames)
            .map(|frame| {
                let mut rgba = vec![0; 32 * 32 * 4];
                for y in 0..4 {
                    for x in 0..4 {
                        let at = (y * 32 + (frame % 8) * 4 + x) * 4;
                        rgba[at..at + 4].copy_from_slice(&[frame as u8, 9, 9, 255]);
                    }
                }
                rgba
            })
            .collect();
        let bytes = crate::assets::picture_file::encode_frames(32, 32, &frames).unwrap();
        std::fs::write(dir.join(format!("{:016x}.png", vxl_hash([vxl]))), bytes).unwrap();
    }

    /// A model's picture is the one named by its VXL file's hash, with one
    /// frame a heading, each placed from the middle of the picture; another
    /// VXL finds none, and a picture with other frames is refused.
    #[test]
    fn a_picture_belongs_to_one_vxl_and_has_a_frame_a_heading() {
        let dir = std::env::temp_dir().join(format!("vera-hd-voxel-{}", std::process::id()));
        write_picture(&dir, b"a tank", HEADINGS);
        write_picture(&dir, b"eight", 8);

        let look = |image, vxl: &[&[u8]]| {
            let files: Vec<_> = vxl.iter().map(|&vxl| file(vxl)).collect();
            super::look(&dir, parts(image), &files)
        };
        assert!(look("OTHER", &[b"another"]).found.is_none());
        assert!(look("EIGHT", &[b"eight"]).found.is_none());
        // A turret and its barrel are named by both files, in that order.
        assert!(look("GUN", &[b"a ", b"tank"]).found.is_some());
        assert!(look("GUN", &[b"a "]).found.is_none());
        assert!(look("GUN", &[b"tank", b"a "]).found.is_none());
        let mut voxels = HdVoxels::new(dir.clone());
        assert!(voxels.add(look("TANK", &[b"a tank"]), 2048));
        voxels.active = true;
        assert_eq!(voxels.model(parts("TANK")), Some(0));
        // Step 28 points up the screen, step 0 (north) to the upper right.
        for (step, frame) in [(28, 0), (0, 4), (27, 31)] {
            let key = voxels.models[0][frame_of_step(step)].as_ref().unwrap();
            assert_eq!(key.frame, frame);
        }
        let key = voxels.models[0][frame_of_step(0)].as_ref().unwrap();
        let entry = voxels.entries[key];
        assert_eq!([entry.offset_x, entry.offset_y], [0.0, -4.0]);
        assert_eq!(entry.pixel_size, [1.0, 1.0]);
        // Not on a page yet: the voxel draws.
        assert!(voxels.entry(0, 0, 0, HouseColorIndex(3)).is_none());
        assert!(voxels.entry(0, 0, 1, HouseColorIndex(3)).is_none());

        // Multi-frame animated pictures (a multiple of 32 frames) are accepted
        // and indexed by `(anim_frame % anim_frames) * HEADINGS + heading`.
        write_picture(&dir, b"rotor", HEADINGS * 2);
        write_picture(&dir, b"bad40", HEADINGS + 8);
        assert!(look("BAD40", &[b"bad40"]).found.is_none());
        assert!(voxels.add(look("ROTOR", &[b"rotor"]), 2048));
        assert_eq!(voxels.model(parts("ROTOR")), Some(1));
        assert_eq!(voxels.models[1].len(), HEADINGS * 2);
        assert_eq!(
            voxels.models[1][frame_of_step(0)].as_ref().unwrap().frame,
            4
        );
        assert_eq!(
            voxels.models[1][HEADINGS + frame_of_step(0)]
                .as_ref()
                .unwrap()
                .frame,
            (HEADINGS + 4) as u16
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The pages end at the 2x level, so no zoom above 1 magnifies a level
    /// of game pixels; a declared picture's pages keep theirs.
    #[test]
    fn the_pages_have_no_game_pixel_level() {
        let voxels = HdVoxels::new(PathBuf::from("none"));
        assert_eq!(SCALE >> (voxels.stream.levels(SCALE) - 1), 2);
        let pictures = PictureStream::default();
        assert_eq!(
            pictures.levels(SCALE),
            super::super::picture_atlas::page_levels(SCALE)
        );
    }
}
