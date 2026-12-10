//! Match presentation owner (F12 `MatchPresentationState`): the per-match GPU
//! atlas set, the software cursor, and the map-view data the render paths read
//! each frame (terrain/overlay/waypoint/tag projections, house colors, and the
//! transient lighting view).
//!
//! Map-load handoff replaces per-map resources; the presentation owner remains
//! allocated while the shell is active.
//! Process-lifetime GPU objects live in `app::renderer_state::RendererState`.

use crate::util::time::Instant;
use std::collections::{BTreeMap, HashMap};

use crate::app::strings::Strings;
use crate::map::houses::{HouseColorMap, HouseRoster};
use crate::map::overlay::TerrainObject;
use crate::map::terrain::TerrainGrid;
use crate::render::bridge_atlas::BridgeAtlas;
use crate::render::overlay_atlas::OverlayAtlas;
use crate::render::radar::minimap::MinimapRenderer;
use crate::render::selection_overlay::SelectionOverlay;
use crate::render::sidebar_cameo_atlas::SidebarCameoAtlas;
use crate::render::sidebar_chrome::SidebarChromeSet;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::tile_atlas::TileAtlas;
use crate::render::unit_atlas::UnitAtlas;
use crate::rules::house_colors::{HouseColorIndex, RELATION_ALLY, RELATION_ENEMY, RELATION_SELF};
use crate::ui::sidebar::{SidebarChromeLayoutSpec, SidebarTab};

