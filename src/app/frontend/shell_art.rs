//! The shell's GPU art: the main menu's and the Skirmish shell's chrome
//! atlases, the dialog background pair the Skirmish atlas was built with,
//! the pictures behind a match's menus, and the selected map's preview with
//! its enlarged texture.
//!
//! The screens that show the chrome build it as they open
//! ([`ShellArt::ensure_main_menu_chrome`], `App::ensure_skirmish_shell_chrome`);
//! a match's start drops it ([`ShellArt::release_chrome`]), and a lost
//! device drops what holds its resources ([`ShellArt::drop_device_art`]).
//! The pages decide which preview the box shows; this owner makes and keeps
//! its texture.

use std::path::{Path, PathBuf};

use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::assets::asset_manager::AssetManager;
use crate::map::preview::DecodedPreview;
use crate::map::rmg::preview::PreviewImage;
use crate::render::batch::BatchTexture;
use crate::render::main_menu_shell_chrome::MainMenuShellChromeAtlas;
use crate::render::movie_backdrop::{PlayerPictures, WidePage};
use crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas;

/// The shell's art that outlives a page.
#[derive(Default)]
pub(crate) struct ShellArt {
    /// Built at startup, dropped while a match runs and built again for the
    /// first shell screen after it ([`Self::ensure_main_menu_chrome`]).
    main_menu_chrome: Option<MainMenuShellChromeAtlas>,
    /// The Skirmish shell's chrome, for the style and width it was built
    /// with ([`Self::build_skirmish_chrome`]).
    skirmish_chrome: Option<SkirmishShellChromeAtlas>,
    /// The `DialogBackground.Image/.Palette` pair the shell chrome atlas was
    /// built with. A game load that resolves a different pair drops the atlas
    /// so it rebuilds with the side's three dialog slots.
    dialog_background: Option<(String, String)>,
    /// VERA: the pictures behind a match's menus, read as the match starts
    /// and released as it retires ([`Self::prepare_in_game_pictures`]).
    in_game_pictures: PlayerPictures,
    /// The selected map's preview, drawn by Skirmish, the setup room, the
    /// co-op score page and the enlarged preview.
    map_preview: Option<SkirmishPreviewTexture>,
}

/// The texture the map preview box shows, and what it was made from.
pub(crate) struct SkirmishPreviewTexture {
    selected_map_idx: usize,
    texture: BatchTexture,
    /// The size the preview box fits: the texture's own, or for VERA's
    /// picture of the map, and the black awaiting it, the size of the map's
    /// own preview whose place it shows, so all fill the same rectangle.
    /// Without an own preview the black takes the picture's coming shape.
    width: u32,
    height: u32,
    /// Set when the texture holds a random-map setup preview rather than a
    /// chooser map's thumbnail, carrying the generation it was built from.
    setup_preview_generation: Option<u32>,
    /// Set when the texture holds a LAN guest's received `Preview.bin`,
    /// carrying its arrival number.
    received_preview: Option<u32>,
    /// Whether Options' HD Map Previews was on when a chooser map's texture
    /// was made; a change remakes it.
    hd_setting: bool,
    /// When the texture holds VERA's own picture of the map
    /// (`app::map_picture`) rather than the map's `[PreviewPack]`, the size
    /// of the preview box it was shrunk for.
    hd_picture: Option<(i32, i32)>,
    /// Set when the texture is black in the shape of the map's `[PreviewPack]`
    /// while VERA's picture of the map is drawn
    /// ([`ShellArt::show_map_awaiting_picture`]).
    awaits_picture: bool,
    /// The picture the texture was made from, at its own size, for the
    /// enlarged preview (`frontend::preview_zoom`).
    source: DecodedPreview,
    /// The enlarged preview's texture of `source`, and the size it was made
    /// for ([`ShellArt::make_zoom_texture`]).
    zoom: Option<(BatchTexture, (u32, u32))>,
    /// The map's briefing over the enlarged preview
    /// ([`crate::app::map_library::briefing`]), read when that first shows
    /// ([`ShellArt::read_map_briefing`]); known to be none for a received or
    /// generated picture.
    briefing: Option<Option<String>>,
}

