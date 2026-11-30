//! VERA: the picture that fills a wide page (`[VERA] WideMainMenu=`): the
//! player's own ([`PlayerPictures`]), drawn as it is, or else a blurred,
//! darkened copy of what the 4:3 page shows: the main menu's movie, beside
//! the movie itself, or a page's still background, behind its controls.
//!
//! The blurred copy is made on the CPU at [`BACKDROP_W`] texels across and drawn with
//! a linear sampler, so it costs one small upload per picture and one
//! quad however large the window is.

use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::chrome_atlas::ChromePiece;
use crate::render::gpu::GpuContext;
use crate::ui::shell::geom::{RectPx, ShellScale};
use crate::ui::sidebar::SidebarTheme;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folder of wide pictures in a mod's folder (docs/widescreen.md).
const MOD_FOLDER: &str = "widescreen";

/// The selected mod's own wide pictures ([`MOD_FOLDER`]). None where it
/// brings no such folder, or without a mod.
pub(crate) fn mod_picture_folder() -> Option<PathBuf> {
    folder_in_mod(crate::map::source::mod_dir())
}

fn folder_in_mod(mod_dir: Option<&Path>) -> Option<PathBuf> {
    // The browser's files are the page's own, which `Path::is_dir` never
    // finds: ask the host file access.
    mod_dir
        .map(|mod_dir| mod_dir.join(MOD_FOLDER))
        .filter(|folder| crate::util::file_system::is_dir(folder))
}

/// The one folder every wide picture comes from, so that two sets never
/// mix: the selected mod's ([`mod_picture_folder`]), or else `settings`,
/// VERA.INI's, for the player's own.
pub(crate) fn picture_folder(settings: Option<&Path>) -> Option<PathBuf> {
    folder_of(mod_picture_folder(), settings)
}

fn folder_of(from_mod: Option<PathBuf>, settings: Option<&Path>) -> Option<PathBuf> {
    from_mod.or_else(|| settings.map(Path::to_path_buf))
}

/// The background for every wide page without one of its own
/// ([`WidePage::picture`]), in [`picture_folder`]: a PNG of any shape, best
/// at 16:9.
const PLAYER_PICTURE: &str = "MenuBackground.png";

/// A page the player can give its own wide background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WidePage {
    MainMenu,
    SinglePlayer,
    /// Skirmish, and VERA's game room.
    Skirmish,
    /// Options, its Enhancements and Extensions pages, Keyboard and Mods.
    Options,
    /// Movies & Credits.
    Movies,
    /// The list behind its Play Movies.
    MovieList,
    /// Choose Map, behind Skirmish's button or a game room's.
    ChooseMap,
    /// Skirmish's Create Random Map, and the saved maps over that.
    RandomMap,
    /// Setups, behind the offline Skirmish page's button.
    Setups,
    /// Campaign, or the mission list of an installed client.
    Campaign,
    /// Campaign in RA2 mode, whose own picture takes the place of the
    /// dialog's background, its middle where that stands.
    CampaignRa2,
    /// Load Saved Game, behind Single Player's button.
    LoadGame,
    /// The LAN lobby.
    LanLobby,
    /// A game room's Create Random Map, and the saved maps over that.
    RoomRandomMap,
    /// VERA Online's entry chooser and sign-in.
    OnlineLogin,
    /// Its lobby, both views.
    OnlineLobby,
    /// The lobby's Options.
    OnlineOptions,
    /// The lobby's Quick Match.
    OnlineQuickMatch,
    /// Its backdrop, behind the waits and boxes between those.
    OnlineWait,
    /// The Skirmish, LAN and online score `0x108`, by the local side.
    ScoreAllied,
    ScoreSoviet,
    /// The Soviet one in RA2 mode, whose own art differs; without it,
    /// [`Self::ScoreSoviet`].
    ScoreSovietRa2,
    ScoreYuri,
    /// The campaign and Cooperative scores, by the side. The picture takes
    /// the place of SCRBK, its middle where that stands.
    CampaignScoreAllied,
    CampaignScoreSoviet,
    CampaignScoreYuri,
    /// A match's menus (Escape's, Diplomacy and the like), by the sidebar's
    /// side. Only its own picture shows there, never [`PLAYER_PICTURE`].
    InGameAllied,
    InGameSoviet,
    InGameYuri,
}

impl WidePage {
    const COUNT: usize = Self::InGameYuri as usize + 1;

    /// The picture for a match's menus under `theme`'s sidebar.
    pub(crate) const fn in_game(theme: SidebarTheme) -> Self {
        match theme {
            SidebarTheme::Allied => Self::InGameAllied,
            SidebarTheme::Soviet => Self::InGameSoviet,
            SidebarTheme::Yuri => Self::InGameYuri,
        }
    }