pub(crate) struct MatchPresentationState {
    pub(crate) frame_cache: super::frame_cache::PresentationFrameCache,
    pub(crate) unit_motion: super::unit_motion::UnitMotion,
    /// Native Techno+3CA waterline cache, captured by drawing and retained in
    /// the snapshot presentation supplement rather than simulation authority.
    /// A `RefCell`: the unit visitor writes it while the Display-order
    /// visitors share the match (`build_world_instances`).
    pub(crate) sinking_waterlines: std::cell::RefCell<crate::render::sinking::SinkingWaterlines>,
    /// The original voxel image caches and UseBuffer flag every voxel draw
    /// replays: which style and barrel pitch each type's stored images hold.
    /// A `RefCell`: the unit, debris, building and bullet visitors, all alive
    /// at once over the shared match, render through it in Display order.
    pub(crate) voxel_images: std::cell::RefCell<crate::render::voxel_image_cache::VoxelImageCache>,
    /// The skip table of the building bodies the view's left edge cuts in
    /// this picture, and the frames it decoded for them. A `RefCell`: the
    /// building and fogged-object visitors fill it over the shared match.
    pub(crate) zshape_skips: std::cell::RefCell<crate::render::zshape_skips::ZShapeSkips>,
    pub(crate) tile_atlas: Option<TileAtlas>,
    /// BUILDNGZ z-shape (`.SHA`, or `.SHP` in RA2 Mode) bound at group 2 of
    /// the Z-writing building draw.
    pub(crate) building_zshape: Option<crate::render::building_zshape::BuildingZShape>,
    pub(crate) unit_atlas: Option<UnitAtlas>,
    /// Palette + per-house RGB ramp GPU resources for the voxel sprite shader.
    pub(crate) palette_set: Option<crate::render::palette_textures::PaletteSet>,
    /// PALETTE.PAL as `surface_palette` parsed it; a world install empties it.
    pub(crate) surface_palette: std::cell::OnceCell<crate::assets::pal_file::Palette>,
    pub(crate) sprite_atlas: Option<SpriteAtlas>,
    /// The unit and sprite atlas growths rasterizing on workers.
    pub(crate) atlas_growth: crate::render::entity_atlas_growth::EntityAtlasGrowth,
    /// The changed looks the tick's tail checks the atlases against.
    pub(crate) atlas_check: crate::render::entity_atlas_growth::EntityAtlasCheck,
    /// An atlas refresh asked beside a lent tick, which the tick's tail runs
    /// (`sim_tick::refresh_entity_atlases`).
    pub(crate) atlas_refresh_owed: bool,
    pub(crate) overlay_atlas: Option<OverlayAtlas>,
    pub(crate) bridge_atlas: Option<BridgeAtlas>,
    pub(crate) sidebar_cameo_atlas: Option<SidebarCameoAtlas>,
    pub(crate) sidebar_chrome: Option<SidebarChromeSet>,
    /// This match's Ares `GraphicalText.Image/Palette` overlay art, rebuilt
    /// with the incoming world like the sidebar chrome. `None` keeps the
    /// process InitGame GRFXTXT art.
    pub(crate) outcome_banner_side_art: Option<crate::app::outcome_banner_art::OutcomeBannerArt>,
    /// This match's Ares `Text.*` superweapon status labels (hook 6CC2B0),
    /// resolved once with the incoming world: its Rules and the process
    /// string table stay fixed for the match. `None` unless Ares plays in
    /// the game (`RuleSet::ares`).
    pub(crate) ares_status_texts: Option<crate::app::presentation::sidebar_build::AresStatusTexts>,
    /// The cameo status strip's own labels, resolved with the Ares ones.
    pub(crate) status_texts: StatusTexts,
    /// The local country's own win/lose card from `[EndGameScreens]`, drawn in
    /// the same tactical slot as the retail banner. `None` keeps the native
    /// art; the player's Custom End Game Banner switch is read at draw time.
    pub(crate) end_game_banner: Option<crate::app::presentation::outcome_banner::EndGameBanner>,
    pub(crate) outcome_banner_presentation:
        crate::app::presentation::outcome_banner::OutcomeBannerPresentation,
    pub(crate) software_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
    /// RA2's menu arrow belongs to the graphics device and survives match loads.
    pub(crate) ra2_shell_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
    pub(crate) terrain_grid: Option<TerrainGrid>,
    /// Overlay entries from map for per-frame instance generation.
    pub(crate) overlays: crate::app::presentation::overlay_index::OverlayRenderIndex,
    /// Terrain objects from map for per-frame instance generation.
    pub(crate) terrain_objects: Vec<TerrainObject>,
    /// Overlay ID → type name mapping for atlas lookups at render time.
    pub(crate) overlay_names: BTreeMap<u8, String>,
    /// Exact SHP frame-header radar RGB for each native-selected overlay frame.
    pub(crate) overlay_radar_colors: HashMap<(u8, u8), [u8; 3]>,
    /// Owner name → house color index mapping for atlas key lookups.
    pub(crate) house_color_map: HouseColorMap,
    pub(crate) house_roster: HouseRoster,
    /// VERA "relation colours" toggle: when on, `relation_color_map` overrides
    /// each owner's player colour with its relation to the local house (self
    /// = blue, ally = green, enemy = red; passive houses keep their colour).
    /// Presentation only — never simulation input, so it cannot affect
    /// determinism, networking, or replays.
    pub(crate) relation_colors: bool,
    /// VERA "team colours" toggle (Alt+T): when on, `relation_color_map`
    /// instead draws each owner by its launch team, so one team shares one
    /// colour on the map and the radar. Mutually exclusive with
    /// [`Self::relation_colors`]; passive houses keep their colour.
    /// Presentation only, exactly like the relation toggle.
    pub(crate) team_colors: bool,
    /// Owner name (upper case) → its launch team (`None`: no team, or an
    /// observer). Filled once per match from the launch session, because
    /// teams never change during a match — `house_alliances()` does, and must
    /// not decide them. `None` until the first team-colour refresh.
    pub(crate) team_by_owner: Option<HashMap<String, Option<u8>>>,
    /// VERA's Super Weapon Building Timers: draw each provider building's
    /// Super countdown above it. Started from `[VERA]
    /// SuperweaponBuildingTimers=` when a scenario loads and flipped in a
    /// match by its hotkey command. Presentation only — every consumer is a
    /// draw, so it cannot affect determinism, networking, or replays.
    pub(crate) superweapon_building_timers: bool,
    /// VERA's Convenience Help: draw the quick status rows (building repair,
    /// ammo reload, more later) above friendly buildings and units. Started
    /// from `[VERA] ConvenienceHelp=` when a scenario loads and flipped in a
    /// match by Ctrl+Alt+H. Presentation only — every consumer is a draw, so
    /// it cannot affect determinism, networking, or replays.
    pub(crate) convenience_help: bool,
    /// Owner name → effective house-colour index under the relation-colours
    /// toggle ([`relation_house_colors`]). `None` while the toggle is off or
    /// there is no local house, so colour sites use `house_color_map`.
    pub(crate) relation_color_map: Option<HouseColorMap>,
    /// Bumped every time `relation_color_map` changes, so cached renderers
    /// (e.g. the minimap) can detect a relation-colours change and repaint even
    /// when the simulation is paused and nothing else would trigger a redraw.
    pub(crate) relation_color_generation: u64,
    pub(crate) lighting: super::lighting::MatchLighting,
    pub(crate) line_trails: super::line_trails::LineTrails,
    pub(crate) lasers: super::lasers::Lasers,
    /// Ares DisplayCredits labels. A `RefCell`: the tick admits them through
    /// the `Fn` bounty sink its frame-effect boundary calls (`sim_tick`).
    pub(crate) flying_credits: std::cell::RefCell<super::flying_credits::FlyingCredits>,
    pub(crate) talk_bubble: super::talk_bubble::TalkBubble,
    pub(crate) electric_bolts: super::electric_bolts::ElectricBolts,
    /// Process registry B04A60; ordinary kind1 beams copy their endpoints.
    pub(crate) radiation_beams: super::radiation_beams::RadiationBeams,
    /// The Main_Ticks the tactical effects above step on, and the last
    /// composite's clock ([`super::tactical_composite`]).
    pub(crate) tactical_composite: super::tactical_composite::TacticalComposite,
    /// The airstrike flare shades of the last composite, by designating Techno.
    pub(crate) airstrike_shades: super::airstrike_lines::AirstrikeShades,
    /// Process-lived native Tactical placement and superweapon ring fade
    /// states. Map loads replace map resources but keep these owners alive.
    pub(crate) placement_range_pulse: crate::app::presentation::radial_indicators::RangePulse,
    pub(crate) superweapon_range_pulse: crate::app::presentation::radial_indicators::RangePulse,
    /// Native process-lived FPS counter and detail hysteresis, never sim state.
    /// A `RefCell`: the particle, overlay-anim and light draws step it while
    /// they read the presentation through `&`.
    pub(crate) detail: std::cell::RefCell<super::detail::DetailState>,
    /// Ares' FPS counter switch (`Ares::bFPSCounter`, Ares.dll `100C0BB9`),
    /// process-lived and off at start; the FPSCounter command flips it
    /// ([`super::ares_tactical_text`]).
    pub(crate) ares_fps_counter: bool,
    /// The water and ore sparkles' per-cell PixelFX and clock.
    pub(crate) pixel_fx: crate::render::pixel_fx_sparkles::PixelFxCells,
    /// The client's AnimClass `+0x19D` for Supers' ChronoPlacement anims
    /// (`match_runtime::super_selection`): hidden anims, by id.
    pub(crate) hidden_super_anims: std::collections::BTreeSet<crate::sim::anim_class::AnimId>,
    /// The Supers' timer blinks (`SuperClass+0x40`, `+0x48`), by owner and
    /// type (`presentation::super_timers`).
    pub(crate) super_timer_blinks: crate::app::presentation::super_timers::TimerBlinks,
    /// The earliest clock ms a drawn 0 s Super line's blink flips at, as of
    /// the last timer draw (`presentation::super_timers::blink_due`).
    pub(crate) super_timer_next_flip_ms: Option<u64>,
    /// Local timer-list folding and scroll state, independent of simulation.
    pub(crate) super_timer_dock: crate::app::presentation::super_timers::TimerDock,
    /// The touch HUD's reported drawer, category dock, and safe-area rects
    /// (`[x, y, w, h]` window fractions) used to keep superweapon timers clear.
    pub(crate) touch_hud_rects: TouchHudRects,
    /// What the timer lines show this frame (`super_timers::update_super_timers`).
    pub(crate) super_timer_frame: crate::app::presentation::super_timers::TimerFrame,
    /// The outcome banner's drawing trees.
    pub(crate) outcome_banner_huds: crate::app::presentation::outcome_banner::BannerHuds,
    /// The layout edit mode's overlay tree.
    pub(crate) layout_edit_hud: crate::app::presentation::text_hud::TextHud,
    /// The tooltip's drawing tree.
    pub(crate) tooltip_hud: crate::app::presentation::text_hud::TextHud,
    /// The message rows' drawing tree.
    pub(crate) message_hud: crate::app::presentation::text_hud::TextHud,
    /// The timer lines' drawing tree.
    pub(crate) super_timer_hud: crate::app::presentation::text_hud::TextHud,
    pub(crate) combat_lights: crate::app::presentation::combat_lights::CombatLightRuntime,
    /// The sole client owner of native GScreenClass shake offsets; input
    /// events decay it and Simulation only sends ordered axis writes.
    pub(crate) screen_shake: super::screen_shake::ScreenShakeState,
    pub(crate) minimap: Option<MinimapRenderer>,
    /// Animated radar chrome — plays 33-frame open/close animation when radar gained/lost.
    pub(crate) radar_anim: Option<crate::render::radar::anim::RadarAnimState>,
    pub(crate) radar_movies: crate::app::radar_movie::RadarMovies,
    /// Computer opponents' skirmish talking heads. Presentation only: the
    /// simulation never reads it, and switching it off leaves every
    /// personality and trigger weight alone.
    pub(crate) commander_feedback: crate::app::commander_feedback::CommanderFeedback,
    pub(crate) chrono_screen: crate::app::chrono_screen::ChronoScreenPresentation,
    pub(crate) scenario_pause: crate::app::match_runtime::scenario_pause::ScenarioPauseClock,
    pub(crate) narrative_sync: crate::app::match_runtime::narrative_sync::NarrativeSync,
    /// Requested-versus-resolved atlas identity used to construct `radar_anim`.
    ///
    /// Kept beside the animation so tactical evidence never reconstructs
    /// provenance from the currently selected sidebar theme.
    pub(crate) radar_animation_source:
        Option<crate::render::sidebar_chrome::ResolvedSidebarChromeIdentity>,
    /// Content insets [left, top, right, bottom] derived from the transparent opening
    /// in radar.shp frame 0. Used to position the minimap inside the chrome housing.
    /// radar.shp pixels, which draw one-to-one in render pixels.
    pub(crate) radar_content_insets: Option<[u32; 4]>,
    /// Whether the local player currently has operational radar (power-gated).
    pub(crate) has_radar: bool,
    /// A loaded game's radar housing, held until the radar is built for it.
    pub(crate) loaded_radar_housing:
        Option<crate::sim::snapshot::saved_local_view::SavedRadarHousing>,
    /// Selection overlay renderer — highlights and drag rectangle.
    pub(crate) selection_overlay: Option<SelectionOverlay>,
    /// Phobos `[Phobos] DigitalDisplay.Enable` from the imported client
    /// profile.
    pub(crate) digital_display_enabled: bool,
    /// Phobos `[Phobos] ShowPlacementPreview` (source default true).
    pub(crate) show_placement_preview: bool,
    /// Phobos `[Phobos] ShowFlashOnSelecting` (source default false): gates
    /// `[AudioVisual] SelectionFlashDuration` on each local selection.
    #[cfg(feature = "phobos")]
    pub(crate) show_flash_on_selecting: bool,
    /// Phobos `uimd.ini [Sidebar] CenterPauseMenuBackground` (default no),
    /// applied to the active-game shell's background rectangle.
    pub(crate) center_pause_menu_background: bool,
    /// Phobos `[Phobos] ShowPowerPlantEnhancerRange` (source default false):
    /// the client half of the placement-time enhancer ring switch.
    pub(crate) show_power_plant_enhancer_range: bool,
    /// Phobos placement preview SHP cache for the current placing type. A
    /// `RefCell`: the placement-preview draw fills it over the shared match.
    pub(crate) placement_preview_art:
        std::cell::RefCell<super::placement_preview::PlacementPreviewArt>,
    /// Phobos left superweapon sidebar: `uimd.ini` settings, toggle state,
    /// filtered order and computed geometry.
    pub(crate) sw_sidebar: super::sw_sidebar::SwSidebarState,
    /// Loaded `[SIDE] SuperWeaponSidebar.*PCX` atlas for the current match.
    pub(crate) sw_sidebar_art: Option<crate::render::sw_sidebar_art::SwSidebarArt>,
    /// VERA experimental `PerFactoryQueues=yes`: the bottom production bar's
    /// layout, drawing lanes and client state (`presentation::per_factory_bar`).
    pub(crate) per_factory_bar: super::per_factory_bar::PerFactoryBarState,
    /// Experimental C&C 3-style Left Support Powers & Superweapons sidebar
    /// (`[VERA] LeftSupportPowerBar=yes`). Always compiled, runtime-gated.
    pub(crate) left_sw_bar: super::left_sw_bar::LeftSwBarState,
    /// PBEACON/RDRBEACN in each beacon row's House Convert, loaded with the
    /// world (`Init_BeaconArt 0x004309D0`).
    pub(crate) beacon_art: Option<crate::render::beacon_art::BeaconArt>,
    /// Authentic SHROUD.SHP sprite-based shroud edge renderer.
    /// GPU ABuffer — screen-resolution brightness texture for per-pixel shroud darkening.
    /// SHROUD.SHP brightness pixels blitted per-cell, then a full-screen multiply pass
    /// darkens the scene.
    pub(crate) shroud_buffer: Option<crate::render::shroud_buffer::ShroudBuffer>,
    /// Active map theater name (e.g., DESERT).
    pub(crate) theater_name: String,
    /// Active map theater extension (e.g., des).
    pub(crate) theater_ext: String,
    /// Target/action lines — colored lines from selected units to command destinations.
    pub(crate) target_lines: crate::app::presentation::target_lines::TargetLineState,
    // -- Reusable per-frame scratch buffers (avoid allocation each frame) --
    /// Cell body instance scratch vec — cleared and refilled each frame.
    pub(crate) cached_cell_body_instances: Vec<crate::render::batch::SpriteInstance>,
    /// The ground tile list of the last draw, handed back so the next draw
    /// fills the same allocation.
    pub(crate) cached_terrain_instances: Vec<crate::render::batch::SpriteInstance>,
    /// Animated power bar — segment-by-segment transition matching original PowerClass.
    pub(crate) power_bar_anim: crate::ui::sidebar::PowerBarAnimState,
    /// Persistent flash + mode state for in-game sidebar gadgets. Ticked from
    /// `sidebar_gadgets::update_sidebar_gadget_state` on every pass;
    /// read each frame by the sidebar view builder to pick SHP frame indices.
    pub(crate) sidebar_gadget_state: crate::ui::sidebar::gadget_flash::SidebarGadgetState,
    /// The match's chrome nodes on `dialog_ui`'s chrome layer
    /// (`input::chrome_input`).
    pub(crate) in_game_chrome: crate::app::input::chrome_input::InGameChrome,
    /// Retained immutable sidebar view plus its per-owner animated credit state.
    /// Consumers read the snapshot; explicit transitions rebuild it.
    pub(crate) sidebar_projection: crate::app::sidebar_projection::SidebarProjectionState,
    /// Active tab for the custom in-game sidebar.
    pub(crate) active_sidebar_tab: SidebarTab,
    /// The side's sidebar geometry in sidebar pixels: the original's, with
    /// the numbers the side's `veraui.ini` layout changes.
    pub(crate) sidebar_layout_spec: SidebarChromeLayoutSpec,
    /// The layouts this match uses: the mod's `veraui.ini` with the player's
    /// own laid over it (`presentation::player_layout`).
    pub(crate) match_layouts: crate::ui::match_layout::MatchLayoutFile,
    /// The mod's file as the loader parsed it.
    pub(crate) mod_layout_ini: Option<crate::rules::ini_parser::IniFile>,
    /// The player's own file's text, as read and as the edit mode changes it.
    pub(crate) player_layout_text: Vec<u8>,
    /// The layout edit mode, while it is on (`input::layout_edit`).
    pub(crate) layout_edit: Option<crate::app::input::layout_edit::LayoutEditState>,
    /// The buttons and texts the local side's layout adds.
    pub(crate) added_parts: std::sync::Arc<[crate::ui::added_parts::AddedPart]>,
    /// What the local side's layout gives the built-in parts' own code:
    /// the buttons' commands and the money counter's value and alignment.
    pub(crate) stock_parts: crate::app::presentation::layout_parts::StockParts,
    /// Their drawing trees, brought to `added_parts` as each frame draws.
    pub(crate) added_part_huds: crate::app::presentation::layout_parts::PartsHuds,
    /// The radar's minimap as a host area of a tree.
    pub(crate) minimap_hud: crate::app::presentation::picture_hud::AreaHud,
    /// The sidebar column's chrome and the bottom command bar, drawn by
    /// their nodes on `dialog_ui`'s chrome layer (`in_game_chrome`).
    pub(crate) chrome_paint: crate::app::presentation::sidebar_build::ChromePaint,
    /// The sidebar's texts and the observer's strip as drawing trees.
    pub(crate) sidebar_huds: crate::app::presentation::sidebar_build::SidebarHuds,
    /// The row each grid of build pictures the layout adds is scrolled to,
    /// by the grid's place in `added_parts`.
    pub(crate) added_grid_scroll: Vec<usize>,
    /// Shared tooltip service (study S1) — the model is clock-injected; only
    /// `input::tooltips` reads the wall clock.
    pub(crate) tooltips: crate::ui::tooltips::TooltipService,
    /// Epoch for the tooltip/message wall-clock (`now_ms` = elapsed since
    /// app construction).
    pub(crate) tooltip_epoch: Instant,
    /// In-game chat/system message surface (study §3.1) — re-anchored to the
    /// tactical viewport per frame by `input::messages`.
    pub(crate) message_list: crate::ui::messages::MessageList,
    /// The in-battle chat target and chat mask, beside the list whose edit
    /// line they route.
    pub(crate) chat: crate::app::input::chat::ChatState,
    /// The client's `BeaconManagerClass` (`0x0089C3B0`): placed and received
    /// multiplayer beacons, outside the world hash and saved games.
    pub(crate) beacons: crate::app::match_runtime::beacons::BeaconManager,
    /// In-scenario modal state — the port of gamemd's in-scenario state
    /// variable. Owns the in-game menu, the abort-mission confirmation and the
    /// menu's child dialogs (Sound, Keyboard, Surrender, Diplomacy).
    pub(crate) in_game_menu: crate::ui::pause_menu::InGameMenuState,
    /// `[0x822CFC]`, State_Machine's admission latch: `Main_Game` sets it at
    /// each scenario start (`0x0048CE7E`) and a confirmed Abort clears it
    /// (`0x0048CAA1`); see `App::state_machine_admission`.
    pub(crate) modal_latch: bool,
    pub(crate) pause_menu_has_saves: bool,
    /// The controls of the open scenario modal (B5/BBA/FF, B6, 0x73, 0x10C
    /// and the Surrender box), rebuilt at every in-scenario state change.
    pub(crate) dialog_ui: crate::ui::shell::controller::DialogController,
    /// The connection dialog 0xEA's controls, over whatever modal is open.
    pub(crate) connection_ui: crate::ui::shell::controller::DialogController,
    /// The template 4F10E0 chose when state 1 last opened; it stays for that
    /// dialog's lifetime.
    pub(crate) pause_menu_template: crate::ui::shell::pause_menu::PauseMenuTemplate,
    /// FF's trackbars (WOL in-game menu), recreated on every state-1 entry.
    pub(crate) internet_pause: crate::app::input::pause_menu::InternetPauseControls,
    /// VERA's Options pages on the in-game menu, while it is open.
    pub(crate) options_page: Option<crate::app::input::pause_menu::InGameOptionsPage>,
    /// The page the menu showed when it left for one of its dialogs, which it
    /// returns to. `None` from play: Escape opens on Game Controls.
    pub(crate) options_page_category: Option<crate::ui::main_menu_dialogs::options::Category>,
    /// What B6 init (4F1840) made of control712 when the dialog last opened;
    /// its stored results stay for that dialog's lifetime.
    pub(crate) abort_secondary: crate::ui::shell::abort::AbortSecondary,
    pub(crate) sound_dialog: Option<crate::ui::shell::sound::SoundState>,
    /// The page 0x73 shows of VERA's paged rows.
    pub(crate) diplomacy_page: crate::ui::shell::paging::RowPage,
    /// `[0xB04CA0]`: the briefing text 0x10C shows, resolved once at open.
    pub(crate) restate_text: String,
    pub(crate) saved_game_browser:
        Option<crate::ui::skirmish_shell::SavedSeedBrowserState<std::path::PathBuf>>,
    /// What BBB's init (4E1FE0) reads when the menu opens: the [Options]
    /// values, the speed context and whether the Game Speed row shows.
    /// `game_speed` mirrors the world's speed, which BBB's init reads again
    /// (`app::input::in_game_options`); a moved Game Speed on the menu's Game
    /// Controls page queues an authoritative transition on close. VERA: under
    /// the relay's clock it is the speed players set there, and a moved one
    /// asks the relay (relay README "Speed").
    pub(crate) in_game_options: crate::ui::shell::in_game_options_state::InGameOptionsState,
}