impl ShellArt {
    /// The art the process starts with: the main menu's chrome when startup
    /// built it.
    pub(crate) fn new(main_menu_chrome: Option<MainMenuShellChromeAtlas>) -> Self {
        Self {
            main_menu_chrome,
            ..Self::default()
        }
    }

    pub(crate) fn main_menu_chrome(&self) -> Option<&MainMenuShellChromeAtlas> {
        self.main_menu_chrome.as_ref()
    }

    pub(crate) fn skirmish_chrome(&self) -> Option<&SkirmishShellChromeAtlas> {
        self.skirmish_chrome.as_ref()
    }

    pub(crate) fn in_game_pictures(&self) -> &PlayerPictures {
        &self.in_game_pictures
    }

    /// The map preview box's texture, while it shows one.
    pub(crate) fn map_preview(&self) -> Option<&SkirmishPreviewTexture> {
        self.map_preview.as_ref()
    }

    /// The main menu's chrome atlas, built here unless it is there.
    /// `Ok(false)` without the process asset manager; a failed build's error
    /// otherwise, which the caller shows (`App::ensure_main_menu_shell_chrome`).
    pub(crate) fn ensure_main_menu_chrome(
        &mut self,
        renderer: &RendererState,
        process_assets: &ProcessAssets,
    ) -> anyhow::Result<bool> {
        if self.main_menu_chrome.is_some() {
            return Ok(true);
        }
        let Some(assets) = process_assets.manager() else {
            log::warn!(
                "Could not prepare the main menu shell chrome: process asset manager is unavailable"
            );
            return Ok(false);
        };
        let started = crate::util::time::Instant::now();
        let atlas = crate::render::main_menu_shell_chrome::build_main_menu_shell_chrome_atlas(
            &renderer.gpu,
            &renderer.batch_renderer,
            assets,
        )?;
        log::info!(
            "Main-menu shell chrome built in {:.0} ms",
            started.elapsed().as_secs_f64() * 1e3
        );
        self.main_menu_chrome = Some(atlas);
        Ok(true)
    }

    /// Drop the Skirmish shell's chrome before a build of another style: a
    /// failed rebuild must not keep painting the old profile.
    pub(crate) fn drop_skirmish_chrome(&mut self) {
        self.skirmish_chrome = None;
    }

    /// Build the Skirmish shell's chrome atlas in `yr_original_style` and
    /// `wide`, with Ares' `extra_flags`, the player's pictures in
    /// `settings_dir`, and the dialog background the last game load resolved
    /// ([`Self::use_dialog_background`]). False when it cannot be built
    /// (`App::ensure_skirmish_shell_chrome`).
    pub(crate) fn build_skirmish_chrome(
        &mut self,
        renderer: &RendererState,
        assets: &AssetManager,
        yr_original_style: bool,
        extra_flags: &[String],
        wide: bool,
        settings_dir: Option<&Path>,
    ) -> bool {
        self.skirmish_chrome =
            crate::render::skirmish_shell_chrome::build_skirmish_shell_chrome_atlas(
                &renderer.gpu,
                &renderer.batch_renderer,
                assets,
                yr_original_style,
                extra_flags,
                self.dialog_background
                    .as_ref()
                    .map(|(image, palette)| (image.as_str(), palette.as_str())),
                wide,
                settings_dir,
            );
        self.skirmish_chrome.is_some()
    }

    /// A match starts. The Skirmish shell's chrome draws nothing in it until
    /// the in-game menu or a network dialog opens, and the main menu's until
    /// the first shell screen after it: each builds its atlas again then.
    pub(crate) fn release_chrome(&mut self) {
        self.skirmish_chrome = None;
        self.main_menu_chrome = None;
    }

    /// The dialog background `pair` a game load resolves
    /// (`Game_LoadUI_LoadSideData`). The Skirmish shell's chrome carries the
    /// side's three dialog slots, so a changed pair drops it and the next
    /// paint builds it again with the side's art.
    pub(crate) fn use_dialog_background(&mut self, pair: Option<(String, String)>) {
        if self.dialog_background != pair {
            self.dialog_background = pair;
            self.skirmish_chrome = None;
        }
    }