    /// The pictures for `side`'s score `0x108`, the first one there is.
    pub(crate) fn score(side: i32, ra2_mode: bool) -> &'static [Self] {
        match side {
            0 => &[Self::ScoreAllied],
            1 if ra2_mode => &[Self::ScoreSovietRa2, Self::ScoreSoviet],
            1 => &[Self::ScoreSoviet],
            _ => &[Self::ScoreYuri],
        }
    }

    /// `side`'s picture for the campaign and Cooperative scores.
    pub(crate) const fn campaign_score(side: i32) -> Self {
        match side {
            0 => Self::CampaignScoreAllied,
            1 => Self::CampaignScoreSoviet,
            _ => Self::CampaignScoreYuri,
        }
    }

    /// The page's own picture, beside [`PLAYER_PICTURE`].
    const fn picture(self) -> &'static str {
        match self {
            Self::MainMenu => "MenuBackground-MainMenu.png",
            Self::SinglePlayer => "MenuBackground-SinglePlayer.png",
            Self::Skirmish => "MenuBackground-Skirmish.png",
            Self::Options => "MenuBackground-Options.png",
            Self::Movies => "MenuBackground-Movies.png",
            Self::MovieList => "MenuBackground-MovieList.png",
            Self::ChooseMap => "MenuBackground-ChooseMap.png",
            Self::RandomMap => "MenuBackground-RandomMap.png",
            Self::Setups => "MenuBackground-Setups.png",
            Self::Campaign => "MenuBackground-Campaign.png",
            Self::CampaignRa2 => "MenuBackground-Campaign_ra2.png",
            Self::LoadGame => "MenuBackground-LoadGame.png",
            Self::LanLobby => "MenuBackground-LanLobby.png",
            Self::RoomRandomMap => "MenuBackground-RoomRandomMap.png",
            Self::OnlineLogin => "MenuBackground-OnlineLogin.png",
            Self::OnlineLobby => "MenuBackground-OnlineLobby.png",
            Self::OnlineOptions => "MenuBackground-OnlineOptions.png",
            Self::OnlineQuickMatch => "MenuBackground-OnlineQuickMatch.png",
            Self::OnlineWait => "MenuBackground-OnlineWait.png",
            Self::ScoreAllied => "MenuBackground-ScoreAllied.png",
            Self::ScoreSoviet => "MenuBackground-ScoreSoviet.png",
            Self::ScoreSovietRa2 => "MenuBackground-ScoreSoviet_ra2.png",
            Self::ScoreYuri => "MenuBackground-ScoreYuri.png",
            Self::CampaignScoreAllied => "MenuBackground-CampaignScoreAllied.png",
            Self::CampaignScoreSoviet => "MenuBackground-CampaignScoreSoviet.png",
            Self::CampaignScoreYuri => "MenuBackground-CampaignScoreYuri.png",
            Self::InGameAllied => "MenuBackground-InGameAllied.png",
            Self::InGameSoviet => "MenuBackground-InGameSoviet.png",
            Self::InGameYuri => "MenuBackground-InGameYuri.png",
        }
    }
}

/// The player's own pictures, each read once: when a wide page that shows it
/// is first drawn, or as a match starts for its menus. They last as long as
/// their owner: the menus' art, or the match.
#[derive(Default)]
pub(crate) struct PlayerPictures {
    folder: Option<PathBuf>,
    pages: [OnceLock<Option<MovieBackdrop>>; WidePage::COUNT],
    shared: OnceLock<Option<MovieBackdrop>>,
}

impl PlayerPictures {
    /// The pictures in `folder` ([`picture_folder`]).
    pub(crate) fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            ..Self::default()
        }
    }

    /// `page`'s own picture, or else the one for every page. None without
    /// either: the blurred copies stand in. One that cannot be read or is too
    /// large for this GPU counts as missing. Only a wide page asks.
    pub(crate) fn get(
        &self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        page: WidePage,
    ) -> Option<&MovieBackdrop> {
        let folder = self.folder.as_deref()?;
        let load = |name| MovieBackdrop::player(gpu, batch, folder, name);
        first_picture(&self.pages[page as usize], &self.shared, page, load)
    }

    /// `page`'s own picture alone, read as [`Self::get`] reads it.
    pub(crate) fn own(
        &self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        page: WidePage,
    ) -> Option<&MovieBackdrop> {
        let folder = self.folder.as_deref()?;
        self.pages[page as usize]
            .get_or_init(|| MovieBackdrop::player(gpu, batch, folder, page.picture()))
            .as_ref()
    }
}

/// [`PlayerPictures::get`]'s choice: the shared picture is read only for a
/// page without its own.
fn first_picture<'a, T>(
    own: &'a OnceLock<Option<T>>,
    shared: &'a OnceLock<Option<T>>,
    page: WidePage,
    load: impl Fn(&'static str) -> Option<T>,
) -> Option<&'a T> {
    own.get_or_init(|| load(page.picture()))
        .as_ref()
        .or_else(|| shared.get_or_init(|| load(PLAYER_PICTURE)).as_ref())
}

const BACKDROP_W: usize = 64;
/// Box blur passes and their radius in texels, near a Gaussian of 2.4 texels.
const BLUR_PASSES: usize = 3;
const BLUR_RADIUS: usize = 2;
/// The share of a movie's brightness kept, of 256.
const MOVIE_BRIGHTNESS: u32 = 115;
/// The mean channel value a still is darkened to, so text reads over it. One
/// that is darker already stays as it is.
const STILL_MEAN: u32 = 28;

