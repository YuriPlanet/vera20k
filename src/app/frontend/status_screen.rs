//! Asset-independent utility cards for load errors, generic loading/results,
//! and missing modal artwork. These are VERA presentation, not retail parity.
//!
//! The card is drawn from three sources only: a one-pixel fill texture for its
//! frame and rules, a baked radial-gradient texture for the buttons, and the
//! interface font for its type ([`crate::render::text_engine`]), which draws
//! GAME.FNT's style without GAME.FNT too ([`BitFont::without_fnt`]). Nothing
//! here reads a retail asset, so the card renders correctly when the game
//! installation is missing or incomplete — the situation it exists for.
//!
//! Look: black field, #FFFF00 type, and buttons carrying the Red Alert 2 read —
//! a #CE0000 core fading to black at the rim, edged in black and #FF0000.

use std::borrow::Cow;

use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::PhysicalKey;

use vera20k_gui::{DialogId, DialogKind, Gui, InputEvent, NodeKind, Prop, UiEvent, Value};

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::app::frontend::state::FrontendState;
use crate::app::input::precedence::{InputLayer, ModalPage, ScreenPage};
use crate::app::input::state::MatchInputState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::startup::Startup;
use crate::app::strings::Strings;
use crate::app::{App, AppState, BUILD_STAMP};
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::text_engine::fonts::{BASELINE, CAP_HEIGHT};
use crate::ui::asset_import::AssetImport;
use crate::ui::pause_menu::{InGameMenuState, ModalOutcome};
use crate::ui::shell::geom::RectPx;
use crate::util::folder_picker::Pick;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    Quit,
    BackToMenu,
    WatchReplay,
    Resume,
    Abort,
    Leave,
    /// Open the import dialog on the startup-failure card.
    ImportAssets,
    /// Ask the platform for the retail installation's folder, or a ZIP of it.
    Choose(Pick),
    /// Leave the import dialog.
    CancelImport,
    /// Dismiss the finished import dialog.
    CloseImport,
    /// Show the own game folder the startup-failure card asks the player to
    /// copy the game into (`StartupFiles::copy_game_to`).
    OpenGameFolder,
    /// Start again, which looks for the game anew (`app_bundle`).
    TryAgain,
}

impl Action {
    fn label(self, strings: &Strings) -> Cow<'_, str> {
        let (key, fallback) = match self {
            // VERA's own words: these cards show before, or without, the
            // game's string table.
            Self::Quit => return crate::i18n::tr("VERA:Quit").into(),
            Self::BackToMenu => return crate::i18n::tr("VERA:BackToMenu").into(),
            Self::WatchReplay => return crate::i18n::tr("VERA:WatchReplay").into(),
            Self::ImportAssets => return crate::i18n::tr("VERA:ImportGameFiles").into(),
            Self::Choose(Pick::Folder) => return crate::i18n::tr("VERA:ChooseFolder").into(),
            Self::Choose(Pick::Zip) => return crate::i18n::tr("VERA:ChooseZip").into(),
            Self::CancelImport => return crate::i18n::tr("VERA:Cancel").into(),
            Self::CloseImport => return crate::i18n::tr("VERA:Close").into(),
            Self::OpenGameFolder => return crate::i18n::tr("VERA:OpenGameFolder").into(),
            Self::TryAgain => return crate::i18n::tr("VERA:TryAgain").into(),
            // The game's own labels, on the in-game cards.
            Self::Resume => ("GUI:ResumeMission", "Resume Mission"),
            Self::Abort => ("GUI:AbortMission", "Abort Mission"),
            Self::Leave => ("GUI:Leave", "Quit"),
        };
        strings.label(key, fallback).into()
    }

    /// Escape's button: the one that backs out of the card.
    fn cancels(self) -> bool {
        matches!(
            self,
            Self::Resume | Self::Quit | Self::BackToMenu | Self::CancelImport | Self::CloseImport
        )
    }

    /// Carry out a pressed button ([`handle_event`]'s [`CardEvent::Pressed`]):
    /// an entry step, since a button can leave the match or its result.
    pub(crate) fn commit(self, state: &mut AppState, event_loop: &ActiveEventLoop) {
        match self {
            // A startup failure must not write defaults over the retail profile.
            Self::Quit => event_loop.exit(),
            Self::BackToMenu => App::leave_mission_result_screen(state),
            Self::WatchReplay => App::apply_step(
                state,
                crate::app::shell_main_menu::ClientStep::WatchReplay(
                    crate::app::frontend::shell_transition::ShellSlideKind::Score,
                ),
            ),
            Self::Resume => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                App::enter_in_game_menu_state(
                    &mut state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.persistence,
                    &mut state.settings,
                    InGameMenuState::Closed,
                )
            }
            Self::Abort => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                App::enter_in_game_menu_state(
                    &mut state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.persistence,
                    &mut state.settings,
                    InGameMenuState::AbortConfirm,
                )
            }
            Self::Leave => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                App::apply_in_game_modal_outcome(
                    &mut state.platform,
                    &state.config,
                    &state.renderer,
                    &state.diag,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.persistence,
                    &mut state.settings,
                    ModalOutcome::LeaveMatch { destruct: false },
                )
            }
            // The import dialog is self-contained: it owns the step, and the
            // picker itself belongs to the platform (`ui::asset_import`).
            Self::ImportAssets => {
                state.startup.asset_import_mut().open();
                state.platform.window.request_redraw();
            }
            Self::Choose(pick) => {
                if !crate::ui::asset_import::choose(pick) {
                    // No system picker opened. Say so on the card: a button
                    // that only writes to the log looks broken.
                    let reason = match pick {
                        Pick::Folder => "VERA:NoFolderPicker",
                        Pick::Zip => "VERA:NoZipPicker",
                    };
                    state
                        .startup
                        .asset_import_mut()
                        .fail(crate::i18n::tr(reason));
                }
                state.platform.window.request_redraw();
            }
            Self::CancelImport => {
                state.startup.asset_import_mut().press_right();
                if crate::util::folder_picker::cancel_import() {
                    state.startup.asset_import_mut().cancel_copy();
                }
                state.platform.window.request_redraw();
            }
            Self::CloseImport => {
                state.startup.asset_import_mut().close();
                state.platform.window.request_redraw();
            }
            Self::OpenGameFolder => {
                if let Some(folder) = state.startup.files().copy_game_to() {
                    let folder = folder.to_path_buf();
                    // Made at start only where nothing could ask for a
                    // folder (`app_bundle`), and the player may remove it.
                    if let Err(error) = std::fs::create_dir_all(&folder) {
                        log::warn!("Cannot create {}: {error}", folder.display());
                    }
                    if !crate::app::web_link::open_folder(&folder) {
                        state.startup.set_unopened_folder(folder);
                    }
                }
                state.platform.window.request_redraw();
            }
            // Like Quit, it writes no settings over a failed start. The next
            // copy looks for the game again before its window opens.
            Self::TryAgain => {
                state
                    .exit
                    .ask_restart(crate::app::restart::Restart::GameFolder);
                event_loop.exit();
            }
        }
    }
}

