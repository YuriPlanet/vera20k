//! VERA-only (RFC 0001 appendix 7.10 `Art`): the picture files the client
//! modules' nodes and the map's `[VeraUI]` parts name, drawn as the file
//! shows them.
//!
//! An `Art` that names a PNG, an APNG or a WebP ([`is_picture_name`]) is
//! not an interface SHP or PCX: no palette, light, house colour or coverage
//! rule touches it. Its frames, composited as a viewer shows them
//! (`picture_file::FrameStream`), are the texture: straight RGBA, drawn at
//! their own size, partly covered pixels partly covered. An image drawn in
//! an editor looks the same in the game.
//!
//! An APNG or an animated WebP plays as a browser plays it: each frame for
//! the time its file gives (10 ms or less: 100 ms), from the first again
//! after the last. A node plays it by its [`ArtPlay`] (`ArtSpeed`,
//! `ArtLoop`, `ArtFrame`) on the interface's clock; anything else that
//! names it plays it from the clock's start. A frame the same as the one
//! before takes no room of its own.
//!
//! Each name is looked for once, the first time a frame names it, found or
//! not, through the interface's art lookup (the mod's files first, then the
//! game's: `shell_ui_style_assets::ui_art_candidates`), and for a `.png` its
//! WebP twin (`picture_file::find_picture`). The pictures are placed on
//! sheets, textures [`SHEET_SIDE`] texels square (or the device's limit),
//! shelf by shelf; one larger than a sheet has a sheet of its own. A new
//! picture is written into free texels of its sheet: nothing already there
//! is uploaded again. The sheets hold [`SHEET_BYTES_MAX`] at most; a picture
//! past that is not drawn.
//!
//! A button's picture may have a picture for each of its looks beside it:
//! `NAME.hover.png`, `NAME.pressed.png` and `NAME.disabled.png` for
//! `NAME.png` ([`ButtonLook`]), each the picture's size. A button in that
//! look shows it as it is, where it would otherwise show its picture
//! brightened, darkened or dimmed.
//!
//! The pictures only draw: nothing here reaches the simulation or its hash,
//! and players may have different files.

use std::collections::HashMap;

use crate::assets::asset_manager::AssetManager;
use crate::assets::picture_file::{FrameStream, PictureError, find_picture};
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::gpu::GpuContext;
use crate::render::sidebar_chrome::SidebarChromeEntry;

/// A sheet's side in texels, where the device allows it.
pub const SHEET_SIDE: u32 = 2048;
/// The longest side a picture may have: the interface art's
/// (`shell_ui_style_assets`, `MAX_UI_ART_DIMENSION`).
const PICTURE_SIDE_MAX: u32 = 4096;
/// The bytes the sheets take at most.
pub const SHEET_BYTES_MAX: u64 = 128 << 20;
/// Empty texels right of and under every picture on a sheet.
const GAP: u32 = 2;
/// The frames of an animation that play at most.
pub const FRAMES_MAX: usize = 1024;
/// The decoded bytes one animation's frames may take at most (each frame
/// its canvas): past them it plays the frames within.
pub const ANIMATION_BYTES_MAX: u64 = 64 << 20;
/// The fastest an animation plays, in percent of its file's speed.
pub const SPEED_MAX: u32 = 1000;

/// Whether `name` names a picture file (`.png` or `.webp`, in any case)
/// rather than an SHP or a PCX.
pub fn is_picture_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        extension.eq_ignore_ascii_case("png") || extension.eq_ignore_ascii_case("webp")
    })
}

/// Where a picture is drawn from: its sheet, and its part of it.
#[derive(Clone, Copy, Debug)]
pub struct SheetPart {
    pub sheet: u16,
    pub entry: SidebarChromeEntry,
}

/// A button's look that has a picture of its own beside the button's
/// picture, named with its [`ButtonLook::suffix`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonLook {
    Hovered,
    Pressed,
    Disabled,
}

impl ButtonLook {
    const ALL: [Self; 3] = [Self::Hovered, Self::Pressed, Self::Disabled];

    /// What `NAME.png`'s picture for this look adds to its name:
    /// `NAME.hover.png`.
    fn suffix(self) -> &'static str {
        match self {
            Self::Hovered => "hover",
            Self::Pressed => "pressed",
            Self::Disabled => "disabled",
        }
    }
}

/// A picture found: where each frame is drawn from, when each plays, and
/// its looks' pictures ([`ButtonLook::ALL`]'s order) where they are beside
/// it.
#[derive(Clone, Debug)]
struct Found {
    /// At least one: the first frame, which a still picture alone has.
    frames: Vec<SheetPart>,
    timeline: Timeline,
    looks: [Option<SheetPart>; 3],
}

/// One picture file placed: its size, frames and their timeline.
struct Loaded {
    size: [u32; 2],
    frames: Vec<SheetPart>,
    timeline: Timeline,
}

/// When each frame of an animation starts and how long all of them play,
/// in milliseconds; empty for a still picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline {
    starts: Vec<u64>,
    total: u64,
}

impl Timeline {
    /// The timeline of frames shown `delays` milliseconds each.
    fn of(delays: &[u32]) -> Self {
        let mut total = 0u64;
        let starts = delays
            .iter()
            .map(|delay| {
                let start = total;
                total += u64::from(*delay);
                start
            })
            .collect();
        Self { starts, total }
    }