pub(crate) struct MovieBackdrop {
    texture: wgpu::Texture,
    batch_texture: BatchTexture,
    size: (usize, usize),
    /// The picture's own size, whose shape the backdrop covers an area in.
    source: (u32, u32),
    brightness: u32,
}

impl MovieBackdrop {
    pub(crate) fn movie(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        rgba: &[u8],
        size: (u32, u32),
    ) -> Self {
        Self::new(gpu, batch, rgba, size, MOVIE_BRIGHTNESS)
    }

    /// A page's still background `piece`, blurred behind its wide page.
    pub(crate) fn still(gpu: &GpuContext, batch: &BatchRenderer, piece: &ChromePiece) -> Self {
        let (rgba, size) = (&piece.rgba, (piece.width, piece.height));
        Self::new(gpu, batch, rgba, size, still_brightness(rgba))
    }

    /// The player's own wide picture in `folder` for the loading screen that
    /// draws `art` ([`loading_picture`]).
    pub(crate) fn loading(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        folder: &Path,
        art: &str,
        ra2_mode: bool,
    ) -> Option<Self> {
        Self::player(gpu, batch, folder, &loading_picture(art, ra2_mode)?)
    }

    /// The player's picture `name` in `folder`, at its own size and colours.
    fn player(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        folder: &Path,
        name: &str,
    ) -> Option<Self> {
        let started = crate::util::time::Instant::now();
        let image = player_picture(folder, name)?;
        let (width, height) = image.dimensions();
        let limit = gpu.device.limits().max_texture_dimension_2d;
        if width.max(height) > limit {
            log::warn!("{name} is {width}x{height}; this GPU takes up to {limit}");
            return None;
        }
        let (texture, batch_texture) = batch.create_updatable_texture(
            &gpu.device,
            &gpu.queue,
            image.as_raw(),
            width,
            height,
            wgpu::FilterMode::Linear,
        );
        log::info!(
            "Wide menus draw {}, {width}x{height}, read in {:.0} ms",
            folder.join(name).display(),
            started.elapsed().as_secs_f64() * 1000.0
        );
        Some(Self {
            texture,
            batch_texture,
            size: (width as usize, height as usize),
            source: (width, height),
            brightness: 256,
        })
    }

    fn new(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        rgba: &[u8],
        (width, height): (u32, u32),
        brightness: u32,
    ) -> Self {
        let size = backdrop_size(width as usize, height as usize);
        let source = (width as usize, height as usize);
        let pixels = blurred(rgba, source, size, brightness);
        let (texture, batch_texture) = batch.create_updatable_texture(
            &gpu.device,
            &gpu.queue,
            &pixels,
            size.0 as u32,
            size.1 as u32,
            wgpu::FilterMode::Linear,
        );
        Self {
            texture,
            batch_texture,
            size,
            source: (width, height),
            brightness,
        }
    }

