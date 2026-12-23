//! The hidden `--map-picture` run. It loads one map the way the
//! `RA2_QUICKPLAY` sandbox does (a Battle with one house and no starting
//! forces), with the shroud and fog off, never advances it, and moves the
//! camera across the picture's rectangle, keeping one production frame at
//! each place. The frames' battlefields are shrunk into a picture
//! ([`super::canvas`]). The menus keep the part showing the place of the
//! map's own preview ([`super::placement`]), its ore and gem fields marked
//! ([`resource_fields`]); `--area view` keeps all of it unmarked, with the
//! start markers' JSON when asked ([`write_markers`]). Either is
//! written as a PNG. Once a static scene is captured, the helper can retire
//! its actors. The process ends with the picture.

use anyhow::{Context, Result, bail, ensure};

use crate::app::map_picture::canvas::{
    Canvas, Field, Picture, Place, Resource, Tile, WorldRect, tiles,
};
use crate::app::map_picture::{MapPictureRequest, PictureArea, placement};
use crate::app::loading::pump::LoadingRequest;
use crate::app::presentation::render::GameRenderOutput;
use crate::map::map_file::MapHeader;
use crate::map::preview::DecodedPreview;
use crate::ui::game_screen::GameScreen;
use crate::util::time::{Duration, Instant};

/// The hidden window's frame. 2048 is the largest edge every GPU allows
/// (wgpu's downlevel limit); the battlefield is this less the sidebar.
const FRAME: (u32, u32) = (2048, 2048);
/// How long a picture may take before the run gives up.
const TIMEOUT: Duration = Duration::from_secs(120);
/// Frames drawn at each camera place before the one kept, so the picture
/// never depends on work a frame starts, such as sprites first seen there
/// (`publish_entity_atlas_growth`).
const SETTLE_FRAMES: u32 = 2;
const PUMP_INTERVAL: Duration = Duration::from_millis(1);

/// Client scripts can query movement zones even during a frozen capture.
/// Keep full scenario initialization and callbacks for maps with scripts or UI.
fn preview_purpose(
    ini: &crate::rules::ini_parser::IniFile,
    static_art: bool,
) -> crate::sim::runtime::ScenarioPurpose {
    use crate::sim::runtime::ScenarioPurpose;
    if static_art
        && ini.section(crate::map::ext_module_pack::SECTION).is_none()
        && !ini.section_names().iter().any(|name| {
            crate::app::ui_modules::is_map_layout_section(name)
                || ini.section_or_empty(name).is_present("Picture")
        })
    {
        ScenarioPurpose::MapPicture
    } else {
        ScenarioPurpose::Play
    }
}

struct Plan {
    tiles: Vec<Tile>,
    canvas: Canvas,
    /// The battlefield's size in each frame (`tactical_viewport_size`).
    battlefield: (u32, u32),
    /// Where the map's own preview may sit ([`placement::candidates`]).
    candidates: Vec<Place>,
    /// What the menus' picture shows when the preview sits at none of them.
    fallback: WorldRect,
}

/// A map-picture run's state across the event loop's pumps.
pub(crate) struct MapPictureSession {
    request: MapPictureRequest,
    started_at: Instant,
    /// `[Header]`'s preview rectangle, when the map has one.
    header: Option<crate::map::preview::PreviewSourceBounds>,
    /// For the menus' picture, the map's `[Map]` rectangles and its own
    /// preview, when it has one.
    own: Option<(MapHeader, DecodedPreview)>,
    settle_frames: u32,
    plan: Option<Plan>,
    next_tile: usize,
    readback_armed: bool,
    outcome: Option<std::result::Result<(), String>>,
}