    /// How long the frames play, once each; 0 for a still picture.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// When frame `frame` starts; 0 for a frame it does not have.
    pub fn start(&self, frame: usize) -> u64 {
        self.starts.get(frame).copied().unwrap_or(0)
    }

    /// The frame shown `position` milliseconds into playing: from the first
    /// again after the last when `looped`, else the last held.
    pub fn frame_at(&self, position: u64, looped: bool) -> usize {
        if self.total == 0 {
            return 0;
        }
        let at = if looped {
            position % self.total
        } else {
            position.min(self.total - 1)
        };
        self.starts
            .partition_point(|start| *start <= at)
            .saturating_sub(1)
    }

    /// Whether playing once has shown its last frame for its time by
    /// `position`.
    pub fn ended(&self, position: u64, looped: bool) -> bool {
        !looped && self.total > 0 && position >= self.total
    }
}

/// How a picture sits on its node (appendix 7.10 `ArtFit`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArtFit {
    /// At its own size from the node's corner, however large the node is.
    #[default]
    Own = 0,
    /// Over the whole node, stretched or shrunk to it.
    Stretch = 1,
    /// At its own size, cut where the node ends.
    Cut = 2,
}

impl ArtFit {
    /// What a node `node` pixels large shows of a picture `size` pixels
    /// large that is `uv` of its texture: the size it draws at and its part
    /// of the texture. `None` for none of it, on a node of no size.
    pub fn shown(self, node: [i32; 2], size: [f32; 2], uv: [f32; 2]) -> Option<([f32; 2], [f32; 2])> {
        if self == Self::Own {
            return Some((size, uv));
        }
        if node.iter().any(|&side| side < 1) {
            return None;
        }
        let node = node.map(|side| side as f32);
        if self == Self::Stretch {
            return Some((node, uv));
        }
        let cut = [node[0].min(size[0]), node[1].min(size[1])];
        let part = |at: usize| {
            if size[at] > 0.0 {
                uv[at] * cut[at] / size[at]
            } else {
                uv[at]
            }
        };
        Some((cut, [part(0), part(1)]))
    }
}

/// How a node plays its picture's animation (appendix 7.10 `ArtSpeed`,
/// `ArtLoop`, `ArtFrame`), on the interface's clock (milliseconds): a
/// position into the animation at a time, moving on at `speed`. Counted on
/// past the animation's end; [`Timeline::frame_at`] wraps or holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtPlay {
    /// Percent of the file's own speed, 0 to [`SPEED_MAX`]; 0 holds the
    /// frame.
    speed: u32,
    /// After the last frame, the first again (the default), or the last
    /// held.
    looped: bool,
    /// The position at `since`.
    at: u64,
    since: u64,
}

impl ArtPlay {
    /// Playing from the first frame at time `now`, at the file's speed,
    /// looped.
    pub fn from(now: u64) -> Self {
        Self {
            speed: 100,
            looped: true,
            at: 0,
            since: now,
        }
    }

    pub fn speed(&self) -> u32 {
        self.speed
    }

    pub fn looped(&self) -> bool {
        self.looped
    }

    /// The position at time `now`.
    pub fn position(&self, now: u64) -> u64 {
        let elapsed = now.saturating_sub(self.since);
        self.at + elapsed.saturating_mul(u64::from(self.speed)) / 100
    }

    /// Play on from `position` at time `now`.
    pub fn seek(&mut self, position: u64, now: u64) {
        self.at = position;
        self.since = now;
    }

    /// Play on at `speed` (clamped to 0 to [`SPEED_MAX`]) from where it is
    /// at time `now`.
    pub fn set_speed(&mut self, speed: i64, now: u64) {
        self.seek(self.position(now), now);
        self.speed = speed.clamp(0, i64::from(SPEED_MAX)) as u32;
    }

    /// Loop or play once from time `now`. Turning the loop off finishes
    /// the current round of `timeline`, not the rounds already played.
    pub fn set_looped(&mut self, looped: bool, timeline: Option<&Timeline>, now: u64) {
        let position = self.position(now);
        let total = timeline.map_or(0, Timeline::total);
        let position = if self.looped && !looped && total > 0 {
            position % total
        } else {
            position
        };
        self.seek(position, now);
        self.looped = looped;
    }
}

/// How large the sheets and pictures may be: the constants above and the
/// device's texture limit.
#[derive(Clone, Copy, Debug)]
struct Limits {
    sheet_side: u32,
    picture_side: u32,
    sheet_bytes: u64,
    animation_bytes: u64,
}

impl Limits {
    fn of_device(max_texture: u32) -> Self {
        Self {
            sheet_side: SHEET_SIDE.min(max_texture),
            picture_side: PICTURE_SIDE_MAX.min(max_texture),
            sheet_bytes: SHEET_BYTES_MAX,
            animation_bytes: ANIMATION_BYTES_MAX,
        }
    }
}

/// One picture's pixels, to be written on `sheet` at `origin`.
struct Write {
    sheet: u16,
    origin: [u32; 2],
    size: [u32; 2],
    rgba: Vec<u8>,
}