    /// Follow the movie's new frame.
    pub(crate) fn update(&self, gpu: &GpuContext, rgba: &[u8]) {
        let source = (self.source.0 as usize, self.source.1 as usize);
        let pixels = blurred(rgba, source, self.size, self.brightness);
        let (width, height) = (self.size.0 as u32, self.size.1 as u32);
        gpu.queue.write_texture(
            self.texture.as_image_copy(),
            &pixels,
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

    pub(crate) fn batch_texture(&self) -> &BatchTexture {
        &self.batch_texture
    }

    /// The quad covering `area`, its picture cut evenly on the longer axis.
    pub(crate) fn instance(&self, area: RectPx, depth: f32) -> SpriteInstance {
        let (uv_origin, uv_size) = cover_uv(self.source, area);
        SpriteInstance {
            position: [area.x as f32, area.y as f32],
            size: [area.w as f32, area.h as f32],
            uv_origin,
            uv_size,
            depth,
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..Default::default()
        }
    }

    /// The quads covering `area` as [`Self::instance`] does, with the
    /// picture's own frame on every side: the two edges that would be cut
    /// off show over what remains.
    pub(crate) fn framed(&self, area: RectPx, depth: f32) -> Vec<SpriteInstance> {
        let whole = self.instance(area, depth);
        let quad = |part: FramePart| SpriteInstance {
            position: part.position,
            size: part.size,
            uv_origin: part.uv_origin,
            uv_size: part.uv_size,
            ..whole
        };
        let edges = cut_edges(self.source, area).map(|edges| edges.map(quad));
        std::iter::once(whole).chain(edges.into_iter().flatten()).collect()
    }

    /// The quads of the picture as tall as `dialog` and centred on it, so that
    /// art in its middle lies where the dialog has it in every window. Across
    /// a `screen` narrower than the picture its frame stays whole
    /// ([`Self::framed`]); a wider one keeps the whole picture in its middle.
    pub(crate) fn around_dialog(
        &self,
        screen: RectPx,
        dialog: RectPx,
        depth: f32,
    ) -> Vec<SpriteInstance> {
        self.framed(area_around(self.source, screen, dialog), depth)
    }

    /// The quads of the picture around `movie`, over `screen` down to the
    /// movie's bottom edge: as tall as the movie and centred on it, so art
    /// framing the middle of the picture frames the movie in every window. A
    /// wider window continues it mirrored. A picture no wider than the movie
    /// would hide behind it and covers `screen` instead ([`Self::instance`]).
    pub(crate) fn around_movie(
        &self,
        screen: RectPx,
        movie: RectPx,
        depth: f32,
    ) -> Vec<SpriteInstance> {
        let whole = self.instance(screen, depth);
        let Some(tiles) = tiles_around(self.source, screen, movie) else {
            return vec![whole];
        };
        tiles
            .into_iter()
            .map(|tile| SpriteInstance {
                position: [tile.x, movie.y as f32],
                size: [tile.w, movie.h as f32],
                uv_origin: [tile.u, 0.0],
                uv_size: [tile.u_size, 1.0],
                ..whole
            })
            .collect()
    }
}

/// Where a wide page without the movie draws the player's picture: the space
/// left of its docked panel, which starts at `panel_x`, and above the lower
/// strip. The 4:3 page's background ends there too, so neither covers a
/// frame around the picture.
pub(crate) fn beside_panel(panel_x: i32, scale: ShellScale) -> RectPx {
    let page = scale.scale_rect(RectPx::new(0, 0, 1, PARENT_BACKGROUND_H));
    RectPx::new(0, 0, panel_x, page.y + page.h)
}

/// The authored height of the 4:3 page's background, MNSCRNL.
const PARENT_BACKGROUND_H: i32 = 568;

/// One copy of the picture in [`MovieBackdrop::around_movie`], cut to the
/// screen: its place across it and the part of the picture's width it shows,
/// negative where mirrored.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tile {
    x: f32,
    w: f32,
    u: f32,
    u_size: f32,
}

/// The copies of a `source`-shaped picture around `movie`, from left to
/// right. None where the picture is no wider than the movie.
fn tiles_around(
    (width, height): (u32, u32),
    screen: RectPx,
    movie: RectPx,
) -> Option<Vec<Tile>> {
    let tile_w = movie.h as f32 * width as f32 / height.max(1) as f32;
    if tile_w <= movie.w.max(1) as f32 {
        return None;
    }
    let first = movie.x as f32 + (movie.w as f32 - tile_w) / 2.0;
    let (left, right) = (screen.x as f32, (screen.x + screen.w) as f32);
    let index = |x: f32| ((x - first) / tile_w).floor() as i32;
    let tiles = (index(left)..=index(right)).filter_map(|index| {
        let start = first + index as f32 * tile_w;
        let (from, to) = (start.max(left), (start + tile_w).min(right));
        let (u, u_size) = ((from - start) / tile_w, (to - from) / tile_w);
        let (u, u_size) = if index.rem_euclid(2) == 0 {
            (u, u_size)
        } else {
            (1.0 - u, -u_size)
        };
        (to > from).then_some(Tile {
            x: from,
            w: to - from,
            u,
            u_size,
        })
    });
    Some(tiles.collect())
}

/// The opaque pixels of `folder`'s picture `name`; a file that is there but
/// does not decode is logged.
fn player_picture(folder: &Path, name: &str) -> Option<image::RgbaImage> {
    let path = folder.join(name);
    if !crate::util::file_system::is_file(&path) {
        return None;
    }
    let mut image = crate::render::shell_ui_style_assets::read_client_png(&path)?;
    for pixel in image.pixels_mut() {
        pixel.0[3] = 255;
    }
    Some(image)
}

fn still_brightness(rgba: &[u8]) -> u32 {
    let total: u64 = rgba
        .chunks_exact(4)
        .flat_map(|pixel| &pixel[..3])
        .map(|&value| u64::from(value))
        .sum();
    let mean = (total / (rgba.len() as u64 / 4 * 3).max(1)) as u32;
    (STILL_MEAN * 256 / mean.max(1)).min(256)
}

fn backdrop_size(width: usize, height: usize) -> (usize, usize) {
    let (width, height) = (width.max(1), height.max(1));
    let w = BACKDROP_W.min(width);
    (w, (w * height / width).clamp(1, height))
}

/// The part of a `source`-shaped picture that covers `area` without changing
/// the picture's shape.
fn cover_uv((width, height): (u32, u32), area: RectPx) -> ([f32; 2], [f32; 2]) {
    let source = width.max(1) as f32 / height.max(1) as f32;
    let target = area.w.max(1) as f32 / area.h.max(1) as f32;
    let size = if target > source {
        [1.0, source / target]
    } else {
        [target / source, 1.0]
    };
    (size.map(|part| (1.0 - part) / 2.0), size)
}

/// The player's wide picture for a loading screen's `art`: for
/// `ls800ustates.shp`, `loading__ls800ustates.png`. RA2 mode's art of the
/// same name has a flag where Yuri's Revenge draws the map, and so its own,
/// `loading__ls800ustates_ra2.png`. None for a name that is not one plain
/// file's.
fn loading_picture(art: &str, ra2_mode: bool) -> Option<String> {
    let stem = art.rsplit_once('.').map_or(art, |(stem, _)| stem);
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let ra2 = if ra2_mode { "_ra2" } else { "" };
    (!stem.is_empty() && stem.chars().all(plain))
        .then(|| format!("loading__{}{ra2}.png", stem.to_ascii_lowercase()))
}

/// Where [`MovieBackdrop::around_dialog`] has a `source`-shaped picture.
fn area_around(source: (u32, u32), screen: RectPx, dialog: RectPx) -> RectPx {
    let shape = source.0 as f32 / source.1.max(1) as f32;
    let width = (dialog.h as f32 * shape).round() as i32;
    let width = width.min(screen.w).max(dialog.w);
    RectPx::new(dialog.x + (dialog.w - width) / 2, dialog.y, width, dialog.h)
}

/// The frame around a player's picture, of its height: what
/// [`MovieBackdrop::framed`] keeps of an edge.
const FRAME: f32 = 32.0 / 1536.0;

/// One edge in [`MovieBackdrop::framed`]: its place and the part of the
/// picture it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct FramePart {
    position: [f32; 2],
    size: [f32; 2],
    uv_origin: [f32; 2],
    uv_size: [f32; 2],
}