impl MapPictureSession {
    pub(crate) fn new(request: MapPictureRequest) -> Self {
        Self {
            request,
            started_at: Instant::now(),
            header: None,
            own: None,
            settle_frames: 0,
            plan: None,
            next_tile: 0,
            readback_armed: false,
            outcome: None,
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        FRAME
    }

    /// Check the map is the one asked for, and the Battle that loads it, for
    /// the hidden run to start ([`crate::app::hidden_run`]).
    pub(crate) fn prepare(
        &mut self,
        platform: &mut crate::app::PlatformState,
        batch: &mut crate::render::batch::BatchRenderer,
        picture_art: bool,
        config: &crate::app::config::Config,
        maps: &crate::app::maps::Maps,
        process_assets: &mut crate::app::process_assets::ProcessAssets,
    ) -> Result<LoadingRequest> {
        let config = config.game_config().context("VERA20k has no game folder")?;
        let assets = process_assets
            .manager()
            .context("the game's archives are not loaded")?;
        let loaded = crate::map::source::load_map_ini_by_name_or_path_with_assets(
            &config.paths.ra2_dir,
            self.request.map(),
            assets,
        )?;
        let mod_active = assets.mod_selected();
        let (_, sha256) = loaded
            .source
            .physical_identity()
            .context("the map is not a file")?;
        ensure!(
            sha256.eq_ignore_ascii_case(self.request.sha256()),
            "{} changed since its picture was asked for",
            self.request.map()
        );
        self.header =
            crate::map::scenario_menu::preview_source_bounds_from_verified_source(&loaded.ini);
        if self.request.area() == PictureArea::Preview {
            let preview = crate::map::preview::decode_preview_image_from_ini(&loaded.ini)
                .inspect_err(|error| log::warn!("{}'s own preview: {error}", self.request.map()))
                .ok()
                .flatten();
            self.own = crate::map::map_file::parse_header(&loaded.ini)
                .ok()
                .zip(preview);
        }

        let mut session = crate::app::initialize::quickplay_launch_session(
            self.request.map().to_owned(),
            maps.modes(),
        )
        .context("the game has no Battle mode")?;
        session.options.shroud = false;
        session.options.fog_of_war = false;
        crate::app::frontend::skirmish_session::prepare_external_skirmish_countries(
            process_assets,
            &session,
        );
        // A fixed seed, so a map always gets the same picture.
        let seed = crate::app::match_bootstrap::MatchSeed {
            value: 0,
            source: crate::app::match_bootstrap::MatchSeedSource::Controlled,
            seed_authority_certifying: false,
        };
        let purpose = preview_purpose(
            &loaded.ini,
            !mod_active && !picture_art && !crate::render::hd_art::pack_available(),
        );
        let world_only = purpose == crate::sim::runtime::ScenarioPurpose::MapPicture;
        if world_only {
            batch.use_static_preview_atlases();
        }
        platform.capture.start_map_picture(world_only, purpose);
        log::info!("Map preview: world only={world_only}");
        Ok(LoadingRequest::unverified_legacy_skirmish(session, seed))
    }

    /// Wait for the battle, then put the camera where the next frame goes.
    pub(crate) fn drive_before_render(
        &mut self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        screen: &GameScreen,
        match_state: &mut crate::app::match_runtime::state::MatchState,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> Result<()> {
        ensure!(self.outcome.is_none(), "the map picture already ended");
        ensure!(
            self.started_at.elapsed() < TIMEOUT,
            "the map picture took longer than {} seconds",
            TIMEOUT.as_secs()
        );
        match screen {
            GameScreen::Loading => return Ok(()),
            GameScreen::InGame => {}
            GameScreen::MissionResult { title, detail } => bail!("{title}: {detail}"),
            _ => bail!("{} did not load", self.request.map()),
        }
        if self.plan.is_none() {
            self.plan = Some(self.plan(platform, renderer, screen, match_state, settings)?);
            if platform.capture.scenario_purpose()
                == crate::sim::runtime::ScenarioPurpose::MapPicture
            {
                let world_only = platform.capture.world_only_preview();
                let host = &mut match_state.sim_runtime;
                if world_only {
                    let frame = match_state
                        .match_presentation
                        .frame(host)
                        .context("map picture requires an object frame")?;
                    frame.display_members(
                        &host
                            .runtime()
                            .context("missing map picture world")?
                            .simulation,
                    );
                }
                host.freeze_map_picture(world_only);
            }
            // The battle starts with the cursor at the battlefield's centre
            // (`loading::transitions`); it rests on the sidebar instead,
            // outside every frame's battlefield.
            match_state.input.set_cursor_position((FRAME.0 - 80) as f32, (FRAME.1 - 44) as f32);
        }
        let plan = self.plan.as_ref().expect("planned above");
        let camera = plan.tiles[self.next_tile].camera;
        let (width, height) = (
            renderer.render_width(screen) as f32,
            renderer.render_height(screen) as f32,
        );
        crate::app::input::camera::set_camera_position(
            &mut match_state.input,
            (camera.0 as f32, camera.1 as f32),
        );
        // Only the zoom: a map picture's camera stays where it is put.
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::clamp_camera_to_playable_area(
            platform,
            renderer,
            input,
            world,
            settings,
            width,
            height,
        );
        Ok(())
    }

    /// The frames that cover the asked area: all the camera can show, or for
    /// the menus every place the map's own preview may sit and `[Header]`'s
    /// rectangle, drawn at twice the picture's size so the part kept is as
    /// sharp as a picture of it alone.
    fn plan(
        &self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        screen: &GameScreen,
        match_state: &crate::app::match_runtime::state::MatchState,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> Result<Plan> {
        let view = crate::app::input::camera::tactical_view_area(&match_state.sim_runtime)
            .and_then(WorldRect::of_view_area)
            .context("the loaded map has no visible area")?;
        let fallback = view.preview_fallback(self.header.as_ref());
        let (fallback, candidates) = match (self.request.area(), &self.own) {
            (PictureArea::View, _) => (view, Vec::new()),
            (PictureArea::Preview, None) => (fallback, Vec::new()),
            (PictureArea::Preview, Some((map, preview))) => (
                fallback,
                placement::candidates(map, view, (preview.width, preview.height)),
            ),
        };
        let (largest_w, largest_h) = self.request.max_size();
        let (area, largest) = match placement::search_area(&candidates) {
            Some(search) => (
                search.union(fallback),
                (largest_w.saturating_mul(2), largest_h.saturating_mul(2)),
            ),
            None => (fallback, self.request.max_size()),
        };
        let battlefield = crate::app::input::camera::tactical_viewport_size(
            platform,
            renderer,
            screen,
            match_state.match_presentation.sidebar_layout_spec(),
            settings,
        );
        let tiles = tiles(area, battlefield);
        let canvas = Canvas::new(area, largest).context("the picture's area is empty")?;
        log::info!(
            "Drawing {} in {} frames: {area:?}, visible {view:?}, {} places for its own preview",
            self.request.map(),
            tiles.len(),
            candidates.len()
        );
        Ok(Plan {
            tiles,
            canvas,
            battlefield,
            candidates,
            fallback,
        })
    }

    /// The part of `picture` the menus show: the place where the map's own
    /// preview sits, in the preview's shape, so the picture replaces the
    /// preview without the map moving; else `fallback`.
    fn preview_place(
        &self,
        picture: &Picture,
        candidates: &[Place],
        fallback: WorldRect,
    ) -> (Place, Option<(u32, u32)>) {
        let found = self.own.as_ref().and_then(|(_, preview)| {
            let (place, score) = placement::locate(preview, picture, candidates)?;
            Some((place, score, (preview.width, preview.height)))
        });
        match found {
            Some((place, score, shape)) => {
                log::info!(
                    "{}'s own preview shows {place:?} (match {score:.2})",
                    self.request.map()
                );
                (place, Some(shape))
            }
            None => {
                log::info!(
                    "{}'s own preview matches no place; showing {fallback:?}",
                    self.request.map()
                );
                (Place::from(fallback), None)
            }
        }
    }

    /// Keep this frame once it has settled at its place and draws whole.
    pub(crate) fn observe_after_render(
        &mut self,
        world_only_preview: bool,
        frontend: &crate::app::frontend::state::FrontendState,
        match_state: &crate::app::match_runtime::state::MatchState,
        output: &GameRenderOutput,
    ) -> Result<bool> {
        if self.plan.is_none() || *frontend.chrome.screen() != GameScreen::InGame {
            return Ok(false);
        }
        // The hidden frame pump waits for atlas publication. Once the
        // first view has settled, moving across a frozen scene requires
        // no extra draws. The interactive sidebar is absent in this path.
        if (!world_only_preview || self.next_tile == 0) && self.settle_frames < SETTLE_FRAMES {
            self.settle_frames += 1;
            return Ok(false);
        }
        self.readback_armed = (world_only_preview
            || output
                .drawn_sidebar_view(&match_state.match_presentation)
                .is_some())
            && !match_state.paused()
            && !frontend.main_menu_dialog_open();
        Ok(self.readback_armed)
    }

    pub(crate) fn readback_timeout(&self) -> Result<Duration> {
        TIMEOUT
            .checked_sub(self.started_at.elapsed())
            .filter(|remaining| !remaining.is_zero())
            .context("the map picture ran out of time")
    }

    /// Add the kept frame; after the last one write the picture. True once
    /// the run is over.
    pub(crate) fn complete_after_readback(
        &mut self,
        renderer: &crate::app::renderer_state::RendererState,
        match_state: &crate::app::match_runtime::state::MatchState,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        process_assets: &crate::app::process_assets::ProcessAssets,
        format: wgpu::TextureFormat,
        pixels: &[u8],
    ) -> Result<bool> {
        ensure!(
            std::mem::take(&mut self.readback_armed),
            "a frame arrived that was not asked for"
        );
        // The readback hands every 8-bit colour frame over as BGRA bytes; an
        // RGBA one (`GpuContext::new_offscreen`'s, the Android helper's) was
        // swapped there.
        ensure!(
            matches!(
                format,
                wgpu::TextureFormat::Bgra8Unorm
                    | wgpu::TextureFormat::Bgra8UnormSrgb
                    | wgpu::TextureFormat::Rgba8Unorm
                    | wgpu::TextureFormat::Rgba8UnormSrgb
            ),
            "the frame is {format:?}, not an 8-bit colour frame"
        );
        let plan = self.plan.as_mut().context("no plan for the frame")?;
        // The renderer draws the world at the rounded camera (`update_camera`).
        let input = &match_state.input;
        let camera = (input.camera_x().round() as i32, input.camera_y().round() as i32);
        plan.canvas.add(
            plan.tiles[self.next_tile].fills,
            camera,
            pixels,
            renderer.gpu.config().width,
            plan.battlefield,
        );
        self.next_tile += 1;
        self.settle_frames = 0;
        if self.next_tile < plan.tiles.len() {
            return Ok(false);
        }
        let Plan {
            canvas,
            candidates,
            fallback,
            ..
        } = self.plan.take().expect("planned");
        let mut picture = canvas.finish();
        let (area, factor) = (picture.area, picture.factor);
        let (width, height, rgb) = match self.request.area() {
            PictureArea::View => (picture.width, picture.height, picture.rgb),
            PictureArea::Preview => {
                let (place, shape) = self.preview_place(&picture, &candidates, fallback);
                // Marked after the match, which compares the map's own
                // preview with the battlefield as drawn.
                picture.mark_fields(&resource_fields(match_state, overlay_registry));
                picture
                    .part(place, shape, self.request.max_size())
                    .context("the picture shows nothing of its place")?
            }
        };
        crate::app::map_picture::write_png(self.request.output(), width, height, &rgb)?;
        if let Some(path) = self.request.markers() {
            write_markers(path, match_state, process_assets, area, factor)?;
        }
        log::info!(
            "Wrote the {width}x{height} picture of {} in {:.1}s",
            self.request.map(),
            self.started_at.elapsed().as_secs_f32()
        );
        self.outcome = Some(Ok(()));
        Ok(true)
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.outcome.is_some()
    }

    pub(crate) fn next_wake_deadline(&self) -> Instant {
        Instant::now() + PUMP_INTERVAL
    }

    pub(crate) fn fail(&mut self, error: impl std::fmt::Display) {
        if self.outcome.is_none() {
            let error = error.to_string();
            log::error!("Map picture of {} failed: {error}", self.request.map());
            self.outcome = Some(Err(error));
        }
    }

    pub(crate) fn take_outcome(&mut self) -> Result<()> {
        match self.outcome.take() {
            Some(Ok(())) => Ok(()),
            Some(Err(error)) => bail!("{error}"),
            None => bail!("the map picture ended before it was written"),
        }
    }
}

/// Each ore and gem cell the map starts with, as the radar tells them apart,
/// at its centre on the terrain.
fn resource_fields(
    match_state: &crate::app::match_runtime::state::MatchState,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Vec<Field> {
    use crate::render::radar::minimap::{OverlayClassification, overlay_classification};
    let Some(view) = match_state.sim_view() else {
        return Vec::new();
    };
    let (Some(overlays), Some(terrain)) = (view.overlay_grid(), view.resolved_terrain()) else {
        return Vec::new();
    };
    let registry = overlay_registry;
    let (sub_x, sub_y) = crate::util::lepton::subcell_lepton_offset(None);
    overlays
        .iter_occupied()
        .filter_map(|(rx, ry, cell)| {
            let resource = match overlay_classification(cell.overlay_id?, registry) {
                OverlayClassification::Ore => Resource::Ore,
                OverlayClassification::Gem => Resource::Gems,
                _ => return None,
            };
            let level = terrain.cell(rx, ry)?.level;
            Some(Field {
                centre: crate::util::lepton::lepton_to_screen(rx, ry, sub_x, sub_y, level),
                resource,
            })
        })
        .collect()
}

/// Write `path` as JSON for tools/map_render.py: the whole picture's world
/// `area`, the world pixels across each of its pixels (`factor`), and each
/// multiplayer start waypoint with the mark the skirmish preview draws for a
/// start (`DrawStartPositions 0x00640710`): its 1-based number, the world
/// pixel at its cell's centre on the terrain, and the marker picture with
/// that pixel at `origin`.
fn write_markers(
    path: &std::path::Path,
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    area: WorldRect,
    factor: u32,
) -> Result<()> {
    use base64::Engine;
    let assets = process_assets
        .manager()
        .context("start markers need the process assets")?;
    let art = crate::render::skirmish_shell_chrome::start_marker_art(assets)
        .context("start marker art STARTBUT.SHP is unavailable")?;
    let font = crate::assets::fnt_file::FntFile::from_bytes(
        assets
            .get_ref("GAME.FNT")
            .context("start marker font GAME.FNT is unavailable")?,
    )
    .context("GAME.FNT")?;
    let view = match_state
        .sim_view()
        .context("start markers lost the simulation")?;
    let terrain = view
        .resolved_terrain()
        .context("start markers lost the terrain")?;
    let (sub_x, sub_y) = crate::util::lepton::subcell_lepton_offset(None);
    let mut markers = Vec::new();
    for (&index, &(rx, ry)) in view.session().mp_start_waypoints() {
        let cell = terrain
            .cell(rx, ry)
            .with_context(|| format!("start waypoint {index} at ({rx}, {ry}) has no cell"))?;
        let label = (index + 1).to_string();
        let picture =
            crate::app::frontend::skirmish_shell_render::start_marker_picture(&art, &font, &label)
                .with_context(|| format!("GAME.FNT cannot draw start number {label}"))?;
        let (x, y) = crate::util::lepton::lepton_to_screen(rx, ry, sub_x, sub_y, cell.level);
        let rgba = base64::engine::general_purpose::STANDARD.encode(&picture.rgba);
        let marker = serde_json::json!({"label": label, "anchor": [x as i32, y as i32],
            "picture": {"size": [picture.width, picture.height],
                "origin": [picture.origin.0, picture.origin.1], "rgba": rgba}});
        markers.push(marker);
    }
    let json = serde_json::json!({"area": [area.x, area.y, area.w, area.h], "factor": factor,
        "start_markers": markers});
    std::fs::write(path, serde_json::to_vec(&json)?)
        .with_context(|| format!("write {}", path.display()))
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::preview_purpose;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::runtime::ScenarioPurpose::{MapPicture, Play};

    #[test]
    fn scripted_map_previews_keep_full_scenario_initialization() {
        let plain = IniFile::from_str("[Map]\nTheater=TEMPERATE\n");
        assert_eq!(preview_purpose(&plain, true), MapPicture);
        assert_eq!(preview_purpose(&plain, false), Play);
        for section in [
            "[VeraWasm]\nMapUI=Overlay",
            "[VeraUI.Score]\nVisible=yes",
            "[MTNK]\nPicture=tank.png",
        ] {
            assert_eq!(
                preview_purpose(&IniFile::from_str(section), true),
                Play,
                "{section}"
            );
        }
    }
}