impl MatchPresentationState {
    /// Cached [`PresentationFrame`] for `host` (frozen while lent, lazily
    /// captured when home and never stale across writes).
    pub(crate) fn frame(
        &self,
        host: &crate::app::match_runtime::sim_host::SimHost,
    ) -> Option<std::sync::Arc<super::frame::PresentationFrame>> {
        self.frame_cache.frame(host)
    }

    /// Capture the current home frame before a draw (and the debug world copy).
    pub(crate) fn ensure_frame(
        &mut self,
        host: &mut crate::app::match_runtime::sim_host::SimHost,
    ) {
        self.frame_cache.ensure_frame(host);
    }

    /// Explicitly retire any cached presentation frame when a world is removed.
    pub(crate) fn retire_frame(&mut self) {
        self.frame_cache.retire_frame();
    }

    /// Prepare the presentation frame and world copy before lending a tick.
    pub(crate) fn prepare_lend(
        &mut self,
        host: &mut crate::app::match_runtime::sim_host::SimHost,
    ) -> crate::app::match_runtime::sim_host::LendPreparation {
        self.frame_cache.prepare_lend(host)
    }

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn radar_aperture(
        &self,
        frame: crate::ui::sidebar::SidebarFrame,
    ) -> Option<crate::ui::sidebar::Rect> {
        let view = self.sidebar_projection.view()?;
        Some(frame.rect_to_frame(view.layout.minimap_rect(&self.sidebar_layout_spec)))
    }