    /// VERA: the pictures behind a match's menus, from `folder`, with
    /// `page`'s read at once: the match's start decodes it, not its first
    /// Esc, which builds the Skirmish shell's art again for the frame it
    /// opens in.
    pub(crate) fn prepare_in_game_pictures(
        &mut self,
        renderer: &RendererState,
        folder: Option<PathBuf>,
        page: WidePage,
    ) {
        self.in_game_pictures = PlayerPictures::new(folder);
        let _ = (self.in_game_pictures).own(&renderer.gpu, &renderer.batch_renderer, page);
    }

    /// The match retires, and with it the pictures behind its menus.
    pub(crate) fn release_in_game_pictures(&mut self) {
        self.in_game_pictures = Default::default();
    }

    /// The preview box shows nothing until a page makes its preview again.
    pub(crate) fn clear_map_preview(&mut self) {
        self.map_preview = None;
    }

    /// A map's picture finished drawing (`app::map_picture`): a chooser
    /// preview made with HD Map Previews on that shows the map's own preview,
    /// or black while it waits, goes, so the page makes it again, with the
    /// picture when it is that map's.
    pub(crate) fn map_picture_drawn(&mut self) {
        if self
            .map_preview
            .as_ref()
            .is_some_and(|texture| texture.hd_setting && texture.hd_picture.is_none())
        {
            self.map_preview = None;
        }
    }

    /// A LAN guest whose map did not verify shows the host's `Preview.bin`
    /// (`received`: its arrival number and picture), or nothing until it
    /// arrives (`0x005E1D3B` skips a null preview). The texture stays while
    /// the same arrival shows.
    pub(crate) fn show_received_preview(
        &mut self,
        renderer: &RendererState,
        received: Option<(u32, &DecodedPreview)>,
    ) {
        let Some((arrival, preview)) = received else {
            self.map_preview = None;
            return;
        };
        if self
            .map_preview
            .as_ref()
            .is_some_and(|texture| texture.received_preview == Some(arrival))
        {
            return;
        }
        // Network admission bounds the format; the live device can request a
        // smaller edge limit, and an unavailable surface is refused.
        let preview = preview.clone();
        self.map_preview = SkirmishPreviewTexture::upload(renderer, preview).map(|texture| {
            SkirmishPreviewTexture {
                received_preview: Some(arrival),
                briefing: Some(None),
                ..texture
            }
        });
    }

    /// The random-map setup dialog's generated image of `map`
    /// (`generated`: the Generate it came from and the image), or nothing
    /// before the first Generate. The texture stays while the same
    /// generation shows.
    pub(crate) fn show_generated_preview(
        &mut self,
        renderer: &RendererState,
        map: usize,
        generated: Option<(u32, &PreviewImage)>,
    ) {
        let Some((generation, preview)) = generated else {
            self.map_preview = None;
            return;
        };
        if self
            .map_preview
            .as_ref()
            .is_some_and(|texture| texture.setup_preview_generation == Some(generation))
        {
            return;
        }
        let source = DecodedPreview {
            width: preview.width,
            height: preview.height,
            rgba: preview.rgba.clone(),
        };
        self.map_preview = SkirmishPreviewTexture::upload(renderer, source).map(|texture| {
            SkirmishPreviewTexture {
                selected_map_idx: map,
                setup_preview_generation: Some(generation),
                briefing: Some(None),
                ..texture
            }
        });
    }

    /// `map`'s own preview, `thumbnail` at its own size, or nothing without
    /// one or when the device cannot hold it. `hd_setting` is Options' HD Map
    /// Previews as it was made.
    pub(crate) fn show_map_thumbnail(
        &mut self,
        renderer: &RendererState,
        map: usize,
        hd_setting: bool,
        thumbnail: Option<DecodedPreview>,
    ) {
        self.map_preview = thumbnail
            .and_then(|thumbnail| SkirmishPreviewTexture::upload(renderer, thumbnail))
            .map(|texture| SkirmishPreviewTexture {
                selected_map_idx: map,
                hd_setting,
                ..texture
            });
    }