/// A card's buttons, in click order.
#[derive(Clone, Copy)]
pub(crate) struct Buttons(&'static [Action]);

impl Buttons {
    pub(crate) const NONE: Self = Self(&[]);
    pub(crate) const QUIT: Self = Self(&[Action::Quit]);
    pub(crate) const BACK_TO_MENU: Self = Self(&[Action::BackToMenu]);
    pub(crate) const MISSING_MENU: Self = Self(&[Action::Resume, Action::Abort]);
    pub(crate) const ABORT_CONFIRM: Self = Self(&[Action::Leave, Action::Resume]);

    pub(crate) fn for_result(frontend: &FrontendState) -> Self {
        if frontend.replays.result().is_some() {
            Self(&[Action::WatchReplay, Action::BackToMenu])
        } else {
            Self::BACK_TO_MENU
        }
    }

    /// The card that takes input now: render draws the same card from the
    /// same decision (`input::precedence`).
    fn for_state<R>(
        platform: &crate::app::PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &FrontendState,
        movie_player: &MoviePlayer<R>,
        movies: &MoviesPage,
        match_state: &crate::app::match_runtime::state::MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        saved_games: &SavedGamesPage,
        startup: &Startup,
        exit: &crate::app::process_exit::ProcessExit,
    ) -> Option<Self> {
        match crate::app::input::precedence::input_layer(
            platform,
            renderer,
            shell_art,
            frontend,
            movie_player,
            movies,
            match_state,
            rules,
            settings,
            saved_games,
            exit,
        ) {
            InputLayer::Page(ModalPage::ShellError) => {
                Some(Self::for_shell_error(startup, process_assets))
            }
            InputLayer::Screen(ScreenPage::ResultCard) => Some(Self::for_result(frontend)),
            InputLayer::Screen(ScreenPage::InGameCard) => Some(
                if match_state.match_presentation.in_game_menu == InGameMenuState::AbortConfirm {
                    Self::ABORT_CONFIRM
                } else {
                    Self::MISSING_MENU
                },
            ),
            _ => None,
        }
    }

    fn actions(self) -> Vec<Action> {
        self.0.to_vec()
    }

    /// The startup-failure card: the plain quit, or the import dialog's step
    /// while one is open. Without a loaded installation the import is the way
    /// out that does not need a file browser. The app bundle and the AppImage
    /// without the game show the folder to copy it into, then start again.
    fn for_shell_error(startup: &Startup, process_assets: &ProcessAssets) -> Self {
        use crate::ui::asset_import::ImportStep;
        match startup.asset_import().step() {
            ImportStep::Closed
                if crate::ui::asset_import::AVAILABLE && process_assets.manager().is_none() =>
            {
                Self(&[Action::ImportAssets, Action::Quit])
            }
            // Try Again first, Enter's, as the card's text ends on it.
            ImportStep::Closed if startup.files().copy_game_to().is_some() => {
                Self(&[Action::TryAgain, Action::OpenGameFolder, Action::Quit])
            }
            ImportStep::Closed => Self::QUIT,
            ImportStep::Choose | ImportStep::Failed(_) => Self(&[
                Action::Choose(Pick::Folder),
                Action::Choose(Pick::Zip),
                Action::CancelImport,
            ]),
            ImportStep::Copying { .. } => Self(&[Action::CancelImport]),
            ImportStep::Cancelling => Self::NONE,
            ImportStep::Done => Self(&[Action::CloseImport]),
        }
    }
}

/// The buttons the startup-failure card shows right now, for the render path
/// that paints the same decision `handle_event` acts on.
pub(crate) fn shell_error_buttons(startup: &Startup, process_assets: &ProcessAssets) -> Buttons {
    Buttons::for_shell_error(startup, process_assets)
}

/// The card's buttons as gui nodes, in click order: the gui runs hover, press
/// capture and Enter (the first button) / Escape (the first that backs out);
/// the card only paints them.
pub(crate) struct CardUi {
    gui: Gui,
    dialog: Option<DialogId>,
    /// The actions and rects the nodes were built from.
    built: Vec<(Action, RectPx)>,
    /// The window-pixel pointer the gui last saw.
    pointer: Option<(i32, i32)>,
}

impl Default for CardUi {
    fn default() -> Self {
        Self {
            gui: Gui::new(4),
            dialog: None,
            built: Vec::new(),
            pointer: None,
        }
    }
}

impl CardUi {
    /// Rebuilds the nodes when the card's buttons or size changed, and moves
    /// the gui's pointer to `cursor`: a card that appears under a still
    /// pointer shows its hover at once.
    fn sync(&mut self, actions: &[Action], layout: &CardLayout, cursor: (i32, i32)) {
        let wanted: Vec<(Action, RectPx)> = actions
            .iter()
            .copied()
            .zip(layout.button_rects(actions.len()))
            .collect();
        if self.dialog.is_none() || wanted != self.built {
            if let Some(dialog) = self.dialog.take() {
                let _ = self.gui.pop_dialog(dialog);
            }
            self.dialog = self.build(&wanted);
            self.built = wanted;
            self.pointer = None;
        }
        if self.pointer != Some(cursor) {
            self.pointer = Some(cursor);
            let (x, y) = cursor;
            self.gui.input(InputEvent::PointerMove { x, y }, 0);
        }
    }

    fn build(&mut self, buttons: &[(Action, RectPx)]) -> Option<DialogId> {
        let root = self.gui.create(NodeKind::Dialog, None).ok()?;
        let mut nodes = Vec::new();
        for (_, rect) in buttons {
            let node = self.gui.create(NodeKind::Button, Some(root)).ok()?;
            let _ = self.gui.set(node, Prop::Rect, Value::Rect(*rect));
            // The card acts on a left release over a button alone: a press
            // dragged onto it, or one held since before the card showed.
            let _ = self
                .gui
                .set(node, Prop::ReleaseActivates, Value::Bool(true));
            nodes.push(node);
        }
        let cancel = buttons
            .iter()
            .zip(&nodes)
            .find(|((action, _), _)| action.cancels())
            .map(|(_, node)| *node);
        for (node, prop) in [
            (nodes.first().copied(), Prop::Default),
            (cancel, Prop::Cancel),
        ] {
            let _ = node.map(|n| self.gui.set(n, prop, Value::Bool(true)));
        }
        self.gui.push_dialog(root, DialogKind::Page).ok()
    }

    fn index_of(&self, node: vera20k_gui::NodeId) -> Option<usize> {
        let root = self.gui.dialog_root(self.dialog?)?;
        self.gui
            .tree()
            .children(root)
            .ok()?
            .iter()
            .position(|n| *n == node)
    }

    /// The button under the pointer, by click order.
    fn hovered(&self) -> Option<usize> {
        self.index_of(self.gui.hovered()?)
    }

    /// Feeds one input; the actions its buttons activated.
    fn input(&mut self, event: InputEvent) -> Vec<Action> {
        self.gui.input(event, 0);
        self.gui
            .drain_events()
            .into_iter()
            .filter_map(|event| match event {
                UiEvent::Activated { node } => self.index_of(node),
                _ => None,
            })
            .filter_map(|index| self.built.get(index).map(|(action, _)| *action))
            .collect()
    }
}

/// Move the importing thread's progress and outcome into the dialog.
///
/// The copy belongs to the platform thread that can read the chosen tree, so it
/// reports through `util::import_status` and the card drains it here, on the
/// frame it draws.
fn apply_import_events(asset_import: &mut AssetImport) {
    use crate::util::import_status::ImportEvent;
    for event in crate::util::import_status::drain() {
        match event {
            ImportEvent::Started => asset_import.start_copy(None),
            ImportEvent::Progress(bytes) => asset_import.advance_copy(bytes),
            ImportEvent::Done(path) => asset_import.finish_copy(path),
            ImportEvent::Failed(reason) => asset_import.fail(reason),
            ImportEvent::Cancelled => asset_import.close(),
        }
    }
}

// --- palette -------------------------------------------------------------
/// The Red Alert 2 button read: a #CE0000 core fading to black, edged in
/// #FF0000 between black hairlines, under #FFFF00 type.
const FRAME_RED: [f32; 3] = [1.0, 0.0, 0.0];
const FRAME_BLACK: [f32; 3] = [0.0, 0.0, 0.0];
/// The short rule under the heading, one step down from the frame so the two
/// red lines do not read as a single thick band.
const RULE_DIM_RED: [f32; 3] = [0.62, 0.0, 0.0];
/// Button core colour, before the radial falloff darkens it toward the rim.
const FIELD_RED: [u8; 3] = [0xCE, 0x00, 0x00];
const TEXT_YELLOW: [f32; 3] = [1.0, 1.0, 0.0];
/// The build stamp is furniture; it stays dimmer than the message.
const TEXT_DIM: [f32; 3] = [0.62, 0.62, 0.0];

/// Depth of the card's solid shapes and of the type above them.
const GLOW_DEPTH: f32 = 0.3;
const SHAPE_DEPTH: f32 = 0.2;
const TYPE_DEPTH: f32 = 0.1;

/// Radial gradient resolution. It is a smooth ramp, so a small texture
/// stretched over the window is indistinguishable from a per-pixel one.
const GRADIENT_TEXELS: u32 = 256;

/// The card's design grid for one window size; every pixel value is a rounded
/// multiple of the height scale so the frame stays crisp.
struct CardLayout {
    scale: f32,
    width: i32,
    height: i32,
    margin: i32,
    pad: i32,
    title_cap: f32,
    body_cap: f32,
    small_cap: f32,
    button_w: i32,
    button_h: i32,
    button_y: i32,
}

impl CardLayout {
    fn new(width: u32, height: u32) -> Self {
        let width = width.min(i32::MAX as u32) as i32;
        let height = height.min(i32::MAX as u32) as i32;
        // One design unit is 1/480 of the window height: the retail front-end
        // grid, so the card keeps its proportions at every size.
        let scale = (height as f32 / 480.0).max(1.0);
        let px = |value: f32| (value * scale).round() as i32;
        let margin = px(12.0).max(2);
        let button_h = px(26.0).max(12);
        Self {
            scale,
            width,
            height,
            margin,
            pad: margin + px(26.0),
            // Sized from the 640x480 grid: at 800x600 these land on a 22 px
            // heading and 12 px body, which stays readable without crowding.
            title_cap: (18.0 * scale).round().max(9.0),
            body_cap: (10.0 * scale).round().max(7.0),
            small_cap: (9.0 * scale).round().max(6.0),
            button_w: px(118.0).max(48),
            button_h,
            button_y: height - margin - px(22.0) - button_h,
        }
    }

    /// Button rects in click order, centred along the card's foot. A row wider
    /// than the text column, such as the import's three buttons on a portrait
    /// tablet, narrows its buttons to fit; their labels shrink with them.
    fn button_rects(&self, count: usize) -> Vec<RectPx> {
        if count == 0 {
            return Vec::new();
        }
        let count = count as i32;
        let gap = (12.0 * self.scale).round() as i32;
        let column = self.width - self.pad * 2 - gap * (count - 1);
        let button_w = self.button_w.min(column / count).max(1);
        let total = button_w * count + gap * (count - 1);
        let x = (self.width - total).max(0) / 2;
        (0..count)
            .map(|index| {
                RectPx::new(
                    x + index * (button_w + gap),
                    self.button_y,
                    button_w,
                    self.button_h,
                )
            })
            .collect()
    }
}

/// Build the button face: a radial ramp from #CE0000 at the centre to black at
/// the rim, which is what gives the Red Alert 2 button its inward glow.
pub(crate) fn build_button_glow(gpu: &GpuContext, batch: &BatchRenderer) -> BatchTexture {
    let size = GRADIENT_TEXELS;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let half = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - half) / half;
            let dy = (y as f32 + 0.5 - half) / half;
            let radius = (dx * dx + dy * dy).sqrt().min(1.0);
            // Bright core, black rim: smooth falloff, so no banding shows.
            let glow = (1.0 - radius).powf(1.6);
            let index = ((y * size + x) * 4) as usize;
            rgba[index] = (FIELD_RED[0] as f32 * glow).round() as u8;
            rgba[index + 1] = (FIELD_RED[1] as f32 * glow).round() as u8;
            rgba[index + 2] = (FIELD_RED[2] as f32 * glow).round() as u8;
            rgba[index + 3] = 255;
        }
    }
    batch.create_texture(gpu, &rgba, size, size)
}