    pub(crate) fn shell_cursor(&self) -> Option<&crate::app::presentation::render::SoftwareCursor> {
        self.ra2_shell_cursor
            .as_ref()
            .or(self.software_cursor.as_ref())
    }

    /// PALETTE.PAL in gamemd's converted form, for every per-frame reader:
    /// action lines, lasers, bolts and the selected building's brackets. A
    /// missing archive is not remembered, so a later draw can still find it.
    pub(crate) fn surface_palette(
        &self,
        assets: Option<&crate::assets::asset_manager::AssetManager>,
    ) -> Option<&crate::assets::pal_file::Palette> {
        if let Some(palette) = self.surface_palette.get() {
            return Some(palette);
        }
        let bytes = assets?.get_ref("palette.pal")?;
        let palette = crate::assets::pal_file::Palette::from_bytes(bytes).ok()?;
        Some(self.surface_palette.get_or_init(|| palette))
    }

    /// The house colours drawing reads: the relation colours while that
    /// toggle has a map, else each owner's player colour.
    pub(crate) fn effective_house_color_map(&self) -> &HouseColorMap {
        self.relation_color_map
            .as_ref()
            .unwrap_or(&self.house_color_map)
    }

    /// The colour override the current toggle asks for, as `local_owner`
    /// sees it: the relation view while Alt+A is on, the same view with each
    /// enemy team in its own colour while Alt+T is, and nothing while both
    /// are off. `teams` is the match's cached [`Self::team_by_owner`] and
    /// `enemy_teams` the rules' palette
    /// ([`crate::rules::team_colors`]); without either, the team view falls
    /// back to the plain relation view rather than guessing.
    pub(crate) fn colour_override(
        &self,
        sim: &crate::sim::world::Simulation,
        local_owner: Option<&str>,
        teams: Option<&HashMap<String, Option<u8>>>,
        enemy_teams: &crate::rules::team_colors::EnemyTeamPalette,
    ) -> Option<HouseColorMap> {
        if self.team_colors {
            team_house_colors(sim, &self.house_color_map, local_owner, teams, enemy_teams)
        } else if self.relation_colors {
            relation_house_colors(sim, &self.house_color_map, local_owner)
        } else {
            None
        }
    }