/// One sheet: what is placed on it, and its texture once made.
struct Sheet {
    shelves: Shelves,
    texture: Option<(wgpu::Texture, BatchTexture)>,
}

/// The picture files client nodes name, by name: see the module.
#[derive(Default)]
pub struct UiPictures {
    /// Every name asked for, in the order asked, with where it is drawn
    /// from: `None` for one not found or not drawn.
    known: Vec<(String, Option<Found>)>,
    /// `known`'s places by the name in ASCII lower case.
    index: HashMap<String, usize>,
    /// The names to look for again on the next ask: the textures were lost
    /// with their device ([`Self::forget`]).
    again: Vec<String>,
    sheets: Vec<Sheet>,
}

impl UiPictures {
    /// Find the `names` not asked for yet and write each picture found onto
    /// its sheet.
    pub fn ask(
        &mut self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
        names: impl IntoIterator<Item = String>,
    ) {
        let limits = Limits::of_device(gpu.device().limits().max_texture_dimension_2d);
        let writes = self.find(names, limits, |name| {
            crate::render::shell_ui_style_assets::ui_art_candidates(assets, name)
                .next()
                .map(|asset| asset.bytes)
        });
        if writes.is_empty() {
            return;
        }
        for sheet in &mut self.sheets {
            if sheet.texture.is_none() {
                let [width, height] = sheet.shelves.size;
                sheet.texture = Some(batch.create_blank_updatable_texture(
                    gpu.device(),
                    width,
                    height,
                    wgpu::FilterMode::Nearest,
                ));
            }
        }
        let queue = gpu.queue();
        for write in writes {
            let Some((texture, _)) = self
                .sheets
                .get(usize::from(write.sheet))
                .and_then(|sheet| sheet.texture.as_ref())
            else {
                continue;
            };
            let [width, height] = write.size;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: write.origin[0],
                        y: write.origin[1],
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &write.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    /// Where picture `name` is drawn from, without regard to capitals;
    /// `None` when it was not found, could not be drawn or was never named.
    pub fn picture(&self, name: &str) -> Option<SheetPart> {
        self.found(name)?.frames.first().copied()
    }

    /// Picture `name`'s frame as `play` shows it at time `now` (`None`:
    /// playing from the clock's start); its first for a still picture.
    pub fn shown(&self, name: &str, play: Option<&ArtPlay>, now: u64) -> Option<SheetPart> {
        let found = self.found(name)?;
        let play = play.copied().unwrap_or(ArtPlay::from(0));
        let frame = found.timeline.frame_at(play.position(now), play.looped);
        found.frames.get(frame).or(found.frames.first()).copied()
    }

    /// Picture `name`'s frames: 1 for a still picture, 0 when it was not
    /// found or not drawn.
    pub fn frame_count(&self, name: &str) -> usize {
        self.found(name).map_or(0, |found| found.frames.len())
    }

    /// Picture `name`'s timeline, when it is found.
    pub fn timeline(&self, name: &str) -> Option<&Timeline> {
        Some(&self.found(name)?.timeline)
    }

    /// Whether any picture found is an animation.
    pub fn animates(&self) -> bool {
        self.known
            .iter()
            .any(|(_, found)| found.as_ref().is_some_and(|found| found.timeline.total > 0))
    }

    /// Picture `name`'s picture for button look `look`, when one is beside
    /// it.
    pub fn look(&self, name: &str, look: ButtonLook) -> Option<SheetPart> {
        let at = ButtonLook::ALL.iter().position(|of| *of == look)?;
        self.found(name)?.looks[at]
    }

    fn found(&self, name: &str) -> Option<&Found> {
        let at = *self.index.get(&name.to_ascii_lowercase())?;
        self.known.get(at)?.1.as_ref()
    }

    /// Picture `name`'s size in pixels: [`Self::picture`]'s.
    pub fn size(&self, name: &str) -> Option<[u32; 2]> {
        let pixels = self.picture(name)?.entry.pixel_size;
        Some(pixels.map(|side| side as u32))
    }

    /// Whether names wait to be looked for again ([`Self::forget`]): the
    /// next [`Self::ask`] finds them even when nothing new is named.
    pub fn has_pending(&self) -> bool {
        !self.again.is_empty()
    }

    /// Sheet `sheet`'s texture, once a picture was written on it.
    pub fn sheet(&self, sheet: u16) -> Option<&BatchTexture> {
        let (_, texture) = self.sheets.get(usize::from(sheet))?.texture.as_ref()?;
        Some(texture)
    }

    /// Forget the textures, drawn on a device that is gone, and look for
    /// every name again on the next ask (`App::recover_graphics`).
    #[cfg_attr(
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
        allow(dead_code, reason = "the browser build alone loses its device")
    )]
    pub fn forget(&mut self) {
        let mut again = std::mem::take(&mut self.again);
        again.extend(std::mem::take(&mut self.known).into_iter().map(|(name, _)| name));
        *self = Self {
            again,
            ..Self::default()
        };
    }