/// What the status card did with a window event.
pub(crate) enum CardEvent {
    /// No card takes input now: the event goes on.
    Passed,
    /// The card took the event.
    Taken,
    /// The card took the event, which fired these buttons (often none): the
    /// caller commits them in order ([`Action::commit`]), then redraws.
    Pressed(Vec<Action>),
}

pub(crate) fn handle_event<R>(
    platform: &crate::app::PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    startup: &mut Startup,
    exit: &crate::app::process_exit::ProcessExit,
    event: &WindowEvent,
) -> CardEvent {
    let Some(buttons) = Buttons::for_state(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime),
        process_assets,
        settings,
        saved_games,
        startup,
        exit,
    ) else {
        return CardEvent::Passed;
    };
    let input = match event {
        WindowEvent::CursorMoved { position, .. } => {
            // Match input keeps source pixels even while a card covers a
            // zoomed match; the card maps back through `window_cursor_position`.
            crate::app::state::set_cursor_from_window(
                platform,
                renderer,
                &frontend.screen,
                &mut match_state.input,
                position.x as f32,
                position.y as f32,
            );
            None
        }
        WindowEvent::MouseInput {
            state: pressed,
            button: MouseButton::Left,
            ..
        } => {
            let (x, y) = match_state
                .input
                .window_cursor_position(renderer.tactical_zoom(&frontend.screen));
            let (x, y) = (x as i32, y as i32);
            Some(match pressed {
                ElementState::Pressed => InputEvent::PointerDown {
                    x,
                    y,
                    button: vera20k_gui::MouseButton::Left,
                },
                ElementState::Released => InputEvent::PointerUp {
                    x,
                    y,
                    button: vera20k_gui::MouseButton::Left,
                },
            })
        }
        WindowEvent::KeyboardInput { event, .. } => {
            if !event.state.is_pressed() || event.repeat {
                return CardEvent::Taken;
            }
            match event.physical_key {
                PhysicalKey::Code(code) => {
                    crate::ui::shell::controller::gui_key(code, false).map(InputEvent::Key)
                }
                _ => None,
            }
        }
        WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => return CardEvent::Taken,
        // Focus, resize and close retain the platform lifecycle handler.
        _ => return CardEvent::Passed,
    };
    let layout = CardLayout::new(renderer.gpu.config().width, renderer.gpu.config().height);
    let (x, y) = match_state
        .input
        .window_cursor_position(renderer.tactical_zoom(&frontend.screen));
    let card = startup.status_card_mut();
    card.sync(&buttons.actions(), &layout, (x as i32, y as i32));
    CardEvent::Pressed(input.map_or_else(Vec::new, |input| card.input(input)))
}