    /// Publish `map` as the override drawing reads. The generation moves only
    /// when a colour changes, so a paused frame still repaints when the
    /// toggle flips.
    pub(crate) fn set_colour_override(&mut self, map: Option<HouseColorMap>) {
        if map != self.relation_color_map {
            self.relation_color_map = map;
            self.relation_color_generation = self.relation_color_generation.wrapping_add(1);
        }
    }
}

/// Each owner's colour under the relation-colours toggle, as `local_owner`
/// sees the houses: its own blue, its allies green, everyone else red.
/// Passive houses (civilians, tech buildings) and owners the world does not
/// know keep their own colour. `None` without a local house: an observer's
/// houses keep their player colours.
pub(crate) fn relation_house_colors(
    sim: &crate::sim::world::Simulation,
    house_colors: &HouseColorMap,
    local_owner: Option<&str>,
) -> Option<HouseColorMap> {
    let local = local_owner?;
    let allied = crate::map::houses::ally_test(sim.house_alliances().as_map(), local);
    Some(
        house_colors
            .iter()
            .map(|(owner, &color)| {
                let color = if passive_house(sim, owner) {
                    color
                } else if owner.eq_ignore_ascii_case(local) {
                    RELATION_SELF
                } else if allied(owner.as_str()) {
                    RELATION_ALLY
                } else {
                    RELATION_ENEMY
                };
                (owner.clone(), color)
            })
            .collect(),
    )
}