    /// Pictures already found at the given places, for the tests of the
    /// code that draws them.
    /// Pictures already found at the given places, each with its looks'
    /// pictures ([`ButtonLook::ALL`]'s order), for the tests of the code
    /// that draws them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_known(known: &[(&str, SheetPart, [Option<SheetPart>; 3])]) -> Self {
        let mut pictures = Self::default();
        for (name, part, looks) in known {
            pictures
                .index
                .insert(name.to_ascii_lowercase(), pictures.known.len());
            let found = Found {
                frames: vec![*part],
                timeline: Timeline::default(),
                looks: *looks,
            };
            pictures.known.push(((*name).to_owned(), Some(found)));
        }
        pictures
    }

    /// An animation already found: `frames` shown `delays` milliseconds
    /// each, for the tests of the code that plays it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_animation(name: &str, frames: &[SheetPart], delays: &[u32]) -> Self {
        let mut pictures = Self::with_known(&[(name, frames[0], [None; 3])]);
        if let Some((_, Some(found))) = pictures.known.last_mut() {
            found.frames = frames.to_vec();
            found.timeline = Timeline::of(delays);
        }
        pictures
    }

    /// Look for the names not asked for yet through `lookup`, place each
    /// picture found on a sheet within `limits`, and give the pixels to
    /// write there.
    fn find<'a>(
        &mut self,
        names: impl IntoIterator<Item = String>,
        limits: Limits,
        lookup: impl Fn(&str) -> Option<&'a [u8]>,
    ) -> Vec<Write> {
        let mut writes = Vec::new();
        let names: Vec<String> = std::mem::take(&mut self.again)
            .into_iter()
            .chain(names)
            .collect();
        for name in names {
            let key = name.to_ascii_lowercase();
            if name.is_empty() || self.index.contains_key(&key) {
                continue;
            }
            let part = self.load(&name, limits, &lookup, &mut writes);
            self.index.insert(key, self.known.len());
            self.known.push((name, part));
        }
        writes
    }

    /// Picture `name` found, decoded and placed with its animation's frames
    /// and its looks' pictures, their pixels added to `writes`; `None`,
    /// logged, when it is not.
    fn load<'a>(
        &mut self,
        name: &str,
        limits: Limits,
        lookup: &impl Fn(&str) -> Option<&'a [u8]>,
        writes: &mut Vec<Write>,
    ) -> Option<Found> {
        let picture = self.load_one(name, None, true, limits, lookup, writes)?;
        let size = picture.size;
        let looks = ButtonLook::ALL.map(|look| {
            let (stem, extension) = name.rsplit_once('.')?;
            let beside = format!("{stem}.{}.{extension}", look.suffix());
            find_picture(&beside, lookup)?;
            let still = self.load_one(&beside, Some(size), false, limits, lookup, writes)?;
            still.frames.first().copied()
        });
        Some(Found {
            frames: picture.frames,
            timeline: picture.timeline,
            looks,
        })
    }

    /// One picture file `name` found, decoded and placed (its animation's
    /// frames when `animated`, else its first), its pixels added to
    /// `writes`; `None`, logged, when it is not, or is not `size` when one is
    /// asked for.
    fn load_one<'a>(
        &mut self,
        name: &str,
        size: Option<[u32; 2]>,
        animated: bool,
        limits: Limits,
        lookup: &impl Fn(&str) -> Option<&'a [u8]>,
        writes: &mut Vec<Write>,
    ) -> Option<Loaded> {
        let Some((found, bytes)) = find_picture(name, lookup) else {
            log::warn!("Art={name}: no such picture; the node shows none");
            return None;
        };
        match self.place_frames(bytes, size, animated, limits, writes) {
            Ok((loaded, note)) => {
                if let Some(note) = note {
                    log::warn!("Art={name}: {found}: {note}");
                }
                let [width, height] = loaded.size;
                let frames = loaded.frames.len();
                log::info!("Art={name} drawn from {found}: {width}x{height}, {frames} frame(s)");
                Some(loaded)
            }
            Err(problem) => {
                log::warn!("Art={name}: {found} cannot be drawn: {problem}; the node shows none");
                None
            }
        }
    }

    /// Picture file `bytes` decoded frame by frame (its first alone unless
    /// `animated`, at most [`FRAMES_MAX`]), each frame placed on a sheet and
    /// its pixels added to `writes`; a frame the same as the one before
    /// shares its place. With what to note about it: frames left out. Else,
    /// what is wrong with it: unreadable, too large, not `size`, or no room
    /// for its first frame. When a later frame finds no room it shows its
    /// first alone.
    fn place_frames(
        &mut self,
        bytes: &[u8],
        size: Option<[u32; 2]>,
        animated: bool,
        limits: Limits,
        writes: &mut Vec<Write>,
    ) -> Result<(Loaded, Option<String>), String> {
        let unreadable = |error: PictureError| format!("it is not readable ({error})");
        let mut stream = FrameStream::new(bytes).map_err(unreadable)?;
        let own = stream.size();
        let [width, height] = own;
        if width == 0 || height == 0 || width.max(height) > limits.picture_side {
            return Err(format!(
                "it is {width}x{height}, not 1 to {} pixels on a side",
                limits.picture_side
            ));
        }
        if let Some([button_width, button_height]) = size
            && own != [button_width, button_height]
        {
            return Err(format!(
                "it is {width}x{height}, not its button picture's {button_width}x{button_height}"
            ));
        }
        let count = stream.frame_count();
        let frame_bytes = u64::from(width) * u64::from(height) * 4;
        let within = usize::try_from(limits.animation_bytes / frame_bytes).unwrap_or(usize::MAX);
        let wanted = if animated {
            count.min(FRAMES_MAX).min(within.max(1))
        } else {
            1
        };
        let mut note = (animated && count > wanted)
            .then(|| format!("it plays its first {wanted} of {count} frames"));
        // Where this picture's places begin, to give them back when its
        // frames do not all fit.
        let shelves_before: Vec<Shelves> = self
            .sheets
            .iter()
            .map(|sheet| sheet.shelves.clone())
            .collect();
        let writes_before = writes.len();
        let mut frames: Vec<SheetPart> = Vec::new();
        let mut delays: Vec<u32> = Vec::new();
        // Where in `writes` the last frame placed is, to tell a repeat.
        let mut last_write: Option<usize> = None;
        while frames.len() < wanted {
            let rgba = match stream.next_frame() {
                Some(Ok(frame)) => frame.to_vec(),
                Some(Err(error)) if frames.is_empty() => return Err(unreadable(error)),
                Some(Err(error)) => {
                    note = Some(format!(
                        "frame {} is not readable ({error}); it plays the frames before",
                        frames.len()
                    ));
                    break;
                }
                None => break,
            };
            delays.push(frame_delay(stream.delay_ms()));
            if let (Some(at), Some(&last)) = (last_write, frames.last())
                && writes[at].rgba == rgba
            {
                frames.push(last);
                continue;
            }
            let Some((sheet, origin)) = self.place(own, limits) else {
                if frames.is_empty() {
                    return Err("the interface pictures' memory is full".to_owned());
                }
                note = Some(
                    "its frames do not fit the interface pictures' memory; it shows its first"
                        .to_owned(),
                );
                // Give back every place its frames took, then place its
                // first frame alone again: the room it found before.
                let first = std::mem::take(&mut writes[writes_before].rgba);
                writes.truncate(writes_before);
                self.sheets.truncate(shelves_before.len());
                for (sheet, shelves) in self.sheets.iter_mut().zip(shelves_before) {
                    sheet.shelves = shelves;
                }
                let (sheet, origin) = self
                    .place(own, limits)
                    .ok_or("the interface pictures' memory is full")?;
                frames = vec![self.part(sheet, origin, own)];
                delays.truncate(1);
                writes.push(Write {
                    sheet,
                    origin,
                    size: own,
                    rgba: first,
                });
                break;
            };
            frames.push(self.part(sheet, origin, own));
            last_write = Some(writes.len());
            writes.push(Write {
                sheet,
                origin,
                size: own,
                rgba,
            });
        }
        let timeline = if frames.len() > 1 {
            Timeline::of(&delays)
        } else {
            Timeline::default()
        };
        let loaded = Loaded {
            size: own,
            frames,
            timeline,
        };
        Ok((loaded, note))
    }

    /// Where a picture of `size` placed at `origin` on `sheet` is drawn
    /// from.
    fn part(&self, sheet: u16, origin: [u32; 2], size: [u32; 2]) -> SheetPart {
        let [sheet_width, sheet_height] = self.sheets[usize::from(sheet)].shelves.size;
        let entry = SidebarChromeEntry {
            uv_origin: [
                origin[0] as f32 / sheet_width as f32,
                origin[1] as f32 / sheet_height as f32,
            ],
            uv_size: [
                size[0] as f32 / sheet_width as f32,
                size[1] as f32 / sheet_height as f32,
            ],
            pixel_size: [size[0] as f32, size[1] as f32],
        };
        SheetPart { sheet, entry }
    }

    /// A place for a picture of `size`: on a sheet with room, else on a
    /// new one, [`Limits::sheet_side`] square or, for a picture larger than
    /// that, its own size. `None` when a new sheet would take the sheets
    /// past [`Limits::sheet_bytes`].
    fn place(&mut self, size: [u32; 2], limits: Limits) -> Option<(u16, [u32; 2])> {
        for (at, sheet) in self.sheets.iter_mut().enumerate() {
            if let Some(origin) = sheet.shelves.place(size) {
                return Some((u16::try_from(at).ok()?, origin));
            }
        }
        let side = limits.sheet_side;
        let sheet_size = if size[0] <= side && size[1] <= side {
            [side, side]
        } else {
            size
        };
        let bytes = |[width, height]: [u32; 2]| u64::from(width) * u64::from(height) * 4;
        let held: u64 = self
            .sheets
            .iter()
            .map(|sheet| bytes(sheet.shelves.size))
            .sum();
        if held + bytes(sheet_size) > limits.sheet_bytes {
            return None;
        }
        let at = u16::try_from(self.sheets.len()).ok()?;
        let mut shelves = Shelves::new(sheet_size);
        let origin = shelves.place(size)?;
        self.sheets.push(Sheet {
            shelves,
            texture: None,
        });
        Some((at, origin))
    }
}