/// Push one solid rectangle.
fn push_rect(out: &mut Vec<SpriteInstance>, rect: RectPx, color: [f32; 3]) {
    if rect.w <= 0 || rect.h <= 0 {
        return;
    }
    out.push(SpriteInstance {
        position: [rect.x as f32, rect.y as f32],
        size: [rect.w as f32, rect.h as f32],
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        depth: SHAPE_DEPTH,
        tint: color,
        alpha: 1.0,
        ..Default::default()
    });
}

/// Push a rectangular outline of `thickness` inside `rect`.
fn push_frame(out: &mut Vec<SpriteInstance>, rect: RectPx, thickness: i32, color: [f32; 3]) {
    let thickness = thickness.max(1);
    push_rect(out, RectPx::new(rect.x, rect.y, rect.w, thickness), color);
    push_rect(
        out,
        RectPx::new(rect.x, rect.y + rect.h - thickness, rect.w, thickness),
        color,
    );
    push_rect(out, RectPx::new(rect.x, rect.y, thickness, rect.h), color);
    push_rect(
        out,
        RectPx::new(rect.x + rect.w - thickness, rect.y, thickness, rect.h),
        color,
    );
}

/// One type size on the card: the interface font at the whole multiple of
/// its native pixels whose capitals stand nearest `cap_px` tall, so each of
/// its pixels draws as a solid block.
#[derive(Clone, Copy)]
struct CardType {
    scale: f32,
    gap: f32,
}