/// Each owner's colour under the team-colours toggle, as `local_owner` sees
/// it. The relation view comes first and is unchanged: your own house blue,
/// your allies green. What changes is the enemy side, where every launch team
/// takes its own colour from the rules' palette
/// ([`crate::rules::team_colors`]) instead of the single hostile red, so a
/// large battle shows which team a dot on the radar belongs to.
///
/// Enemy teams take the palette in rank order — lowest team first, the local
/// team skipped — so the first enemy team is the red the relation view uses
/// and a one-enemy match looks exactly like Relation Colours. An enemy the
/// lobby left off every team then takes a colour no team holds, drawn from
/// its own name so it stays put; once the palette is spent it shares, as the
/// lobby's Random colour does. Passive houses keep their own colour, and an
/// observer (`None` local house) keeps the player colours.
pub(crate) fn team_house_colors(
    sim: &crate::sim::world::Simulation,
    house_colors: &HouseColorMap,
    local_owner: Option<&str>,
    teams: Option<&HashMap<String, Option<u8>>>,
    palette: &crate::rules::team_colors::EnemyTeamPalette,
) -> Option<HouseColorMap> {
    let local = local_owner?;
    let allied = crate::map::houses::ally_test(sim.house_alliances().as_map(), local);
    let team_of_owner = |owner: &str| teams.and_then(|teams| team_of(teams, owner));

    // Only the teams that will actually be painted rank: an enemy team's own
    // number decides where it sits, so the lowest hostile team takes the first
    // colour whatever its number is. The player's team and any team already on
    // the player's side are skipped rather than consuming a slot, or the red
    // would land on a house drawn blue.
    let ranks = crate::rules::team_colors::enemy_team_ranks(
        house_colors.keys().filter_map(|owner| {
            (!passive_house(sim, owner)
                && !owner.eq_ignore_ascii_case(local)
                && !allied(owner.as_str()))
            .then(|| team_of_owner(owner))
            .flatten()
        }),
        None,
    );

    // Teamless enemies pick from what the teams did not take, in name order so
    // the shrinking free list is handed out the same way on every frame.
    let mut taken: Vec<HouseColorIndex> = ranks
        .values()
        .filter_map(|rank| palette.team_color(*rank))
        .collect();
    let mut teamless: Vec<&String> = house_colors
        .keys()
        .filter(|owner| {
            !passive_house(sim, owner)
                && !owner.eq_ignore_ascii_case(local)
                && !allied(owner.as_str())
                && team_of_owner(owner).is_none()
        })
        .collect();
    teamless.sort();
    let mut teamless_colors: HashMap<&str, HouseColorIndex> = HashMap::new();
    for owner in teamless {
        if let Some(color) = palette.teamless_color(owner, &taken) {
            taken.push(color);
            teamless_colors.insert(owner.as_str(), color);
        }
    }
    Some(
        house_colors
            .iter()
            .map(|(owner, &color)| {
                let color = if passive_house(sim, owner) {
                    color
                } else if owner.eq_ignore_ascii_case(local) {
                    RELATION_SELF
                } else if allied(owner.as_str()) {
                    RELATION_ALLY
                } else if let Some(entry) = team_of_owner(owner)
                    .and_then(|team| ranks.get(&team))
                    .and_then(|rank| palette.team_color(*rank))
                {
                    entry
                } else if let Some(&entry) = teamless_colors.get(owner.as_str()) {
                    entry
                } else {
                    RELATION_ENEMY
                };
                (owner.clone(), color)
            })
            .collect(),
    )
}