/// How long a frame whose file says `delay_ms` shows, as browsers play an
/// APNG or an animated WebP: 10 ms or less (0 included), or none said, is
/// 100 ms.
fn frame_delay(delay_ms: Option<u32>) -> u32 {
    match delay_ms {
        Some(delay) if delay > 10 => delay,
        _ => 100,
    }
}

/// A sheet's free room, filled shelf by shelf: rows of pictures from the
/// top, each as tall as its tallest picture, every picture [`GAP`] texels
/// from the next and from the row under it.
#[derive(Clone)]
struct Shelves {
    size: [u32; 2],
    /// `(top, height, next free column)` of each row, top to bottom.
    rows: Vec<(u32, u32, u32)>,
    /// The first row of texels under every row.
    bottom: u32,
}

impl Shelves {
    fn new(size: [u32; 2]) -> Self {
        Self {
            size,
            rows: Vec::new(),
            bottom: 0,
        }
    }

    /// The top left of a free place for a picture of `size`: in the lowest
    /// row it fits in (the least room left over above it), else in a new row
    /// under the others. `None` when it fits nowhere.
    fn place(&mut self, [width, height]: [u32; 2]) -> Option<[u32; 2]> {
        let [sheet_width, sheet_height] = self.size;
        let fits = |x: u32| {
            x.checked_add(width)
                .is_some_and(|right| right <= sheet_width)
        };
        let row = self
            .rows
            .iter_mut()
            .filter(|(_, row_height, x)| height <= *row_height && fits(*x))
            .min_by_key(|(_, row_height, _)| *row_height);
        if let Some((top, _, x)) = row {
            let origin = [*x, *top];
            *x += width + GAP;
            return Some(origin);
        }
        let top = self.bottom;
        if !fits(0) || top.checked_add(height).is_none_or(|end| end > sheet_height) {
            return None;
        }
        self.rows.push((top, height, width + GAP));
        self.bottom = top + height + GAP;
        Some([0, top])
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::assets::picture_file::encode_frames;

    const LIMITS: Limits = Limits {
        sheet_side: 64,
        picture_side: 128,
        // One sheet, and less than a 100x10 picture's own sheet more.
        sheet_bytes: 64 * 64 * 4 + 1_000,
        animation_bytes: 1 << 20,
    };

    /// A picture whose every pixel differs: red and green its place, blue
    /// 200, alpha its column times 17 (so some are partly covered).
    fn pixels(width: u32, height: u32) -> Vec<u8> {
        (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, 200, (x * 17) as u8]))
            .collect()
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        encode_frames(width, height, &[pixels(width, height)]).unwrap()
    }

    #[test]
    fn picture_names_are_png_and_webp_files() {
        for name in ["win.png", "WIN.PNG", "a.b.webp", "x.WebP"] {
            assert!(is_picture_name(name), "{name}");
        }
        for name in ["win.shp", "win.pcx", "png", "win.png.shp", ""] {
            assert!(!is_picture_name(name), "{name}");
        }
    }

    /// Rows fill left to right; a picture goes in the lowest row it fits
    /// in, else in a new row under the others; none fits past the sheet.
    #[test]
    fn shelves_place_pictures_apart() {
        let mut shelves = Shelves::new([20, 20]);
        assert_eq!(shelves.place([8, 6]), Some([0, 0]));
        assert_eq!(shelves.place([8, 4]), Some([10, 0]));
        // No room left in the first row: a new one under it, past the gap.
        assert_eq!(shelves.place([8, 3]), Some([0, 8]));
        // A short picture takes the shorter row, a tall one the taller.
        assert_eq!(shelves.place([4, 3]), Some([10, 8]));
        assert_eq!(shelves.place([12, 30]), None, "taller than the sheet");
        assert_eq!(shelves.place([21, 1]), None, "wider than the sheet");
        assert_eq!(shelves.place([8, 9]), None, "no room under the rows");
        assert_eq!(shelves.place([8, 7]), Some([0, 13]));
    }

    /// A picture is its file's straight RGBA, partly covered pixels and
    /// all, at its own size; it is found once per name whatever its
    /// capitals, and a name no file answers draws nothing and is not looked
    /// for again.
    #[test]
    fn a_picture_is_its_own_pixels_found_once() {
        let file = png(5, 3);
        let asked = std::cell::Cell::new(0);
        let lookup = |name: &str| {
            asked.set(asked.get() + 1);
            (name == "win.png").then_some(file.as_slice())
        };
        let mut pictures = UiPictures::default();
        let writes = pictures.find(
            ["win.png".to_owned(), "gone.png".to_owned()],
            LIMITS,
            lookup,
        );
        let [write] = &writes[..] else {
            panic!("one picture written");
        };
        assert_eq!(write.rgba, pixels(5, 3), "exactly the file's pixels");
        assert_eq!((write.sheet, write.origin, write.size), (0, [0, 0], [5, 3]));
        let part = pictures.picture("WIN.PNG").expect("found");
        assert_eq!(part.entry.pixel_size, [5.0, 3.0]);
        assert_eq!(part.entry.uv_size, [5.0 / 64.0, 3.0 / 64.0]);
        assert_eq!(pictures.size("win.png"), Some([5, 3]));
        assert!(pictures.picture("gone.png").is_none());
        // `win.png`, its three looks' pictures and `gone.png`, each but the
        // first with its WebP twin.
        let looked = asked.get();
        assert_eq!(looked, 1 + 3 * 2 + 2);
        let again = pictures.find(
            ["Win.png".to_owned(), "GONE.png".to_owned(), String::new()],
            LIMITS,
            lookup,
        );
        assert!(again.is_empty());
        assert_eq!(asked.get(), looked, "no name is looked for twice");
    }

    /// A `.png` name that is not there finds its WebP twin (read by its
    /// bytes' signature, whatever the name says).
    #[test]
    fn a_png_name_finds_its_webp_twin() {
        let twin = png(4, 2);
        let mut pictures = UiPictures::default();
        let writes = pictures.find(["panel.png".to_owned()], LIMITS, |name: &str| {
            (name == "panel.webp").then_some(twin.as_slice())
        });
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].size, [4, 2]);
        assert_eq!(pictures.size("panel.png"), Some([4, 2]));
    }

    /// Pictures share a sheet while they fit; a larger one has a sheet of
    /// its own; one past the sheets' bytes, too large or unreadable is not
    /// drawn.
    #[test]
    fn pictures_fill_sheets_within_the_limits() {
        let small = png(30, 30);
        let large = png(100, 10);
        let huge = png(129, 1);
        let lookup = |name: &str| match name {
            "a.png" | "b.png" | "c.png" => Some(small.as_slice()),
            "large.png" => Some(large.as_slice()),
            "huge.png" => Some(huge.as_slice()),
            "broken.png" => Some(&b"not a picture"[..]),
            _ => None,
        };
        let mut pictures = UiPictures::default();
        let names = [
            "a.png",
            "b.png",
            "c.png",
            "large.png",
            "huge.png",
            "broken.png",
        ];
        let writes = pictures.find(names.map(str::to_owned), LIMITS, lookup);
        let placed: Vec<_> = writes
            .iter()
            .map(|write| (write.sheet, write.origin))
            .collect();
        // Two to a row, the third under them; the large one would need a
        // sheet of its own past the bytes the sheets may hold.
        assert_eq!(placed, [(0, [0, 0]), (0, [32, 0]), (0, [0, 32])]);
        assert!(pictures.picture("large.png").is_none(), "over the bytes");
        assert!(pictures.picture("huge.png").is_none(), "too large");
        assert!(pictures.picture("broken.png").is_none(), "unreadable");

        let roomy = Limits {
            sheet_bytes: u64::MAX,
            ..LIMITS
        };
        let mut pictures = UiPictures::default();
        let writes = pictures.find(["large.png".to_owned()], roomy, lookup);
        assert_eq!(pictures.sheets[0].shelves.size, [100, 10]);
        assert_eq!(writes[0].origin, [0, 0]);
        assert_eq!(
            pictures.picture("large.png").unwrap().entry.uv_size,
            [1.0, 1.0]
        );
    }

    /// A button picture's looks are the pictures beside it named for them,
    /// at its size; one of another size, or not there, leaves that look to
    /// the picture itself.
    #[test]
    fn a_button_picture_has_its_looks_beside_it() {
        let file = png(6, 4);
        let other = png(5, 4);
        let lookup = |name: &str| match name {
            "buy.png" | "buy.hover.png" | "buy.disabled.webp" => Some(file.as_slice()),
            "buy.pressed.png" => Some(other.as_slice()),
            _ => None,
        };
        let mut pictures = UiPictures::default();
        let writes = pictures.find(["buy.png".to_owned()], LIMITS, lookup);
        assert_eq!(writes.len(), 3, "the picture, its hover and disabled looks");
        let part = pictures.picture("buy.png").unwrap();
        let hover = pictures.look("BUY.PNG", ButtonLook::Hovered).unwrap();
        let disabled = pictures.look("buy.png", ButtonLook::Disabled).unwrap();
        assert_ne!(hover.entry.uv_origin, part.entry.uv_origin);
        assert_ne!(disabled.entry.uv_origin, hover.entry.uv_origin);
        assert_eq!(hover.entry.pixel_size, [6.0, 4.0]);
        assert!(
            pictures.look("buy.png", ButtonLook::Pressed).is_none(),
            "5x4"
        );
        assert!(pictures.look("gone.png", ButtonLook::Hovered).is_none());
    }

    /// An APNG's frames are placed in order, a repeated frame sharing the
    /// place of the one before, and play for the times the file gives (10 ms
    /// or less: 100 ms), looped or held at the last.
    #[test]
    fn an_animation_plays_its_frames_for_their_times() {
        let [a, b] = [pixels(3, 2), vec![7; 3 * 2 * 4]];
        let file = crate::assets::picture_file::encode_timed_frames(
            3,
            2,
            &[a.clone(), a, b],
            &[100, 5, 300],
        )
        .unwrap();
        let lookup = |name: &str| (name == "spin.png").then_some(file.as_slice());
        let mut pictures = UiPictures::default();
        let writes = pictures.find(["spin.png".to_owned()], LIMITS, lookup);
        assert_eq!(writes.len(), 2, "the repeat takes no room");
        assert_eq!(pictures.frame_count("spin.png"), 3);
        let timeline = pictures.timeline("spin.png").unwrap();
        assert_eq!(
            (timeline.start(1), timeline.start(2), timeline.total()),
            (100, 200, 500)
        );
        let frame = |position, looped| timeline.frame_at(position, looped);
        assert_eq!(
            [frame(0, true), frame(150, true), frame(499, true)],
            [0, 1, 2]
        );
        assert_eq!([frame(550, true), frame(550, false)], [0, 2]);
        assert!(timeline.ended(500, false) && !timeline.ended(500, true));
        let origin = |play: ArtPlay, now| {
            pictures
                .shown("spin.png", Some(&play), now)
                .unwrap()
                .entry
                .uv_origin
        };
        let first = pictures.picture("spin.png").unwrap().entry.uv_origin;
        assert_eq!(
            origin(ArtPlay::from(1_000), 1_150),
            first,
            "frame 1 is frame 0's"
        );
        assert_ne!(origin(ArtPlay::from(1_000), 1_250), first);
    }

    /// A play moves on at its speed from where it was when the speed
    /// changed, holds at 0, and stopping the loop finishes the round under
    /// way.
    #[test]
    fn a_play_keeps_its_place_through_speed_and_loop_changes() {
        let timeline = Timeline::of(&[100, 100]);
        let mut play = ArtPlay::from(1_000);
        assert_eq!(play.position(1_050), 50);
        play.set_speed(200, 1_050);
        assert_eq!(play.position(1_100), 150);
        play.set_speed(0, 1_100);
        assert_eq!(play.position(9_000), 150, "held");
        play.set_speed(5_000, 9_000);
        assert_eq!(play.speed(), SPEED_MAX);
        play.set_speed(100, 9_000);
        assert_eq!(play.position(9_300), 450);
        play.set_looped(false, Some(&timeline), 9_300);
        assert_eq!(play.position(9_300), 50, "the round under way");
        assert!(!timeline.ended(play.position(9_400), play.looped()));
        assert!(timeline.ended(play.position(9_450), play.looped()));
        assert_eq!(timeline.frame_at(play.position(20_000), play.looped()), 1);
    }

    /// Frames that do not all fit leave the animation its first frame, and
    /// give back the room the others took.
    #[test]
    fn an_animation_too_large_for_the_sheets_shows_its_first_frame() {
        // Nine 20x20 frames fill the one 64x64 sheet; the tenth finds none.
        let frames: Vec<Vec<u8>> = (0..12u8).map(|n| vec![n; 20 * 20 * 4]).collect();
        let file =
            crate::assets::picture_file::encode_timed_frames(20, 20, &frames, &[50; 12]).unwrap();
        let lookup = |name: &str| (name == "big.png").then_some(file.as_slice());
        let mut pictures = UiPictures::default();
        let writes = pictures.find(["big.png".to_owned()], LIMITS, lookup);
        assert_eq!(pictures.frame_count("big.png"), 1);
        assert_eq!(pictures.timeline("big.png").unwrap().total(), 0);
        assert!(!pictures.animates());
        assert_eq!(writes.len(), 1, "its first frame alone");
        assert_eq!(writes[0].rgba, frames[0]);
        // The room beside the first frame is free for the next picture.
        let small = png(20, 20);
        let next = |name: &str| (name == "next.png").then_some(small.as_slice());
        let writes = pictures.find(["next.png".to_owned()], LIMITS, next);
        assert_eq!((writes[0].sheet, writes[0].origin), (0, [22, 0]));
    }

    /// An animation plays the frames its decoded bytes allow.
    #[test]
    fn an_animation_plays_the_frames_its_bytes_allow() {
        // 8x8 frames, 256 bytes each: four within 1 KiB.
        let frames: Vec<Vec<u8>> = (0..6u8).map(|n| vec![n; 8 * 8 * 4]).collect();
        let file =
            crate::assets::picture_file::encode_timed_frames(8, 8, &frames, &[50; 6]).unwrap();
        let lookup = |name: &str| (name == "spin.png").then_some(file.as_slice());
        let limits = Limits {
            animation_bytes: 1024,
            ..LIMITS
        };
        let mut pictures = UiPictures::default();
        pictures.find(["spin.png".to_owned()], limits, lookup);
        assert_eq!(pictures.frame_count("spin.png"), 4);
        assert_eq!(pictures.timeline("spin.png").unwrap().total(), 200);
    }

    /// A lost device's pictures are looked for again on the next ask.
    #[test]
    fn forgotten_pictures_are_found_again() {
        let file = png(2, 2);
        let lookup = |name: &str| (name == "w.png").then_some(file.as_slice());
        let mut pictures = UiPictures::default();
        assert_eq!(pictures.find(["w.png".to_owned()], LIMITS, lookup).len(), 1);
        assert!(!pictures.has_pending());
        pictures.forget();
        assert!(pictures.has_pending(), "asked again with nothing new named");
        assert!(pictures.picture("w.png").is_none());
        pictures.forget();
        assert!(
            pictures.has_pending(),
            "back-to-back forget preserves pending reloads"
        );
        let writes = pictures.find(std::iter::empty(), LIMITS, lookup);
        assert_eq!(writes.len(), 1);
        assert!(pictures.picture("w.png").is_some());
    }
}
