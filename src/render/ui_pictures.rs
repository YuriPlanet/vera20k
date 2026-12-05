//! VERA-only (RFC 0001 appendix 7.10 `Art`): the picture files the client
//! modules' nodes and the map's `[VeraUI]` parts name, drawn as the file
//! shows them.
//!
//! An `Art` that names a PNG, an APNG or a WebP ([`is_picture_name`]) is
//! not an interface SHP or PCX: no palette, light, house colour or coverage
//! rule touches it. Its first frame, composited as a viewer shows it
//! (`picture_file::FrameStream`), is the texture: straight RGBA, sampled
//! nearest and drawn at its own size, its partly covered pixels partly
//! covered. An image drawn in an editor looks the same in the game.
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
use crate::assets::picture_file::{FrameStream, find_picture};
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::gpu::GpuContext;
use crate::render::sidebar_chrome::SidebarChromeEntry;

/// A sheet's side in texels, where the device allows it.
pub(crate) const SHEET_SIDE: u32 = 2048;
/// The longest side a picture may have: the interface art's
/// (`shell_ui_style_assets`, `MAX_UI_ART_DIMENSION`).
const PICTURE_SIDE_MAX: u32 = 4096;
/// The bytes the sheets take at most.
pub(crate) const SHEET_BYTES_MAX: u64 = 128 << 20;
/// Empty texels right of and under every picture on a sheet.
const GAP: u32 = 2;

/// Whether `name` names a picture file (`.png` or `.webp`, in any case)
/// rather than an SHP or a PCX.
pub(crate) fn is_picture_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        extension.eq_ignore_ascii_case("png") || extension.eq_ignore_ascii_case("webp")
    })
}

/// Where a picture is drawn from: its sheet, and its part of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SheetPart {
    pub(crate) sheet: u16,
    pub(crate) entry: SidebarChromeEntry,
}

/// A button's look that has a picture of its own beside the button's
/// picture, named with its [`ButtonLook::suffix`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonLook {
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

/// A picture found: where it is drawn from, and its looks' pictures
/// ([`ButtonLook::ALL`]'s order) where they are beside it.
#[derive(Clone, Copy, Debug)]
struct Found {
    part: SheetPart,
    looks: [Option<SheetPart>; 3],
}

/// How large the sheets and pictures may be: the constants above and the
/// device's texture limit.
#[derive(Clone, Copy, Debug)]
struct Limits {
    sheet_side: u32,
    picture_side: u32,
    sheet_bytes: u64,
}