    /// Black in the shape the picture of `map` will fill, `shape` (the map's
    /// own preview's size where it has one), while VERA's picture of the map
    /// is drawn with HD Map Previews on: the start markers stand where the
    /// picture puts them. Nothing without a shape.
    pub(crate) fn show_map_awaiting_picture(
        &mut self,
        renderer: &RendererState,
        map: usize,
        shape: Option<(u32, u32)>,
    ) {
        // One black texel, which the box stretches over that shape's
        // rectangle as it would a picture.
        let black = DecodedPreview {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 255],
        };
        self.map_preview = shape
            .filter(|&(width, height)| width != 0 && height != 0)
            .and_then(|(width, height)| {
                let texture = SkirmishPreviewTexture::upload(renderer, black)?;
                Some(SkirmishPreviewTexture {
                    selected_map_idx: map,
                    width,
                    height,
                    hd_setting: true,
                    awaits_picture: true,
                    ..texture
                })
            });
    }

    /// VERA's own picture of `map` ([`picture_fits`]), for a preview box
    /// `preview_box` large that fits it as a `fit` picture, shrunk here by
    /// area to `shown`, the size the box shows it at.
    pub(crate) fn show_map_picture(
        &mut self,
        renderer: &RendererState,
        map: usize,
        hd_setting: bool,
        picture: DecodedPreview,
        fit: (u32, u32),
        shown: (i32, i32),
        preview_box: (i32, i32),
    ) {
        let texture = picture_texture(renderer, &picture, shown);
        self.map_preview = Some(SkirmishPreviewTexture {
            selected_map_idx: map,
            texture,
            width: fit.0,
            height: fit.1,
            setup_preview_generation: None,
            received_preview: None,
            hd_setting,
            hd_picture: Some(preview_box),
            awaits_picture: false,
            source: picture,
            zoom: None,
            briefing: None,
        });
    }

    /// The preview's map briefing, read with `read` of its map the first
    /// time the enlarged preview shows it.
    pub(crate) fn read_map_briefing(&mut self, read: impl FnOnce(usize) -> Option<String>) {
        if let Some(preview) = self.map_preview.as_mut()
            && preview.briefing.is_none()
        {
            preview.briefing = Some(read(preview.selected_map_idx));
        }
    }

    /// The enlarged preview's texture of the picture, made for drawing it
    /// `shown` large unless the one there was.
    pub(crate) fn make_zoom_texture(&mut self, renderer: &RendererState, shown: (i32, i32)) {
        let Some(preview) = self.map_preview.as_mut() else {
            return;
        };
        let size = (shown.0 as u32, shown.1 as u32);
        if preview
            .zoom
            .as_ref()
            .is_none_or(|(_, made_for)| *made_for != size)
        {
            let texture = picture_texture(renderer, &preview.source, shown);
            preview.zoom = Some((texture, size));
        }
    }

    /// The enlarged preview closed: its texture goes.
    pub(crate) fn release_zoom_texture(&mut self) {
        if let Some(preview) = self.map_preview.as_mut() {
            preview.zoom = None;
        }
    }

    /// Drop the old device's chrome atlases, map preview and menu pictures.
    /// The screens that show them make them again. Only the browser's
    /// graphics recovery (`app::graphics_recovery`) loses a device.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn drop_device_art(&mut self) {
        self.skirmish_chrome = None;
        self.main_menu_chrome = None;
        self.map_preview = None;
        self.in_game_pictures.forget_device_art();
    }
}

impl SkirmishPreviewTexture {
    /// `source` as a texture of its own size, a chooser map's thumbnail by
    /// default; none when the device cannot hold it.
    fn upload(renderer: &RendererState, source: DecodedPreview) -> Option<Self> {
        if !picture_fits(renderer, &source) {
            return None;
        }
        let (gpu, (width, height)) = (&renderer.gpu, (source.width, source.height));
        let texture = (renderer.batch_renderer).create_texture(gpu, &source.rgba, width, height);
        Some(Self {
            selected_map_idx: usize::MAX,
            texture,
            width,
            height,
            setup_preview_generation: None,
            received_preview: None,
            hd_setting: false,
            hd_picture: None,
            awaits_picture: false,
            source,
            zoom: None,
            briefing: None,
        })
    }