impl CardType {
    fn new(cap_px: f32, gap: f32) -> Self {
        Self {
            scale: (cap_px / CAP_HEIGHT).round().max(1.0),
            gap,
        }
    }

    fn cap_px(self) -> f32 {
        CAP_HEIGHT * self.scale
    }

    fn line_px(self, font: &BitFont) -> f32 {
        (font.cell_height() * self.scale + self.gap).round()
    }

    fn text_width(self, font: &BitFont, text: &str) -> f32 {
        font.text_width(text) as f32 * self.scale
    }

    /// This size, or the largest whole scale under it at which each of
    /// `texts` is at most `max_width` pixels wide; never under 1.
    fn fitting(self, font: &BitFont, texts: &[String], max_width: f32) -> Self {
        let widest = texts.iter().map(|text| font.text_width(text)).max();
        let fits = (max_width / widest.unwrap_or(0).max(1) as f32).floor();
        Self {
            scale: self.scale.min(fits).max(1.0),
            ..self
        }
    }

    /// `text` broken into lines no wider than `max_width` pixels.
    fn wrap(self, font: &BitFont, text: &str, max_width: f32) -> Vec<String> {
        font.wrap_layout(text, (max_width / self.scale).max(1.0) as u32)
            .line_texts(text)
            .map(|line| line.trim_end().to_owned())
            .collect()
    }