/// The two edges of a `source`-shaped picture that covering `area` cuts off
/// ([`cover_uv`]), at the scale of the rest. None where it cuts nothing.
fn cut_edges(source: (u32, u32), area: RectPx) -> Option<[FramePart; 2]> {
    let (uv_origin, uv_size) = cover_uv(source, area);
    let axis = uv_size.iter().position(|&part| part < 1.0)?;
    let position = [area.x as f32, area.y as f32];
    let size = [area.w as f32, area.h as f32];
    let (width, height) = (source.0.max(1) as f32, source.1.max(1) as f32);
    // The frame's share of the axis, and its length there once drawn.
    let share = [FRAME * height / width, FRAME][axis];
    let length = share * size[axis] / uv_size[axis];
    let edge = |at: f32, from: f32| {
        let mut part = FramePart { position, size, uv_origin, uv_size };
        part.position[axis] = at;
        part.size[axis] = length;
        part.uv_origin[axis] = from;
        part.uv_size[axis] = share;
        part
    };
    let start = position[axis];
    Some([edge(start, 0.0), edge(start + size[axis] - length, 1.0 - share)])
}

/// `rgba` averaged down to `to`, blurred and darkened.
fn blurred(
    rgba: &[u8],
    from: (usize, usize),
    to: (usize, usize),
    brightness: u32,
) -> Vec<u8> {
    let mut pixels = averaged(rgba, from, to);
    let mut scratch = pixels.clone();
    for _ in 0..BLUR_PASSES {
        box_blur(&pixels, &mut scratch, to, (1, 0));
        box_blur(&scratch, &mut pixels, to, (0, 1));
    }
    pixels
        .iter()
        .flat_map(|rgb| {
            let [r, g, b] = rgb.map(|value| (value * brightness / 256) as u8);
            [r, g, b, 255]
        })
        .collect()
}

/// Each texel is the mean of the source pixels under it. `to` is no larger
/// than `from` on either axis, so every texel has some.
fn averaged(rgba: &[u8], from: (usize, usize), to: (usize, usize)) -> Vec<[u32; 3]> {
    let mut out = Vec::with_capacity(to.0 * to.1);
    for ty in 0..to.1 {
        let rows = ty * from.1 / to.1..(ty + 1) * from.1 / to.1;
        for tx in 0..to.0 {
            let columns = tx * from.0 / to.0..(tx + 1) * from.0 / to.0;
            let mut sum = [0u32; 3];
            for y in rows.clone() {
                let row = &rgba[(y * from.0 + columns.start) * 4..(y * from.0 + columns.end) * 4];
                for pixel in row.chunks_exact(4) {
                    for (total, &value) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(value);
                    }
                }
            }
            let count = (rows.len() * columns.len()).max(1) as u32;
            out.push(sum.map(|total| total / count));
        }
    }
    out
}