/// The launch team a house plays on, from the match's cached map.
fn team_of(teams: &HashMap<String, Option<u8>>, owner: &str) -> Option<u8> {
    teams.get(&owner.to_ascii_uppercase()).copied().flatten()
}

/// Whether `owner` is a passive house (civilians, tech buildings) or the
/// literal Neutral, which keeps its own colour under every recolour toggle.
fn passive_house(sim: &crate::sim::world::Simulation, owner: &str) -> bool {
    sim.interner().get(owner).is_none_or(|id| {
        sim.houses()
            .get(&id)
            .is_some_and(|house| house.multiplay_passive())
    }) || owner.eq_ignore_ascii_case("Neutral")
}

#[cfg(all(test, tests_app_presentation))]
mod relation_colour_tests {
    use super::*;
    use crate::rules::house_colors::HouseColorIndex;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    /// Passive houses keep their own colour, and an observer, with no house
    /// of its own, sees every player colour unchanged.
    #[test]
    fn relation_colours_spare_passive_houses_and_observers() {
        let mut sim = Simulation::with_seed(1);
        let mut colors = HouseColorMap::new();
        for (index, name) in ["Player", "Friend", "Foe", "Civ"].into_iter().enumerate() {
            let id = sim.intern(name);
            let mut house = HouseState::new(id, index as i32, None, true, 0, 10);
            house.set_multiplay_passive_for_test(name == "Civ");
            sim.register_house(house);
            colors.insert(name.to_owned(), HouseColorIndex(index as u8 + 3));
        }
        sim.house_alliances_mut_for_test()
            .insert("PLAYER".into(), ["FRIEND".into()].into());

        let seen = relation_house_colors(&sim, &colors, Some("Player")).unwrap();
        assert_eq!(seen["Player"], RELATION_SELF);
        assert_eq!(seen["Friend"], RELATION_ALLY);
        assert_eq!(seen["Foe"], RELATION_ENEMY);
        assert_eq!(seen["Civ"], colors["Civ"]);
        assert_eq!(relation_house_colors(&sim, &colors, None), None);
    }