    fn push_text(
        self,
        font: &BitFont,
        out: &mut Vec<SpriteInstance>,
        text: &str,
        x: f32,
        baseline: f32,
        tint: [f32; 3],
    ) {
        out.extend(font.build_text(
            text,
            x.round(),
            (baseline - BASELINE * self.scale).round(),
            self.scale,
            TYPE_DEPTH,
            tint,
            [0.0; 2],
        ));
    }
}

pub(crate) fn render(
    renderer: &RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    input: &MatchInputState,
    strings: &Strings,
    startup: &mut Startup,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    title: &str,
    detail: &str,
    buttons: Buttons,
) {
    apply_import_events(startup.asset_import_mut());
    startup.mark_status_drawn();
    // The heading and the buttons are set in capitals, as the Red Alert 2
    // front end sets its own; the message keeps its case to stay readable.
    let title = title.to_uppercase();
    let layout = CardLayout::new(renderer.gpu.config().width, renderer.gpu.config().height);
    let actions = buttons.actions();
    let labels: Vec<String> = actions
        .iter()
        .map(|action| action.label(strings).to_uppercase())
        .collect();
    let (cursor_x, cursor_y) = input.window_cursor_position(renderer.tactical_zoom(screen));
    let card = startup.status_card_mut();
    card.sync(&actions, &layout, (cursor_x as i32, cursor_y as i32));
    let hovered = card.hovered();
    let button_rects = layout.button_rects(actions.len());
    let thickness = (layout.scale.round() as i32).max(1);

    let mut shapes: Vec<SpriteInstance> = Vec::new();
    // Buttons are the only ornamented element: the field behind them is plain
    // black until the card gets a background of its own.
    let mut glows: Vec<SpriteInstance> = Vec::new();
    for (index, rect) in button_rects.iter().enumerate() {
        let hovered = hovered == Some(index);
        glows.push(SpriteInstance {
            position: [rect.x as f32, rect.y as f32],
            size: [rect.w as f32, rect.h as f32],
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            depth: GLOW_DEPTH,
            tint: if hovered {
                [1.35, 1.35, 1.35]
            } else {
                [1.0; 3]
            },
            alpha: 1.0,
            ..Default::default()
        });
        // Black edging outside a #FF0000 line, and the same inside it.
        for (ring, color) in [FRAME_BLACK, FRAME_RED, FRAME_BLACK]
            .into_iter()
            .enumerate()
        {
            let inset = thickness * ring as i32;
            let ring = RectPx::new(
                rect.x + inset,
                rect.y + inset,
                rect.w - inset * 2,
                rect.h - inset * 2,
            );
            push_frame(&mut shapes, ring, thickness, color);
        }
    }

    let gpu = &renderer.gpu;
    let batch = &renderer.batch_renderer;
    let inner_w = (layout.width - layout.pad * 2) as f32;

    // Line advance is a property of the size: half the cap height between
    // lines reads the same at every scale.
    let gap_for = |cap: f32| (cap * 0.5).round();
    let heading = CardType::new(layout.title_cap, gap_for(layout.title_cap));
    let body = CardType::new(layout.body_cap, gap_for(layout.body_cap));
    let small = CardType::new(layout.small_cap, gap_for(layout.small_cap));
    let stamp_cap = (layout.small_cap * 0.9).max(7.0);
    let stamp = CardType::new(stamp_cap, gap_for(stamp_cap));

    let text = {
        let font = &renderer.bit_font;
        let mut text = Vec::new();
        let baseline = layout.pad as f32 + heading.cap_px() + 2.0 * layout.scale;
        heading.push_text(
            font,
            &mut text,
            &title,
            layout.pad as f32,
            baseline,
            TEXT_YELLOW,
        );

        // A #FF0000 rule separates the heading from the message, with a short
        // black rule beneath it.
        let rule_y = (baseline + (10.0 * layout.scale).round()) as i32;
        push_rect(
            &mut shapes,
            RectPx::new(
                layout.pad,
                rule_y,
                (layout.width - layout.pad * 2).max(1),
                thickness,
            ),
            FRAME_RED,
        );
        let sub_rule_y = rule_y + (8.0 * layout.scale).round() as i32;
        push_rect(
            &mut shapes,
            RectPx::new(
                layout.pad,
                sub_rule_y,
                ((layout.width - layout.pad * 2) as f32 * 0.34).round() as i32,
                thickness,
            ),
            RULE_DIM_RED,
        );

        // Body paragraphs: the first states the failure, the rest the advice.
        let footer = (layout.button_y as f32 - 14.0 * layout.scale).max(0.0);
        let area_top = sub_rule_y as f32 + (20.0 * layout.scale).round();

        // A numbered step hangs its continuation lines under the text rather
        // than under the number, which is what keeps a wrapped list readable.
        let list_indent = |face: CardType, paragraph: &str| {
            let mut chars = paragraph.chars();
            match (chars.next(), chars.next()) {
                (Some(first), Some('.')) if first.is_ascii_digit() => face.text_width(font, "1. "),
                _ => 0.0,
            }
        };

        // Lay the paragraphs out first, then centre the block between the rules
        // and the button row: a one-line message otherwise leaves a dead band.
        struct Planned {
            first: bool,
            indent: f32,
            lines: Vec<String>,
        }
        let mut planned: Vec<Planned> = Vec::new();
        let mut block_height = 0.0f32;
        let mut first = true;
        for paragraph in detail.split('\n') {
            if paragraph.trim().is_empty() {
                planned.push(Planned {
                    first,
                    indent: 0.0,
                    lines: Vec::new(),
                });
                block_height += (body.cap_px() * 0.85).round().max(3.0);
                first = false;
                continue;
            }
            let face = if first { body } else { small };
            let indent = list_indent(face, paragraph);
            let lines = face.wrap(font, paragraph, inner_w - indent);
            if !first {
                block_height += (face.cap_px() * 0.45).round().max(2.0);
            }
            block_height += lines.len() as f32 * face.line_px(font);
            planned.push(Planned {
                first,
                indent,
                lines,
            });
            first = false;
        }
        let slack = (footer - area_top - block_height).max(0.0);
        let mut boundary = area_top + slack * 0.45;

        for paragraph in planned {
            let face = if paragraph.first { body } else { small };
            if paragraph.lines.is_empty() {
                boundary += (body.cap_px() * 0.85).round().max(3.0);
                continue;
            }
            if !paragraph.first {
                boundary += (face.cap_px() * 0.45).round().max(2.0);
            }
            for (index, line) in paragraph.lines.iter().enumerate() {
                let baseline = boundary + face.cap_px();
                if baseline > footer {
                    break;
                }
                let x = layout.pad as f32 + if index == 0 { 0.0 } else { paragraph.indent };
                face.push_text(font, &mut text, line, x, baseline, TEXT_YELLOW);
                boundary += face.line_px(font);
            }
        }

        // Button labels, centred in their panels, at the body size or the
        // largest whole scale under it at which they all fit: a heading-sized
        // label overruns its button. One too long even at 1:1 squeezes as the
        // menus' labels do.
        let button_w = button_rects.first().map_or(layout.button_w, |rect| rect.w);
        let room = button_w as f32 - 8.0 * layout.scale;
        let face = body.fitting(font, &labels, room);
        for (rect, label) in button_rects.iter().zip(&labels) {
            let fit = font.fit_line(label, (room / face.scale) as u32);
            font.fitted(fit, |font| {
                let width = face.text_width(font, label);
                face.push_text(
                    font,
                    &mut text,
                    label,
                    rect.x as f32 + (rect.w as f32 - width) / 2.0,
                    rect.y as f32 + (rect.h as f32 + face.cap_px()) / 2.0,
                    TEXT_YELLOW,
                );
            });
        }

        // Build stamp at the bottom right, clear of the frame.
        let width = stamp.text_width(font, BUILD_STAMP);
        stamp.push_text(
            font,
            &mut text,
            BUILD_STAMP,
            layout.width as f32 - layout.pad as f32 - width,
            layout.height as f32 - layout.margin as f32 - (12.0 * layout.scale),
            TEXT_DIM,
        );
        text
    };

    let draws = [
        TexturedDraw {
            texture: renderer.status_card_glow(),
            instances: glows,
        },
        TexturedDraw {
            texture: renderer.status_screen_fill(),
            instances: shapes,
        },
        TexturedDraw {
            texture: renderer.bit_font.atlas(),
            instances: text,
        },
    ];
    let targets = (view, renderer.depth_target.surface_view());
    encode_sprite_pass(gpu, batch, encoder, targets, "Utility status card", &draws);
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use vera20k_gui::Key;

    #[test]
    fn buttons_are_centred_and_never_overlap() {
        let layout = CardLayout::new(1280, 720);
        let one = layout.button_rects(1);
        assert_eq!(one.len(), 1);
        let centre = one[0].x + one[0].w / 2;
        assert!((centre - layout.width / 2).abs() <= 1, "{centre}");

        let two = layout.button_rects(2);
        assert_eq!(two.len(), 2);
        assert!(two[0].x + two[0].w <= two[1].x);
        let span = two[1].x + two[1].w - two[0].x;
        assert!((two[0].x + span / 2 - layout.width / 2).abs() <= 1);
    }

    /// The app bundle's and the AppImage's card without the game offers
    /// their own game folder and a fresh start, Escape still quitting; a
    /// launch the player's own files stopped keeps the plain quit.
    #[test]
    fn a_card_without_the_game_offers_the_own_game_folder_and_a_fresh_start() {
        use crate::app::initialize::{StartupFiles, StartupProblem};
        use crate::assets::asset_manager::MediaArchiveMode;
        if crate::ui::asset_import::AVAILABLE {
            // Android imports the game instead.
            return;
        }
        let assets = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        let buttons = |problem: Option<StartupProblem>, own_game_folder: Option<&str>| {
            let files = StartupFiles {
                config_file: None,
                problem,
                own_game_folder: own_game_folder.map(Into::into),
            };
            shell_error_buttons(&Startup::new(files, None), &assets).actions()
        };
        let own = Some("/data/VERA20k/ra2");
        let offered = buttons(None, own);
        assert_eq!(
            offered,
            [Action::TryAgain, Action::OpenGameFolder, Action::Quit]
        );
        assert!(offered[..2].iter().all(|action| !action.cancels()));
        assert_eq!(buttons(None, None), [Action::Quit]);
        let settings = Some(StartupProblem::Settings(None));
        assert_eq!(buttons(settings, own), [Action::Quit]);
    }

    #[test]
    fn card_buttons_take_hover_clicks_and_enter_escape_from_the_gui() {
        let layout = CardLayout::new(800, 600);
        let actions = [Action::Leave, Action::Resume];
        let [leave, resume] = layout.button_rects(2)[..] else {
            unreachable!()
        };
        let mut card = CardUi::default();
        // A card shown under a still pointer hovers at once.
        card.sync(&actions, &layout, (resume.x + 1, resume.y + 1));
        assert_eq!(card.hovered(), Some(1));
        assert_eq!(card.input(InputEvent::Key(Key::Enter)), [Action::Leave]);
        assert_eq!(card.input(InputEvent::Key(Key::Escape)), [Action::Resume]);
        let (x, y) = (leave.x + 2, leave.y + 2);
        card.sync(&actions, &layout, (x, y));
        let button = vera20k_gui::MouseButton::Left;
        assert!(
            card.input(InputEvent::PointerDown { x, y, button })
                .is_empty()
        );
        assert_eq!(
            card.input(InputEvent::PointerUp { x, y, button }),
            [Action::Leave]
        );
        // A press off the buttons, dragged onto Resume, still resumes.
        assert!(
            card.input(InputEvent::PointerDown { x: 1, y: 1, button })
                .is_empty()
        );
        let (x, y) = (resume.x + 2, resume.y + 2);
        card.sync(&actions, &layout, (x, y));
        assert_eq!(
            card.input(InputEvent::PointerUp { x, y, button }),
            [Action::Resume]
        );
    }

    #[test]
    fn card_scales_with_the_window_height() {
        let small = CardLayout::new(640, 480);
        let large = CardLayout::new(1280, 960);
        assert!(large.title_cap > small.title_cap);
        assert!(large.pad > small.pad);
        // The 640x480 grid is the design size: no upscaling below it.
        assert_eq!(small.title_cap, 18.0);
        assert_eq!(small.body_cap, 10.0);
    }

    #[test]
    fn buttons_sit_clear_of_the_frame() {
        // The import's three buttons on a portrait tablet (Android 16 ignores
        // the manifest's landscape there) would run past the right edge at
        // their full width.
        for (width, height, count) in [(1920, 1080, 2), (2400, 3392, 3)] {
            let layout = CardLayout::new(width, height);
            for rect in layout.button_rects(count) {
                assert!(rect.y + rect.h <= layout.height - layout.margin);
                assert!(rect.x >= layout.margin, "{width}x{height}: {rect:?}");
                assert!(rect.x + rect.w <= layout.width - layout.margin);
            }
        }
    }

    #[test]
    fn labels_take_the_largest_whole_scale_that_fits() {
        // Ten letters 9 pixels wide, each with GAME.FNT's 1-pixel spacing.
        let font = crate::render::bit_font::tests::make_test_font(&[(u16::from(b'W'), 9)], 4);
        let labels = ["WWWWWWWWWW".to_owned()];
        let body = CardType {
            scale: 3.0,
            gap: 0.0,
        };
        assert_eq!(body.fitting(&font, &labels, 300.0).scale, 3.0);
        assert_eq!(body.fitting(&font, &labels, 299.0).scale, 2.0);
        assert_eq!(body.fitting(&font, &labels, 50.0).scale, 1.0);
    }

    #[test]
    fn button_labels_fit_inside_their_panels() {
        // The label uses the body face; a heading-sized label would overrun the
        // panel at every size, which is what this guards against.
        for (width, height) in [(640u32, 480u32), (800, 600), (1920, 1080), (2560, 1440)] {
            let layout = CardLayout::new(width, height);
            let rect = layout.button_rects(1)[0];
            assert!(layout.body_cap < rect.h as f32, "{width}x{height}");
            // A six-letter label at body size must leave room inside the panel.
            let budget = rect.w as f32 - 4.0 * layout.scale;
            assert!(
                layout.body_cap * 0.6 * 6.0 <= budget,
                "{width}x{height}: label {} vs panel {budget}",
                layout.body_cap * 0.6 * 6.0
            );
        }
    }
}