/// One box blur along `step`, the edge texels repeated past the edge.
fn box_blur(
    from: &[[u32; 3]],
    to: &mut [[u32; 3]],
    (width, height): (usize, usize),
    step: (usize, usize),
) {
    let radius = BLUR_RADIUS as isize;
    let at = |base: usize, offset: isize, step: usize, len: usize| {
        (base as isize + offset * step as isize).clamp(0, len as isize - 1) as usize
    };
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u32; 3];
            for offset in -radius..=radius {
                let column = at(x, offset, step.0, width);
                let row = at(y, offset, step.1, height);
                for (total, value) in sum.iter_mut().zip(from[row * width + column]) {
                    *total += value;
                }
            }
            to[y * width + x] = sum.map(|total| total / (2 * BLUR_RADIUS as u32 + 1));
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn the_backdrop_covers_its_area_without_changing_the_pictures_shape() {
        // The menu movie over the 1080p page left of the panel keeps its full
        // width and loses the same share at the top and the bottom.
        let (origin, size) = cover_uv((632, 570), RectPx::new(0, 0, 1618, 1026));
        assert_eq!((origin[0], size[0]), (0.0, 1.0));
        assert!((origin[1] * 2.0 + size[1] - 1.0).abs() < 1e-6);
        let shown = 632.0 / (570.0 * size[1]);
        assert!((shown - 1618.0 / 1026.0).abs() < 1e-3);
        let (origin, size) = cover_uv((800, 400), RectPx::new(0, 0, 100, 100));
        assert_eq!((origin, size), ([0.25, 0.0], [0.5, 1.0]));
    }

    #[test]
    fn the_backdrop_darkens_evenly_and_blurs_an_edge() {
        let (width, height) = (632, 570);
        let flat = [200u8, 100, 50, 255].repeat(width * height);
        let to = backdrop_size(width, height);
        assert_eq!(to, (64, 57));
        let out = blurred(&flat, (width, height), to, MOVIE_BRIGHTNESS);
        assert!(out.chunks_exact(4).all(|pixel| pixel == [89, 44, 22, 255]));

        let edge: Vec<u8> = (0..width * height)
            .flat_map(|index| [if index % width < width / 2 { 0 } else { 255 }; 4])
            .collect();
        let out = blurred(&edge, (width, height), to, MOVIE_BRIGHTNESS);
        let row: Vec<u8> = (0..to.0).map(|x| out[x * 4]).collect();
        assert!(row.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(row[to.0 / 2 - 2] > 0 && row[to.0 / 2 + 1] < row[to.0 - 1]);
        // A clip smaller than the backdrop keeps its own size.
        assert_eq!(backdrop_size(3, 2), (3, 2));
        assert_eq!(blurred(&[255; 24], (3, 2), (3, 2), 256).len(), 24);
    }

    #[test]
    fn the_players_picture_is_read_as_it_is_and_a_bad_one_is_left_out() {
        let name = format!("vera20k-menu-background-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        assert!(player_picture(&folder, PLAYER_PICTURE).is_none());

        let path = folder.join(PLAYER_PICTURE);
        image::RgbaImage::from_pixel(16, 9, image::Rgba([200, 10, 5, 128]))
            .save_with_format(&path, image::ImageFormat::Png)
            .unwrap();
        let picture = player_picture(&folder, PLAYER_PICTURE).unwrap();
        // Another page's name is another file.
        let own = WidePage::Skirmish.picture();
        assert!(player_picture(&folder, own).is_none());
        assert_eq!(picture.dimensions(), (16, 9));
        assert!(picture.pixels().all(|pixel| pixel.0 == [200, 10, 5, 255]));
        // A 16:9 picture covers a 16:9 window whole.
        let (origin, size) = cover_uv(picture.dimensions(), RectPx::new(0, 0, 1920, 1080));
        assert!(origin.iter().all(|part| part.abs() < 1e-6));
        assert!(size.iter().all(|part| (part - 1.0).abs() < 1e-6));

        std::fs::write(&path, b"not a picture").unwrap();
        assert!(player_picture(&folder, PLAYER_PICTURE).is_none());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_page_takes_its_own_picture_before_the_shared_one_and_reads_each_once() {
        let reads = std::cell::RefCell::new(Vec::new());
        let own = WidePage::Options.picture();
        let load = |there: &'static [&'static str]| {
            let reads = &reads;
            move |name: &'static str| {
                reads.borrow_mut().push(name);
                there.contains(&name).then_some(name)
            }
        };
        let both = load(&["MenuBackground-Options.png", PLAYER_PICTURE]);
        let shared_only = load(&[PLAYER_PICTURE]);
        let neither = load(&[]);

        // Its own: the shared one is not read.
        let (cell, shared) = (OnceLock::new(), OnceLock::new());
        for _ in 0..2 {
            let shown = first_picture(&cell, &shared, WidePage::Options, &both);
            assert_eq!(shown, Some(&own));
        }
        assert_eq!(reads.take(), [own]);

        // Without its own, or with a damaged one: the shared picture, which
        // the next page does not read again.
        for page in [WidePage::Options, WidePage::Skirmish] {
            let cell = OnceLock::new();
            for _ in 0..2 {
                let shown = first_picture(&cell, &shared, page, &shared_only);
                assert_eq!(shown, Some(&PLAYER_PICTURE));
            }
        }
        assert_eq!(
            reads.take(),
            [own, PLAYER_PICTURE, WidePage::Skirmish.picture()]
        );

        // Neither, looked for once.
        let (cell, shared) = (OnceLock::new(), OnceLock::new());
        for _ in 0..2 {
            assert!(first_picture(&cell, &shared, WidePage::Options, &neither).is_none());
        }
        assert_eq!(reads.take(), [own, PLAYER_PICTURE]);
    }

    #[test]
    fn a_picture_around_the_movie_is_centred_on_it_and_fills_the_screen() {
        for (w, h) in [(1280, 720), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(3440, 1440), (3840, 2160), (5120, 1440)])
        {
            let layout = crate::ui::main_menu_shell::compute_wide_layout(w, h).unwrap();
            let page = layout.page();
            let (screen, movie) = (page.screen, page.movie);
            let source = (2752, 1536);
            let tiles = tiles_around(source, screen, movie).unwrap();

            // No gap, no overlap, the whole width.
            let mut x = screen.x as f32;
            for tile in &tiles {
                assert!((tile.x - x).abs() < 0.01, "{w}x{h}");
                x = tile.x + tile.w;
            }
            assert!((x - (screen.x + screen.w) as f32).abs() < 0.01, "{w}x{h}");
            // Each shows the picture at its own shape, as tall as the movie,
            // and goes on where the last one ended.
            let tile_w = movie.h as f32 * 2752.0 / 1536.0;
            for tile in &tiles {
                assert!((tile.w / tile.u_size.abs() - tile_w).abs() < 0.1, "{w}x{h}");
            }
            for pair in tiles.windows(2) {
                let end = pair[0].u + pair[0].u_size;
                assert!((end - pair[1].u).abs() < 1e-4, "{w}x{h}");
                assert!(pair[0].u_size * pair[1].u_size < 0.0, "{w}x{h}");
            }
            // The middle of the picture is the middle of the movie, unmirrored.
            let middle = movie.x as f32 + movie.w as f32 / 2.0;
            let under = |tile: &&Tile| tile.x <= middle && middle < tile.x + tile.w;
            let tile = tiles.iter().find(under).unwrap();
            assert!(tile.u_size > 0.0, "{w}x{h}");
            let u = tile.u + (middle - tile.x) / tile_w;
            assert!((u - 0.5).abs() < 1e-4, "{w}x{h}");
        }
    }

    #[test]
    fn a_picture_that_would_hide_behind_the_movie_is_not_put_around_it() {
        let (screen, movie) = (
            RectPx::new(0, 0, 1920, 1080),
            RectPx::new(240, 0, 1138, 1026),
        );
        assert!(tiles_around((632, 570), screen, RectPx::new(240, 0, 632, 570)).is_none());
        assert!(tiles_around((1000, 1000), screen, movie).is_none());
        assert!(tiles_around((1600, 1200), screen, movie).is_some());
    }

    #[test]
    fn the_picture_beside_the_panel_meets_the_panel_and_the_lower_strip() {
        let spec = &crate::ui::movies_credits_shell::MOVIE_LIST_PAGE;
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let page = crate::ui::shell::menu_page::compute_wide_layout(spec, w, h).unwrap();
            let area = beside_panel(page.right_panel.top.x, page.scale);
            assert_eq!((area.x, area.y), (0, 0), "{w}x{h}");
            assert_eq!(area.w, page.right_panel.top.x, "{w}x{h}");
            assert_eq!(area.h, page.lower_strip.y, "{w}x{h}");
            if let Some(skirmish) = crate::ui::skirmish_shell::compute_wide_layout(w, h) {
                let panel_x = skirmish.right_panel.top.x;
                assert_eq!(beside_panel(panel_x, skirmish.scale), area, "{w}x{h}");
            }
        }
    }

    #[test]
    fn every_page_has_its_own_cell_and_file() {
        use WidePage::*;
        let pages = [MainMenu, SinglePlayer, Skirmish, Options, Movies, MovieList]
            .into_iter()
            .chain([ChooseMap, RandomMap, Setups])
            .chain([Campaign, CampaignRa2, LoadGame])
            .chain([LanLobby, RoomRandomMap])
            .chain([OnlineLogin, OnlineLobby, OnlineOptions])
            .chain([OnlineQuickMatch, OnlineWait])
            .chain([ScoreAllied, ScoreSoviet, ScoreSovietRa2, ScoreYuri])
            .chain([CampaignScoreAllied, CampaignScoreSoviet])
            .chain([CampaignScoreYuri])
            .chain([InGameAllied, InGameSoviet, InGameYuri])
            .collect::<Vec<_>>();
        assert_eq!(pages.len(), WidePage::COUNT);
        for (index, &page) in pages.iter().enumerate() {
            assert_eq!(page as usize, index);
            assert!(page.picture().starts_with("MenuBackground-"));
            assert!(page.picture().ends_with(".png"));
            let others = pages.iter().filter(|other| other.picture() == page.picture());
            assert_eq!(others.count(), 1);
        }
    }

    #[test]
    fn a_framed_picture_keeps_both_edges_that_covering_cuts_off() {
        let source = (2568, 1536);
        // The picture's own shape, at 1920x1080 with Zoom at 100%: nothing
        // to see of a cut.
        let (_, shown) = cover_uv(source, RectPx::new(0, 0, 1752, 1048));
        assert!(shown.iter().all(|&part| part > 0.999));
        assert_eq!(cut_edges(source, RectPx::new(0, 0, 2568, 1536)), None);
        for (w, h) in [(792, 508), (1112, 688), (3272, 1408), (1032, 768)] {
            let area = RectPx::new(5, 7, w, h);
            let (uv, shown) = cover_uv(source, area);
            let axis = usize::from(shown[1] < 1.0);
            let [first, last] = cut_edges(source, area).unwrap();
            let start = [5.0, 7.0][axis];
            let length = [w as f32, h as f32][axis];
            assert_eq!(first.position[axis], start, "{w}x{h}");
            let end = last.position[axis] + last.size[axis];
            assert!((end - start - length).abs() < 0.01, "{w}x{h}");
            assert_eq!(first.uv_origin[axis], 0.0);
            assert!((last.uv_origin[axis] + last.uv_size[axis] - 1.0).abs() < 1e-5);
            for part in [first, last] {
                // At the scale of the rest, whose other axis it shares.
                let scale = part.size[axis] / part.uv_size[axis];
                assert!((scale - length / shown[axis]).abs() < 0.1, "{w}x{h}");
                assert_eq!(part.uv_origin[1 - axis], uv[1 - axis]);
                assert_eq!(part.uv_size[1 - axis], shown[1 - axis]);
                assert!(part.size[axis] * 4.0 < length, "{w}x{h}");
            }
        }
    }

    /// A picture set installs as a mod: the selected mod's `widescreen`
    /// folder is the only source, and a mod without one, or no mod, leaves
    /// the settings folder.
    #[test]
    fn the_selected_mods_pictures_replace_the_players_own() {
        let root = std::env::temp_dir().join(format!("vera-wide-mod-{}", std::process::id()));
        let settings = root.join("settings");
        let with_pictures = root.join("Wide");
        let pictures = with_pictures.join("widescreen");
        std::fs::create_dir_all(&pictures).unwrap();
        let without = root.join("Gameplay");
        std::fs::create_dir_all(&without).unwrap();
        // A file of that name is no folder of pictures.
        std::fs::write(without.join("widescreen"), b"").unwrap();

        let from = |mod_dir, settings| folder_of(folder_in_mod(mod_dir), settings);
        for own in [Some(settings.as_path()), None] {
            assert_eq!(from(Some(&with_pictures), own).as_ref(), Some(&pictures));
            assert_eq!(from(Some(&without), own).as_deref(), own);
            assert_eq!(from(None, own).as_deref(), own);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_loading_picture_is_named_after_the_art_it_stands_for() {
        let name = |art, ra2| loading_picture(art, ra2);
        let png = |name: &str| Some(name.to_owned());
        assert_eq!(name("ls800ustates.shp", false), png("loading__ls800ustates.png"));
        assert_eq!(name("LS800Yuri.SHP", false), png("loading__ls800yuri.png"));
        let ra2 = png("loading__ls800ustates_ra2.png");
        assert_eq!(name("ls800ustates.shp", true), ra2);
        for other in ["", ".shp", "../x.shp", "a\\b.shp", "c:x.shp"] {
            assert_eq!(name(other, false), None, "{other}");
        }
    }

    #[test]
    fn a_picture_around_a_dialog_is_as_tall_and_centred_on_it() {
        let source = (2732, 1536);
        let area = |w: i32, h: i32| {
            let dialog = crate::ui::shell::geom::shell_scale(w, h).dialog_rect();
            let area = area_around(source, RectPx::new(0, 0, w, h), dialog);
            assert_eq!((area.y, area.h), (dialog.y, dialog.h), "{w}x{h}");
            let off = (2 * area.x + area.w) - (2 * dialog.x + dialog.w);
            assert!(off.abs() <= 1, "{w}x{h}");
            // Only ever cut at its sides, and so at the dialog's scale.
            let (_, shown) = cover_uv(source, area);
            assert!(shown[1] > 0.999, "{w}x{h}");
            area
        };
        assert_eq!(area(1920, 1080), RectPx::new(0, 0, 1920, 1080));
        assert_eq!(area(1920, 1200), RectPx::new(0, 0, 1920, 1200));
        for (w, h) in [(1280, 720), (1366, 768), (2560, 1440), (3840, 2160)] {
            let area = area(w, h);
            assert!(area.x.abs() <= 1 && (w - area.w).abs() <= 2, "{w}x{h}");
        }
        let wide = area(3440, 1440);
        assert!(wide.x > 400 && wide.w == 2561, "{wide:?}");
        // A picture narrower than the dialog covers it.
        let dialog = RectPx::new(240, 0, 1440, 1080);
        let screen = RectPx::new(0, 0, 1920, 1080);
        assert_eq!(area_around((600, 600), screen, dialog), dialog);
    }

    #[test]
    fn only_ra2_modes_soviet_score_has_a_second_picture() {
        use WidePage::*;
        for ra2 in [false, true] {
            assert_eq!(WidePage::score(0, ra2), [ScoreAllied]);
            assert_eq!(WidePage::score(2, ra2), [ScoreYuri]);
        }
        assert_eq!(WidePage::score(1, false), [ScoreSoviet]);
        assert_eq!(WidePage::score(1, true), [ScoreSovietRa2, ScoreSoviet]);
        let names = [0, 1, 2].map(|side| WidePage::campaign_score(side));
        assert_eq!(names, [CampaignScoreAllied, CampaignScoreSoviet, CampaignScoreYuri]);
    }

    #[test]
    fn a_still_is_darkened_to_read_text_over_and_a_dark_one_is_left_alone() {
        let flat = |value: u8| [value, value, value, 255].repeat(16);
        assert_eq!(still_brightness(&flat(112)), 64);
        assert_eq!(still_brightness(&flat(10)), 256);
        assert_eq!(still_brightness(&flat(0)), 256);
        assert_eq!(still_brightness(&[]), 256);
    }
}