    /// Team colours keep the relation view's own side and allies, give each
    /// enemy team the palette in rank order, and hand a teamless enemy a
    /// colour no team holds before it shares.
    #[test]
    fn team_colours_keep_self_blue_and_split_enemies_by_team() {
        let mut sim = Simulation::with_seed(2);
        let mut colors = HouseColorMap::new();
        for (index, name) in ["Player", "Mate", "Rival", "Other", "Stray", "Civ"]
            .into_iter()
            .enumerate()
        {
            let id = sim.intern(name);
            let mut house = HouseState::new(id, index as i32, None, true, 0, 10);
            house.set_multiplay_passive_for_test(name == "Civ");
            sim.register_house(house);
            colors.insert(name.to_owned(), HouseColorIndex(index as u8 + 3));
        }
        sim.house_alliances_mut_for_test()
            .insert("PLAYER".into(), ["MATE".into()].into());

        let mut teams: HashMap<String, Option<u8>> = HashMap::new();
        teams.insert("PLAYER".into(), Some(0));
        teams.insert("MATE".into(), Some(0));
        teams.insert("RIVAL".into(), Some(1));
        teams.insert("OTHER".into(), Some(2));
        teams.insert("STRAY".into(), None);
        teams.insert("CIV".into(), Some(1));

        // Three warm colours from the rules' palette, as `[Colors]` entries.
        let palette = crate::rules::team_colors::EnemyTeamPalette::with_entries(&[
            HouseColorIndex(5),
            HouseColorIndex(7),
            HouseColorIndex(9),
        ]);
        let seen =
            team_house_colors(&sim, &colors, Some("Player"), Some(&teams), &palette).unwrap();
        assert_eq!(seen["Player"], RELATION_SELF, "your own house stays blue");
        assert_eq!(seen["Mate"], RELATION_ALLY, "allies stay green");
        assert_eq!(
            seen["Rival"],
            palette.entries()[0],
            "first enemy team is red"
        );
        assert_eq!(
            seen["Other"],
            palette.entries()[1],
            "the second enemy team takes the next colour"
        );
        assert_eq!(
            seen["Stray"],
            palette.entries()[2],
            "a teamless enemy takes the colour no team holds"
        );
        // A passive house keeps its own colour even when its map team says
        // otherwise.
        assert_eq!(seen["Civ"], colors["Civ"]);

        // No local house: an observer keeps the player colours.
        assert_eq!(
            team_house_colors(&sim, &colors, None, Some(&teams), &palette),
            None
        );

        // A player with no team still sees the teams around them, ranked from
        // the lowest team.
        let mut teamless_player = teams.clone();
        teamless_player.insert("PLAYER".into(), None);
        let seen = team_house_colors(
            &sim,
            &colors,
            Some("Player"),
            Some(&teamless_player),
            &palette,
        )
        .unwrap();
        assert_eq!(seen["Player"], RELATION_SELF);
        assert_eq!(seen["Rival"], palette.entries()[0]);

        // No teams at all: every enemy is teamless and takes a palette colour,
        // never the self blue or the ally green.
        let seen = team_house_colors(&sim, &colors, Some("Player"), None, &palette).unwrap();
        assert_eq!(seen["Player"], RELATION_SELF);
        assert_eq!(seen["Mate"], RELATION_ALLY);
        for enemy in ["Rival", "Other", "Stray"] {
            assert!(
                palette.entries().contains(&seen[enemy]),
                "{enemy} takes a warm palette colour"
            );
        }

        // No warm colour in the rules: the view falls back to the relation
        // red rather than inventing one.
        let empty = crate::rules::team_colors::EnemyTeamPalette::default();
        let seen = team_house_colors(&sim, &colors, Some("Player"), Some(&teams), &empty).unwrap();
        assert_eq!(seen["Rival"], RELATION_ENEMY);
        assert_eq!(seen["Player"], RELATION_SELF);
    }
}

/// The cameo status strip's labels: `TXT_READY`, gamemd's strip draw's
/// `TXT_HOLD` ("On Hold") for suspended production, and
/// `SuperClass::NameReadiness6CC2B0`'s drain labels `TXT_CHARGING` and
/// `TXT_FIRESTORM_ON`. Resolved with the incoming world and after the string
/// table's labels change ([`crate::app::loading::transitions::resolve_status_texts`]),
/// not with every sidebar draw.
#[derive(Debug, Clone)]
pub(crate) struct StatusTexts {
    pub(crate) ready: String,
    pub(crate) hold: String,
    pub(crate) charging: String,
    pub(crate) active: String,
}

impl StatusTexts {
    pub(crate) fn resolve(strings: &Strings) -> Self {
        Self {
            ready: strings.label("TXT_READY", "Ready"),
            hold: strings.label("TXT_HOLD", "On Hold"),
            charging: strings.label("TXT_CHARGING", "Charging"),
            active: strings.label("TXT_FIRESTORM_ON", "Firestorm On"),
        }
    }
}

/// The labels while no string table is loaded.
impl Default for StatusTexts {
    fn default() -> Self {
        Self {
            ready: "Ready".to_owned(),
            hold: "On Hold".to_owned(),
            charging: "Charging".to_owned(),
            active: "Firestorm On".to_owned(),
        }
    }
}

/// Normalized `[x, y, w, h]` window-fraction rects reported by a touch HUD
/// overlay so `super_timers` can stay clear of its drawer, dock, and safe area.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TouchHudRects {
    drawer: Option<[f32; 4]>,
    dock: Option<[f32; 4]>,
    safe: Option<[f32; 4]>,
}

impl TouchHudRects {
    pub(crate) fn drawer(&self) -> Option<[f32; 4]> {
        self.drawer
    }

    pub(crate) fn dock(&self) -> Option<[f32; 4]> {
        self.dock
    }

    pub(crate) fn safe(&self) -> Option<[f32; 4]> {
        self.safe
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn is_empty(&self) -> bool {
        self.drawer.is_none() && self.dock.is_none() && self.safe.is_none()
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    fn normalize_rect(x: f32, y: f32, w: f32, h: f32) -> Option<[f32; 4]> {
        if !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite())
            || w <= 0.0
            || h <= 0.0
        {
            return None;
        }
        let left = x.clamp(0.0, 1.0);
        let top = y.clamp(0.0, 1.0);
        let right = (x + w).clamp(0.0, 1.0);
        let bottom = (y + h).clamp(0.0, 1.0);
        (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn set_drawer(&mut self, open: bool, x: f32, y: f32, w: f32, h: f32) {
        if !open {
            self.drawer = None;
        } else if let Some(rect) = Self::normalize_rect(x, y, w, h) {
            self.drawer = Some(rect);
        }
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn set_dock(&mut self, open: bool, x: f32, y: f32, w: f32, h: f32) {
        if !open {
            self.dock = None;
        } else if let Some(rect) = Self::normalize_rect(x, y, w, h) {
            self.dock = Some(rect);
        }
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn set_safe(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if let Some(rect) = Self::normalize_rect(x, y, w, h) {
            self.safe = Some(rect);
        }
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}