    /// The map the preview belongs to.
    pub(crate) fn map(&self) -> usize {
        self.selected_map_idx
    }

    /// The size the preview box fits, as width and height.
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn texture(&self) -> &BatchTexture {
        &self.texture
    }

    /// The enlarged preview's texture, while it shows.
    pub(crate) fn zoom_texture(&self) -> Option<&BatchTexture> {
        self.zoom.as_ref().map(|(texture, _)| texture)
    }

    /// The map's briefing, once read ([`ShellArt::read_map_briefing`]).
    pub(crate) fn briefing(&self) -> Option<&str> {
        self.briefing.as_ref().and_then(Option::as_deref)
    }

    /// Whether it holds a LAN guest's received `Preview.bin`.
    pub(crate) fn is_received(&self) -> bool {
        self.received_preview.is_some()
    }

    /// Whether it holds the random-map setup dialog's generated image.
    pub(crate) fn is_generated(&self) -> bool {
        self.setup_preview_generation.is_some()
    }

    /// Whether it is black while VERA's picture of its map is drawn.
    pub(crate) fn awaits_picture(&self) -> bool {
        self.awaits_picture
    }

    /// Whether it is the chooser's own preview of `map`, made with HD Map
    /// Previews `hd_setting` and, when it holds VERA's picture of the map,
    /// for a preview box `preview_box` large.
    pub(crate) fn shows_map(&self, map: usize, hd_setting: bool, preview_box: (i32, i32)) -> bool {
        // A setup-dialog preview happens to carry the selected index too, so it
        // has to be rejected explicitly or closing the dialog would leave the
        // generated image standing in for the chooser's own thumbnail.
        self.setup_preview_generation.is_none()
            && self.received_preview.is_none()
            && self.selected_map_idx == map
            && self.hd_setting == hd_setting
            && self.hd_picture.is_none_or(|size| size == preview_box)
    }
}

/// Whether the device can hold `picture` as one texture.
pub(crate) fn picture_fits(renderer: &RendererState, picture: &DecodedPreview) -> bool {
    let limit = renderer.gpu.device().limits().max_texture_dimension_2d;
    preview_fits_texture(picture.width, picture.height, picture.rgba.len(), limit)
}

fn preview_fits_texture(width: u32, height: u32, rgba_len: usize, maximum_side: u32) -> bool {
    width != 0
        && height != 0
        && width <= maximum_side
        && height <= maximum_side
        && u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(4))
            == Some(rgba_len as u64)
}

/// A texture of `picture` for drawing it `size` large: shrunk here by area
/// when that is smaller, else at its own size for the GPU's linear filter to
/// enlarge.
fn picture_texture(
    renderer: &RendererState,
    picture: &DecodedPreview,
    size: (i32, i32),
) -> BatchTexture {
    let shrunk = (size.0 > 0 && size.1 > 0 && (size.0 as u32) < picture.width).then(|| {
        let (width, height) = (size.0 as u32, size.1 as u32);
        let rgba = crate::render::area_scale::scale(
            &picture.rgba,
            picture.width as usize,
            picture.height as usize,
            width as usize,
            height as usize,
        );
        (width, height, rgba)
    });
    let (width, height, rgba) = match &shrunk {
        Some((width, height, rgba)) => (*width, *height, rgba.as_slice()),
        None => (picture.width, picture.height, picture.rgba.as_slice()),
    };
    let (_, texture) = renderer.batch_renderer.create_updatable_texture(
        renderer.gpu.device(),
        renderer.gpu.queue(),
        rgba,
        width,
        height,
        wgpu::FilterMode::Linear,
    );
    texture
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    #[test]
    fn received_preview_upload_respects_device_edges_and_exact_rgba_shape() {
        assert!(preview_fits_texture(1024, 1, 4096, 1024));
        assert!(!preview_fits_texture(1024, 1, 4096, 1023));
        assert!(!preview_fits_texture(1, 1024, 4096, 1023));
        assert!(!preview_fits_texture(1024, 1, 4095, 1024));
        assert!(!preview_fits_texture(0, 1, 0, 1024));
    }
}