impl Limits {
    fn of_device(max_texture: u32) -> Self {
        Self {
            sheet_side: SHEET_SIDE.min(max_texture),
            picture_side: PICTURE_SIDE_MAX.min(max_texture),
            sheet_bytes: SHEET_BYTES_MAX,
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
pub(crate) struct UiPictures {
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
    pub(crate) fn ask(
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
    pub(crate) fn picture(&self, name: &str) -> Option<SheetPart> {
        Some(self.found(name)?.part)
    }

    /// Picture `name`'s picture for button look `look`, when one is beside
    /// it.
    pub(crate) fn look(&self, name: &str, look: ButtonLook) -> Option<SheetPart> {
        let at = ButtonLook::ALL.iter().position(|of| *of == look)?;
        self.found(name)?.looks[at]
    }

    fn found(&self, name: &str) -> Option<&Found> {
        let at = *self.index.get(&name.to_ascii_lowercase())?;
        self.known.get(at)?.1.as_ref()
    }

    /// Picture `name`'s size in pixels: [`Self::picture`]'s.
    pub(crate) fn size(&self, name: &str) -> Option<[u32; 2]> {
        let pixels = self.picture(name)?.entry.pixel_size;
        Some(pixels.map(|side| side as u32))
    }

    /// Sheet `sheet`'s texture, once a picture was written on it.
    pub(crate) fn sheet(&self, sheet: u16) -> Option<&BatchTexture> {
        let (_, texture) = self.sheets.get(usize::from(sheet))?.texture.as_ref()?;
        Some(texture)
    }

    /// Forget the textures, drawn on a device that is gone, and look for
    /// every name again on the next ask (`App::recover_graphics`).
    #[cfg_attr(
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
        allow(dead_code, reason = "the browser build alone loses its device")
    )]
    pub(crate) fn forget(&mut self) {
        let again = std::mem::take(&mut self.known)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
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
    #[cfg(test)] // shared by test groups
    pub(crate) fn with_known(known: &[(&str, SheetPart, [Option<SheetPart>; 3])]) -> Self {
        let mut pictures = Self::default();
        for (name, part, looks) in known {
            pictures
                .index
                .insert(name.to_ascii_lowercase(), pictures.known.len());
            let found = Found {
                part: *part,
                looks: *looks,
            };
            pictures.known.push(((*name).to_owned(), Some(found)));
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

    /// Picture `name` found, decoded and placed with its looks' pictures,
    /// their pixels added to `writes`; `None`, logged, when it is not.
    fn load<'a>(
        &mut self,
        name: &str,
        limits: Limits,
        lookup: &impl Fn(&str) -> Option<&'a [u8]>,
        writes: &mut Vec<Write>,
    ) -> Option<Found> {
        let part = self.load_one(name, None, limits, lookup, writes)?;
        let size = part.entry.pixel_size.map(|side| side as u32);
        let looks = ButtonLook::ALL.map(|look| {
            let (stem, extension) = name.rsplit_once('.')?;
            let beside = format!("{stem}.{}.{extension}", look.suffix());
            find_picture(&beside, lookup)?;
            self.load_one(&beside, Some(size), limits, lookup, writes)
        });
        Some(Found { part, looks })
    }

    /// One picture file `name` found, decoded and placed, its pixels added
    /// to `writes`; `None`, logged, when it is not, or is not `size` when
    /// one is asked for.
    fn load_one<'a>(
        &mut self,
        name: &str,
        size: Option<[u32; 2]>,
        limits: Limits,
        lookup: &impl Fn(&str) -> Option<&'a [u8]>,
        writes: &mut Vec<Write>,
    ) -> Option<SheetPart> {
        let Some((found, bytes)) = find_picture(name, lookup) else {
            log::warn!("Art={name}: no such picture; the node shows none");
            return None;
        };
        let decoded = first_frame(bytes, limits.picture_side).and_then(|(own, rgba)| match size {
            Some([width, height]) if own != [width, height] => Err(format!(
                "it is {}x{}, not its button picture's {width}x{height}",
                own[0], own[1]
            )),
            _ => Ok((own, rgba)),
        });
        let placed = decoded.and_then(|(size, rgba)| {
            let (sheet, origin) = self
                .place(size, limits)
                .ok_or("the interface pictures' memory is full")?;
            Ok((sheet, origin, size, rgba))
        });
        let (sheet, origin, size, rgba) = match placed {
            Ok(placed) => placed,
            Err(problem) => {
                log::warn!("Art={name}: {found} cannot be drawn: {problem}; the node shows none");
                return None;
            }
        };
        log::info!("Art={name} drawn from {found}: {}x{}", size[0], size[1]);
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
        writes.push(Write {
            sheet,
            origin,
            size,
            rgba,
        });
        Some(SheetPart { sheet, entry })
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
        let held: u64 = self.sheets.iter().map(|sheet| bytes(sheet.shelves.size)).sum();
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

/// The first frame of picture file `bytes`, composited on its canvas:
/// the canvas size and its straight RGBA. Else what is wrong with it.
fn first_frame(bytes: &[u8], side_max: u32) -> Result<([u32; 2], Vec<u8>), String> {
    let unreadable = |error| format!("it is not readable ({error})");
    let mut stream = FrameStream::new(bytes).map_err(unreadable)?;
    let [width, height] = stream.size();
    if width == 0 || height == 0 || width.max(height) > side_max {
        return Err(format!(
            "it is {width}x{height}, not 1 to {side_max} pixels on a side"
        ));
    }
    let frame = stream
        .next_frame()
        .ok_or_else(|| "it has no frame".to_owned())?
        .map_err(unreadable)?;
    Ok(([width, height], frame.to_vec()))
}

/// A sheet's free room, filled shelf by shelf: rows of pictures from the
/// top, each as tall as its tallest picture, every picture [`GAP`] texels
/// from the next and from the row under it.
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
        let fits = |x: u32| x.checked_add(width).is_some_and(|right| right <= sheet_width);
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
        let names = ["a.png", "b.png", "c.png", "large.png", "huge.png", "broken.png"];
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
        assert_eq!(pictures.picture("large.png").unwrap().entry.uv_size, [1.0, 1.0]);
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
        assert!(pictures.look("buy.png", ButtonLook::Pressed).is_none(), "5x4");
        assert!(pictures.look("gone.png", ButtonLook::Hovered).is_none());
    }

    /// A lost device's pictures are looked for again on the next ask.
    #[test]
    fn forgotten_pictures_are_found_again() {
        let file = png(2, 2);
        let lookup = |name: &str| (name == "w.png").then_some(file.as_slice());
        let mut pictures = UiPictures::default();
        assert_eq!(pictures.find(["w.png".to_owned()], LIMITS, lookup).len(), 1);
        pictures.forget();
        assert!(pictures.picture("w.png").is_none());
        let writes = pictures.find(std::iter::empty(), LIMITS, lookup);
        assert_eq!(writes.len(), 1);
        assert!(pictures.picture("w.png").is_some());
    }
}
