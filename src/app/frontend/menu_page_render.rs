//! The family pages' shared shell: the right-panel pages (main menu `0xE2`,
//! Single Player `0x100`, Movies & Credits `0x101`, the movie list `0x129`,
//! Mods, campaign `0x94`, Load Saved Game `0xB7` and the score pages) paint
//! their panel, monitor, heading and status line, and their button column's
//! `vera20k-gui` nodes through `gui_paint`, in [`encode_family_page`], each
//! with what it draws under and over them. [`FamilyPage`] names the pages
//! whose buttons are `ui::shell::menu_page` specs.

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::state::PlatformState;
use crate::util::time::Instant;

use anyhow::Result;

use vera20k_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::app::frontend::main_menu_shell_render::{
    Ra2tsDialogOwner, push_family_list_backing, shell_parent_background_instances,
    shell_reveal_path_a,
};
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_cursor::software_cursor;
use crate::app::frontend::shell_pass::{
    ShellComposition, TexturedDraw, encode_shell_pass,
};
use crate::app::frontend::shell_transition::{ColumnDraw, ShellSlideKind};
use crate::app::frontend::skirmish_shell_render::gui_paint::{ButtonArt, GuiStyle, paint_gui_ids};
use crate::app::frontend::state::FrontendState;
use crate::app::input::ime::ImeState;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::strings::Strings;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::movie_backdrop::WidePage;
use crate::render::shell_paint::{self, CURSOR_DEPTH, PaintLabel, SHELL_TEXT_RGB_ENABLED};
use crate::ui::campaign_shell::{CampaignMenu, CampaignShellState};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::menu_page::{self, MenuPageLayout, MenuPageSpec};
use crate::ui::shell::static_reveal::Kind1RevealWindow;
use crate::ui::shell::static_reveal::PresentedKind1Static;
use crate::ui::single_player_shell::SinglePlayerShellState;

pub(crate) enum MenuPageRenderResult {
    Rendered,
    Fallback,
}

/// A family page whose buttons are `vera20k-gui` nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FamilyPage {
    MainMenu,
    SinglePlayer,
    MoviesAndCredits,
    Campaign,
}

impl FamilyPage {
    /// Which RA2TS menu page owns the `MainMenu` screen, if any.
    pub(crate) fn menu_page<R>(
        frontend: &FrontendState,
        movie_player: &MoviePlayer<R>,
        movies: &MoviesPage,
    ) -> Option<Self> {
        if frontend.screen != crate::ui::game_screen::GameScreen::MainMenu {
            return None;
        }
        // Play_Movie and Show_Credits run after the page is destroyed.
        if movie_player.is_playing() || movies.credits_rolling() {
            return None;
        }
        match frontend.shell_route {
            ShellRoute::SinglePlayer => Some(Self::SinglePlayer),
            ShellRoute::MoviesAndCredits => Some(Self::MoviesAndCredits),
            _ => None,
        }
    }

    pub(crate) fn spec(self) -> &'static MenuPageSpec {
        match self {
            Self::MainMenu => &crate::ui::main_menu_shell::MAIN_MENU_PAGE,
            Self::SinglePlayer => &crate::ui::single_player_shell::SINGLE_PLAYER_PAGE,
            Self::MoviesAndCredits => &crate::ui::movies_credits_shell::MOVIES_CREDITS_PAGE,
            Self::Campaign => &crate::ui::campaign_shell::CAMPAIGN_PAGE,
        }
    }

    pub(crate) fn dialog(self) -> DialogResourceId {
        self.spec().dialog
    }

    fn slide_kind(self) -> ShellSlideKind {
        match self {
            Self::MainMenu => ShellSlideKind::MainMenu,
            Self::SinglePlayer => ShellSlideKind::SinglePlayer,
            Self::MoviesAndCredits => ShellSlideKind::MoviesAndCredits,
            Self::Campaign => ShellSlideKind::Campaign,
        }
    }

    /// The dialog owning the RA2TS static `0x71A`.
    fn movie_owner(self) -> Ra2tsDialogOwner {
        match self {
            Self::SinglePlayer => Ra2tsDialogOwner::SinglePlayer0x100,
            Self::MoviesAndCredits => Ra2tsDialogOwner::MoviesAndCredits0x101,
            Self::MainMenu | Self::Campaign => Ra2tsDialogOwner::MainMenu0xE2,
        }
    }

    /// Whose picture the page shows where it is wide.
    fn wide_page(self) -> WidePage {
        match self {
            Self::SinglePlayer => WidePage::SinglePlayer,
            Self::MoviesAndCredits => WidePage::Movies,
            Self::MainMenu => WidePage::MainMenu,
            Self::Campaign => WidePage::Campaign,
        }
    }

    /// The page's nodes; the campaign page's are those of the `campaign`
    /// menu it opened with.
    pub(crate) fn nodes(self, campaign: &CampaignMenu) -> vera20k_gui::NodeSpec {
        match self {
            Self::MainMenu => crate::ui::main_menu_shell::nodes(crate::util::ra2_launch::enabled()),
            Self::Campaign => crate::ui::campaign_shell::nodes(campaign),
            _ => self.spec().nodes(),
        }
    }

    /// `wide_main_menu` is `[VERA] WideMainMenu=`.
    pub(crate) fn layout(self, gpu: &GpuContext, wide_main_menu: bool) -> MenuPageLayout {
        match self {
            Self::MainMenu => shell_layout::main_menu_layout(gpu, wide_main_menu).page(),
            Self::SinglePlayer | Self::MoviesAndCredits => {
                shell_layout::movie_page_layout(gpu, self.spec(), wide_main_menu)
            }
            Self::Campaign => shell_layout::campaign_layout(gpu, wide_main_menu).page,
        }
    }

    /// Controls the dialog proc runtime-disables: Single Player disables Load
    /// Saved Game on `0x497` when no loadable save exists; Ares's campaign
    /// list disables Load until it has a selection.
    pub(crate) fn enabled(
        self,
        single_player_shell_state: &SinglePlayerShellState,
        campaign: Option<&CampaignShellState>,
    ) -> Option<(u16, bool)> {
        match self {
            Self::SinglePlayer => {
                let shell = single_player_shell_state;
                Some((0x0689, shell.load_saved_game_enabled))
            }
            Self::Campaign => campaign.and_then(CampaignShellState::enabled),
            Self::MainMenu | Self::MoviesAndCredits => None,
        }
    }

    /// Whether the page reads its press and hover now: `0xE2` keeps painting
    /// its own under a message box; the other pages read theirs only on top.
    fn reads(self, controller: &crate::ui::shell::controller::DialogController) -> bool {
        self == Self::MainMenu || controller.top_id() == Some(self.dialog())
    }

    /// Status help of the hovered control. Hover is enable-unfiltered, so a
    /// disabled button still writes its help.
    pub(crate) fn status_key(self, shell_controller: &DialogController) -> Option<String> {
        let controller = shell_controller;
        self.reads(controller)
            .then(|| menu_page::hovered_help(controller, self.dialog()))
            .flatten()
    }

    /// The page's button tree ([`page_tree`]).
    pub(crate) fn tree(
        self,
        gpu: &GpuContext,
        frontend: &FrontendState,
        dialogs: &mut DialogController,
        wide_main_menu: bool,
    ) -> Option<(Gui, NodeId)> {
        let layout = self.layout(gpu, wide_main_menu);
        let campaign = (self == Self::Campaign)
            .then(|| shell_layout::campaign_layout(gpu, wide_main_menu));
        let stock = CampaignMenu::Stock;
        let menu = (frontend.campaign.as_ref()).map_or(&stock, CampaignShellState::menu);
        let rect_of = |id| match &campaign {
            Some(campaign) => campaign.control_rect(menu, id),
            None => layout.button_rect(id),
        };
        let enabled = self.enabled(
            &frontend.single_player_shell_state,
            frontend.campaign.as_ref(),
        );
        page_tree(
            dialogs,
            self.dialog(),
            || self.nodes(menu),
            rect_of,
            enabled.as_slice(),
        )
    }
}

/// A page's button tree: `nodes` kept on `rect_of` with the `enabled`
/// overrides under `dialog`'s live instance (`None`), or, while it has none
/// (before its first pointer message, or under a box that took the stack),
/// a scratch tree of them, which paints released.
pub(crate) fn page_tree(
    shell_controller: &mut DialogController,
    dialog: DialogResourceId,
    nodes: impl FnOnce() -> NodeSpec,
    rect_of: impl Fn(u16) -> Option<RectPx>,
    enabled: &[(u16, bool)],
) -> Option<(Gui, NodeId)> {
    use crate::ui::shell::page;
    let controller = shell_controller;
    if controller.root_in(dialog).is_some() {
        menu_page::sync_nodes(controller, dialog, nodes, rect_of, enabled);
        return None;
    }
    let mut gui = Gui::new(64);
    let root = gui.create(NodeKind::Dialog, None).ok()?;
    page::ensure_built(&mut gui, root, nodes);
    page::sync_rects(&mut gui, root, rect_of);
    for &(id, on) in enabled {
        page::set(&mut gui, root, id, Prop::Enabled, Value::Bool(on));
    }
    Some((gui, root))
}

/// A family page frame's slide and statics.
#[derive(Default)]
pub(crate) struct PanelState {
    /// The page's teardown slide-out runs.
    pub(crate) leaving: bool,
    /// The slide engine's (or a shuttered backdrop's) tile column, drawn in
    /// place of the buttons and their captions (`0x006071E0`).
    pub(crate) column: Option<Vec<ColumnDraw>>,
    /// The `0x71C` monitor frame.
    pub(crate) monitor: Option<usize>,
    /// Heading `0x694`'s reveal.
    pub(crate) title: Option<Kind1RevealWindow>,
    /// Status line `0x695`.
    pub(crate) status: Option<PaintLabel<'static>>,
}

/// The CSF text of a status help key; empty off every control.
pub(crate) fn help_text(strings: &Strings, key: Option<&str>) -> String {
    key.map(|key| strings.text(key)).unwrap_or_default()
}

/// The slide and statics of a family page other than `0xE2`: its teardown
/// slide-out or its entry slide, then the monitor (when it has one), heading
/// and status line with `status_key`'s help. The teardown starts with a full
/// dialog repaint (`0x00622C4F`) and pumps no messages until it ends: the
/// statics stay blank and the monitor window shows the right panel's own art.
pub(crate) fn page_panel_state(
    shell_art: &ShellArt,
    frontend: &mut FrontendState,
    strings: &Strings,
    kind: ShellSlideKind,
    monitor: bool,
    status_key: impl FnOnce(&FrontendState) -> Option<String>,
    status_rect: RectPx,
) -> PanelState {
    use crate::app::frontend::shell_transition::shell_exit_wave;
    let exit = shell_exit_wave(&frontend.shell_exit, kind).map(|wave| wave.button_draws());
    if exit.is_some() {
        return PanelState {
            leaving: true,
            column: exit,
            ..PanelState::default()
        };
    }
    let column = frontend
        .shell_first_paint_slide
        .as_ref()
        .map(|wave| wave.button_draws());
    let monitor = if monitor {
        paint_shell_monitor(shell_art, frontend)
    } else {
        None
    };
    let now = Instant::now();
    let title = match static_page_title_text(frontend, strings, kind) {
        Some(heading) => paint_shell_page_title(&mut frontend.shell_page_title, &heading, now),
        None => frontend.shell_page_title.paint(now),
    };
    let text = help_text(strings, status_key(frontend).as_deref());
    let status = paint_shell_status_line(&mut frontend.shell_status_line, text, status_rect);
    PanelState {
        leaving: false,
        column,
        monitor,
        title,
        status,
    }
}

/// The right panel's heading `0x694` and status line `0x695` as the family
/// pages, the online pages and Options show them: the two kind-1 statics,
/// `Text` widgets of one tree of their own ([`paint_panel_statics`]). The
/// pages' own trees are rebuilt as scratch trees while a page has no
/// instance, and their rect tables know no statics; the panel's outlive the
/// pages.
pub(crate) struct PanelStatics {
    gui: Gui,
    root: NodeId,
}

/// The heading's and the status line's ids in [`PanelStatics`].
const PANEL_TITLE: i32 = 0x694;
const PANEL_STATUS: i32 = 0x695;

impl Default for PanelStatics {
    fn default() -> Self {
        let mut gui = Gui::new(4);
        let root = gui
            .create(NodeKind::Dialog, None)
            .expect("an empty tree takes its root");
        for id in [PANEL_TITLE, PANEL_STATUS] {
            let node = gui
                .create(NodeKind::Text, Some(root))
                .expect("the panel's tree holds both statics");
            let _ = gui.set(node, Prop::Id, Value::Int(id));
        }
        Self { gui, root }
    }
}

/// A panel static as it shows this frame: its text, where and how it
/// aligns, and its kind-1 reveal (unrevealed, the label colour).
pub(crate) struct PanelStatic<'a> {
    pub(crate) text: std::borrow::Cow<'a, str>,
    pub(crate) rect: RectPx,
    pub(crate) align: ShellAlign,
    pub(crate) reveal: Option<crate::render::shell_text_reveal::PathAReveal>,
}

impl<'a> PanelStatic<'a> {
    /// The heading revealing `window` of its text `text`.
    pub(crate) fn title(
        text: impl Into<std::borrow::Cow<'a, str>>,
        rect: RectPx,
        align: ShellAlign,
        window: Kind1RevealWindow,
    ) -> Self {
        let reveal = Some(shell_reveal_path_a(window));
        let text = text.into();
        Self {
            text,
            rect,
            align,
            reveal,
        }
    }

    /// The status line [`paint_shell_status_line`] gives.
    pub(crate) fn status(label: PaintLabel<'a>) -> Self {
        Self {
            text: label.text,
            rect: label.rect,
            align: label.align,
            reveal: label.path_a_reveal,
        }
    }
}

/// The heading and the status line (each when it shows) from the panel's
/// widgets, in that order, at `scale`'s glyph size.
pub(crate) fn paint_panel_statics(
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    dialogs: &DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    statics: [Option<PanelStatic<'_>>; 2],
    scale: crate::ui::shell::geom::ShellScale,
    strip: RectPx,
) -> Vec<crate::render::shell_text::ShellTextDraw> {
    // The render holds `frontend` shared; the panel's tree is the one piece it
    // writes (a borrow flag, no lock).
    let mut panel = frontend.panel_statics.borrow_mut();
    let PanelStatics { gui, root } = &mut *panel;
    let root = *root;
    let mut reveals = [None; 2];
    for (index, shown) in statics.into_iter().enumerate() {
        let node = gui
            .tree()
            .children(root)
            .ok()
            .and_then(|c| c.get(index).copied());
        let Some(node) = node else { continue };
        let _ = gui.set(node, Prop::Visible, Value::Bool(shown.is_some()));
        let Some(shown) = shown else { continue };
        let _ = gui.set(node, Prop::Rect, Value::Rect(shown.rect));
        let _ = gui.set(node, Prop::Align, Value::Int(shown.align.0.into()));
        // The text is copied in only when it changes.
        if !matches!(gui.get(node, Prop::Text), Ok(Some(Value::Text(old))) if *old == *shown.text) {
            let _ = gui.set(node, Prop::Text, Value::Text(shown.text.into_owned()));
        }
        reveals[index] = shown.reveal;
    }
    let reveal_of = |id: i32| match id {
        PANEL_TITLE => reveals[0],
        PANEL_STATUS => reveals[1],
        _ => None,
    };
    let style = GuiStyle {
        reveal_of: Some(&reveal_of),
        status_strip: Some(strip),
        ..Default::default()
    };
    let mut paint = HudPaint::default();
    crate::app::frontend::skirmish_shell_render::gui_paint::paint_gui_into(
        &mut paint,
        ime,
        bit_font,
        shell_art,
        dialogs,
        rules,
        strings,
        None,
        gui,
        root,
        scale,
        &[],
        style,
    );
    paint.texts
}

pub(crate) fn family_status_strip(
    scale: crate::ui::shell::geom::ShellScale,
    width: i32,
    height: i32,
) -> RectPx {
    use crate::ui::shell::geom::{lower_strip_rect, right_panel_rects};

    if scale.is_unscaled() {
        lower_strip_rect(width, height)
    } else {
        let mut strip = scale.scale_rect(lower_strip_rect(800, 600));
        if scale.is_anchored_right() {
            strip.x = 0;
            strip.w = right_panel_rects(800, 600).scaled(scale).top.x;
        }
        strip
    }
}

/// Advance the showing family dialog's `0x71C` for this recomposition; the
/// frame loop commits it after present. No timer reaches the static while the
/// dialog's first-paint slide runs.
pub(crate) fn paint_shell_monitor(
    shell_art: &ShellArt,
    frontend: &mut FrontendState,
) -> Option<usize> {
    let frames = shell_art
        .main_menu_chrome()
        .map_or(0, |chrome| chrome.warning_monitor_frames.len());
    let timers = !crate::app::frontend::shell_transition::shell_slide_running(frontend);
    frontend.shell_monitor.paint(Instant::now(), frames, timers)
}

/// Heading `0x694` for this recomposition: keep the static's reveal window
/// matched to `text` so a live language or String Keys change never leaves a
/// longer heading truncated or stuck highlighted under the old reveal count.
pub(crate) fn paint_shell_page_title(
    shell_page_title: &mut PresentedKind1Static,
    text: &str,
    now: Instant,
) -> Option<Kind1RevealWindow> {
    shell_page_title.set_text(text, now);
    shell_page_title.paint(now)
}

/// Status line `0x695` for this recomposition: deliver the hover help text
/// (`0x4B2`, empty off every control) and return the label to draw, `None`
/// while the static is hidden or blank. Kind-1 paint passes left alignment
/// only (`0x00615A91`), so the text is top-left in the window.
pub(crate) fn paint_shell_status_line(
    shell_status_line: &mut PresentedKind1Static,
    text: String,
    window: RectPx,
) -> Option<PaintLabel<'static>> {
    let now = Instant::now();
    let status = shell_status_line;
    status.set_text(&text, now);
    let reveal = status.paint(now)?;
    (!text.is_empty()).then(|| PaintLabel {
        text: text.into(),
        rect: crate::ui::shell::layout::status_text_rect(window),
        align: ShellAlign::NONE,
        rgb: SHELL_TEXT_RGB_ENABLED,
        path_a_reveal: Some(shell_reveal_path_a(reveal)),
    })
}

/// Heading text of a shell page whose title depends only on `frontend` and
/// `strings` (`LoadSavedGame`, `MainMenu`, `Skirmish`, and score pages supply
/// their own headings at their paint sites).
fn static_page_title_text(
    frontend: &FrontendState,
    strings: &Strings,
    kind: crate::app::frontend::shell_transition::ShellSlideKind,
) -> Option<String> {
    use crate::app::frontend::shell_transition::ShellSlideKind;
    let key = match kind {
        ShellSlideKind::SinglePlayer => {
            crate::ui::single_player_shell::SINGLE_PLAYER_PAGE.title_key
        }
        ShellSlideKind::MoviesAndCredits => {
            crate::ui::movies_credits_shell::MOVIES_CREDITS_PAGE.title_key
        }
        ShellSlideKind::MovieList => crate::ui::movies_credits_shell::MOVIE_LIST_PAGE.title_key,
        ShellSlideKind::Replays => crate::ui::replays_shell::PAGE.title_key,
        ShellSlideKind::Mods => crate::ui::mods_shell::PAGE.title_key,
        ShellSlideKind::Campaign => crate::ui::campaign_shell::CAMPAIGN_PAGE.title_key,
        ShellSlideKind::WolWelcome => crate::ui::wol_shell::WOL_WELCOME_PAGE.title_key,
        ShellSlideKind::WolLogin => wol_login_title_key(
            frontend
                .wol
                .as_ref()
                .and_then(|visit| visit.login())
                .map(|login| login.policy),
        ),
        ShellSlideKind::WolLobby => crate::ui::wol_shell::WOL_LOBBY_TITLE_KEY,
        ShellSlideKind::WolOptions => crate::ui::wol_options::PAGE.title_key,
        ShellSlideKind::WolSoundOptions => crate::ui::shell::sound::SHELL_SOUND_PAGE.title_key,
        ShellSlideKind::WolAutoLoginQuery => crate::ui::wol_persona::AUTO_LOGIN_PAGE.title_key,
        ShellSlideKind::WolLocale => crate::ui::wol_persona::LOCALE_PAGE.title_key,
        ShellSlideKind::WolMyInformation => crate::ui::wol_my_info::PAGE.title_key,
        ShellSlideKind::WolBuddyList => crate::ui::wol_buddy::PAGE.title_key,
        ShellSlideKind::WolQuickMatch => crate::ui::wol_quick_match::PAGE.title_key,
        ShellSlideKind::WolAddBuddyQuery => crate::ui::wol_persona::ADD_BUDDY_PAGE.title_key,
        ShellSlideKind::Keyboard => crate::ui::shell::keyboard::KEYBOARD_PAGE.title_key,
        ShellSlideKind::LanLobby => crate::ui::lan_shell::PAGE.title_key,
        ShellSlideKind::NetworkSetup(dialog) => dialog.page().title_key,
        ShellSlideKind::ChooseMap => crate::ui::skirmish_shell::CHOOSE_MAP_TITLE_KEY,
        ShellSlideKind::RandomMap => crate::ui::skirmish_shell::RANDOM_MAP_TITLE_KEY,
        // The Options heading is the dialog's own resolved label.
        ShellSlideKind::Options => {
            return Some(
                frontend
                    .options_dialog
                    .as_ref()
                    .map(|dialog| dialog.shell_title_text().to_owned())
                    .unwrap_or_default(),
            );
        }
        ShellSlideKind::LoadSavedGame
        | ShellSlideKind::MainMenu
        | ShellSlideKind::Skirmish
        | ShellSlideKind::Score
        | ShellSlideKind::CampaignScore
        | ShellSlideKind::CampaignEnd => return None,
    };
    Some(strings.text(key))
}

/// Heading text of the menu page a first-paint slide belongs to.
pub(crate) fn active_page_title_text(
    frontend: &FrontendState,
    saved_games: &SavedGamesPage,
    strings: &Strings,
    kind: crate::app::frontend::shell_transition::ShellSlideKind,
) -> String {
    use crate::app::frontend::shell_transition::ShellSlideKind;
    if kind == ShellSlideKind::LoadSavedGame {
        let key = saved_games.browser().map_or(
            crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE.title_key,
            |browser| browser.game_title_label().0,
        );
        return strings.text(key);
    }
    static_page_title_text(frontend, strings, kind).unwrap_or_default()
}

fn wol_login_title_key(policy: Option<crate::ui::wol_login::LoginPolicy>) -> &'static str {
    policy
        .unwrap_or(crate::ui::wol_login::LoginPolicy::Legacy)
        .page_spec()
        .title_key
}

/// Paint whichever RA2TS menu page the route selects.
pub(crate) fn render_active_menu_page<R>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<MenuPageRenderResult> {
    match FamilyPage::menu_page(frontend, movie_player, movies) {
        Some(page) => render_menu_page(
            platform,
            renderer,
            shell_art,
            frontend,
            movie_player,
            movies,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            settings,
            saved_games,
            encoder,
            destination,
            page,
        ),
        None => Ok(MenuPageRenderResult::Fallback),
    }
}

/// Single Player `0x100` or Movies & Credits `0x101`: the RA2TS movie under
/// the shared family shell.
pub(crate) fn render_menu_page<R>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    page: FamilyPage,
) -> Result<MenuPageRenderResult> {
    use crate::app::frontend::main_menu_shell_render as movie;
    movie::ensure_movie_for_current_layout(
        renderer,
        frontend,
        process_assets,
        settings,
        page.movie_owner(),
    )?;
    if frontend.main_menu_shell_error.is_some()
        || !family_art_ready(renderer, shell_art, process_assets, settings)
    {
        frontend
            .main_menu_shell_error
            .get_or_insert_with(|| crate::i18n::tr("VERA:MenuResourcesMissing"));
        return Ok(MenuPageRenderResult::Fallback);
    }
    // While either slide runs the RA2TS static shows no movie and gets no
    // timer (`0x006071E0`; the teardown also stops it with 0x4E2), so the
    // shell background shows and the movie clock starts after the slide.
    let sliding = crate::app::frontend::shell_transition::shell_exit_wave(
        &frontend.shell_exit,
        page.slide_kind(),
    )
    .is_some()
        || frontend.shell_first_paint_slide.is_some();
    if !movie::step_ra2ts_movie(platform, &renderer.gpu, frontend, !sliding) {
        return Ok(MenuPageRenderResult::Fallback);
    }
    let wide_main_menu = settings.wide_main_menu();
    let tree = page.tree(&renderer.gpu, frontend, dialogs, wide_main_menu);
    let layout = page.layout(&renderer.gpu, wide_main_menu);
    movie::sync_wide_backdrop(renderer, shell_art, frontend, &layout, page.wide_page());
    let panel = page_panel_state(
        shell_art,
        frontend,
        strings,
        page.slide_kind(),
        true,
        |_| page.status_key(dialogs),
        layout.status_help,
    );
    let title = page.spec().title_key;
    let mut frame = FamilyFrame::new("Menu Page Shell", &layout, panel, title);
    // Menu pages have no parent background under the movie; while a slide
    // runs the RA2TS area shows the shell background instead.
    frame.backdrop = sliding;
    frame.wide =
        movie::wide_backdrop_draws(renderer, shell_art, frontend, &layout, page.wide_page());
    frame
        .under
        .extend(movie::movie_draw(&frontend.main_menu_movie, layout.movie).filter(|_| !sliding));
    let frame = frame.on(dialogs, page.dialog(), &tree);
    encode_family_page(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        dialogs,
        shell_layout,
        match_state,
        rules_source,
        shell_rules,
        strings,
        settings,
        saved_games,
        encoder,
        destination,
        frame,
    );
    Ok(MenuPageRenderResult::Rendered)
}

/// Whether the family shell's art is ready: the right panel's, and the
/// Skirmish family's that the pages' buttons and lists paint with.
pub(crate) fn family_art_ready(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) -> bool {
    shell_art.main_menu_chrome().is_some()
        && crate::app::App::ensure_skirmish_shell_chrome(
            renderer,
            shell_art,
            process_assets,
            options_profile,
        )
}

/// One family page frame for [`encode_family_page`].
pub(crate) struct FamilyFrame<'a> {
    pub(crate) label: &'static str,
    pub(crate) layout: &'a MenuPageLayout,
    pub(crate) panel: PanelState,
    /// Heading `0x694`'s CSF key, shown while `panel.title` reveals it.
    pub(crate) title_key: &'static str,
    /// The tree whose nodes `ids` the column's buttons are (its root): the
    /// owner-draw type-1 buttons with their captions, in `style`.
    pub(crate) buttons: Option<(&'a Gui, NodeId)>,
    pub(crate) ids: Vec<u16>,
    pub(crate) style: GuiStyle<'a>,
    /// The family parent background ([`shell_parent_background_instances`])
    /// goes under everything.
    pub(crate) backdrop: bool,
    /// A VERA wide page: the art that fills it, behind the movie and the
    /// parent background where the page draws them, which stay in the 4:3
    /// page's place. None on a page that is not wide.
    pub(crate) wide: Option<Vec<TexturedDraw<'a>>>,
    /// Family list boxes over that background, each its window and, when it
    /// shows one, its scrollbar ([`push_family_list_backing`]).
    pub(crate) list_boxes: Vec<(RectPx, Option<RectPx>)>,
    /// The page's own art under the right panel, in draw order.
    pub(crate) under: Vec<TexturedDraw<'a>>,
    /// Other art over the panel, under the buttons (a score page's own).
    pub(crate) over_panel_art: Vec<TexturedDraw<'a>>,
    /// The page's own text, drawn before the heading and status line.
    pub(crate) labels: Vec<PaintLabel<'a>>,
    /// Skirmish-atlas sprites over the buttons (a list, a prompt), with
    /// their text after all other text.
    pub(crate) over: HudPaint,
    /// Whether this pass draws the cursor (a box painted over the page next
    /// draws it instead).
    pub(crate) cursor: bool,
}

impl<'a> FamilyFrame<'a> {
    pub(crate) fn new(
        label: &'static str,
        layout: &'a MenuPageLayout,
        panel: PanelState,
        title_key: &'static str,
    ) -> Self {
        Self {
            label,
            layout,
            panel,
            title_key,
            buttons: None,
            ids: layout.buttons.iter().map(|button| button.id).collect(),
            style: GuiStyle::default(),
            backdrop: false,
            wide: None,
            list_boxes: Vec::new(),
            under: Vec::new(),
            over_panel_art: Vec::new(),
            labels: Vec::new(),
            over: HudPaint::default(),
            cursor: true,
        }
    }

    /// The column's buttons are `dialog`'s nodes on the shell controller,
    /// or `scratch`'s ([`page_tree`]).
    pub(crate) fn on(
        self,
        shell_controller: &'a DialogController,
        dialog: DialogResourceId,
        scratch: &'a Option<(Gui, NodeId)>,
    ) -> Self {
        let controller = shell_controller;
        let buttons = match scratch {
            Some((gui, root)) => Some((gui, *root)),
            None => controller
                .root_in(dialog)
                .map(|root| (controller.gui(), root)),
        };
        Self { buttons, ..self }
    }
}

/// Compose and present one family page: its art, the right panel and lower
/// strip with the monitor, the button column (owner-draw buttons with their
/// captions, or the slide's tiles), the page's text, heading and status line,
/// what it draws over them, and the cursor.
pub(crate) fn encode_family_page<R>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    frame: FamilyFrame<'_>,
) {
    let (Some(chrome), Some(atlas)) = (shell_art.main_menu_chrome(), shell_art.skirmish_chrome())
    else {
        return;
    };
    let FamilyFrame {
        label,
        layout,
        panel,
        title_key,
        buttons,
        ids,
        style,
        backdrop,
        wide,
        list_boxes,
        under,
        over_panel_art,
        labels,
        mut over,
        cursor,
    } = frame;
    let (screen, scale) = (layout.screen, layout.scale);
    let is_wide = wide.is_some();
    let mut draws = wide.unwrap_or_default();
    if backdrop {
        let placed = if is_wide { scale.centred() } else { scale };
        draws.push(TexturedDraw {
            texture: &chrome.texture,
            instances: shell_parent_background_instances(chrome, screen.w, screen.h, placed),
        });
        let mut backings = Vec::new();
        for (window, bar) in list_boxes {
            let size = (screen.w, screen.h);
            push_family_list_backing(&mut backings, chrome, size, scale, window, bar);
        }
        draws.push(TexturedDraw {
            texture: &chrome.texture,
            instances: backings,
        });
    }
    draws.extend(under);
    let mut panel_sprites = shell_paint::paint_chrome(
        chrome,
        layout.right_panel,
        (!is_wide).then_some(layout.lower_strip),
        screen.w,
    );
    if is_wide {
        panel_sprites.extend(shell_paint::paint_wide_lower_strip(
            chrome.lower_side_large_lwscrnl,
            layout.lower_strip,
            scale,
            shell_paint::CHROME_DEPTH,
        ));
    }
    panel_sprites.extend(panel.monitor.and_then(|frame| {
        shell_paint::paint_warning_monitor(chrome, layout.warning_monitor, frame, scale)
    }));
    let mut widgets = match (&panel.column, buttons) {
        (Some(draws), _) => {
            let column = shell_paint::paint_slide_column(chrome, layout.right_panel, draws);
            panel_sprites.extend(column);
            HudPaint::default()
        }
        (None, Some((gui, root))) => {
            let style = GuiStyle {
                buttons: ButtonArt::Column,
                ..style
            };
            paint_gui_ids(
                &platform.ime,
                &renderer.bit_font,
                shell_art,
                dialogs,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                strings,
                gui,
                root,
                ids,
                scale,
                style,
            )
        }
        (None, None) => HudPaint::default(),
    };
    let title = panel.title.map(|window| {
        let rect = layout.right_panel.family_title_caption(layout.title);
        let text = strings.text(title_key);
        PanelStatic::title(text, rect, ShellAlign::ART_CAPTION, window)
    });
    let mut text = shell_paint::paint_labels_scaled(&renderer.bit_font, &labels, scale.factor());
    let status = panel.status.map(PanelStatic::status);
    text.extend(paint_panel_statics(
        &platform.ime,
        &renderer.bit_font,
        shell_art,
        frontend,
        dialogs,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        strings,
        [title, status],
        scale,
        layout.lower_strip,
    ));
    // The column's widgets, then what goes over them, lane by lane: a
    // paint's own buffer where it alone holds the lane.
    let joined = |first: &mut HudPaint, then: &mut HudPaint, material| -> Vec<SpriteInstance> {
        let mut lane = first.take_lane(material);
        if lane.is_empty() {
            return then.take_lane(material);
        }
        then.drain_lane(material, &mut lane);
        lane
    };
    let column = joined(&mut widgets, &mut over, Material::Column);
    let controls = joined(&mut widgets, &mut over, Material::Controls);
    text.append(&mut widgets.texts);
    text.append(&mut over.texts);
    draws.push(TexturedDraw {
        texture: &chrome.texture,
        instances: panel_sprites,
    });
    draws.extend(over_panel_art);
    draws.push(TexturedDraw {
        texture: &chrome.texture,
        instances: column,
    });
    draws.push(TexturedDraw {
        texture: &atlas.texture,
        instances: controls,
    });
    encode_shell_pass(
        renderer,
        encoder,
        destination,
        label,
        ShellComposition {
            draws: &draws,
            text: &text,
            cursor: if cursor {
                software_cursor(
                    platform,
                    renderer,
                    shell_art,
                    frontend,
                    movie_player,
                    movies,
                    shell_layout,
                    match_state,
                    rules_source,
                    shell_rules,
                    settings,
                    saved_games,
                    CURSOR_DEPTH,
                )
            } else {
                None
            },
            effects: None,
            smooth_art: false,
        },
    );
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use crate::ui::single_player_shell::SINGLE_PLAYER_PAGE;

    #[test]
    fn wide_options_status_spans_the_drawn_lower_strip() {
        let page = crate::ui::shell::menu_page::compute_wide_layout(
            &crate::ui::main_menu_dialogs::options::shell::OPTIONS_PAGE,
            1920,
            1080,
        )
        .unwrap();
        assert!(page.scale.dialog_rect().x > 0);
        assert_eq!(
            family_status_strip(page.scale, 1920, 1080),
            page.lower_strip
        );
    }

    #[test]
    fn the_wol_login_heading_comes_from_the_drawn_page() {
        use crate::ui::wol_login::LoginPolicy;
        assert_eq!(
            wol_login_title_key(Some(LoginPolicy::Account)),
            "VERA:OnlineTitle"
        );
        assert_eq!(
            wol_login_title_key(Some(LoginPolicy::Legacy)),
            "GUI:LoginScreen"
        );
        assert_eq!(wol_login_title_key(None), "GUI:LoginScreen");
    }

    #[test]
    fn status_help_includes_disabled_load() {
        let layout = crate::ui::single_player_shell::compute_layout(800, 600);
        let dialog = SINGLE_PLAYER_PAGE.dialog;
        let mut c = crate::ui::shell::controller::DialogController::default();
        c.ensure_active(dialog);
        let rect_of = |id| layout.button_rect(id);
        menu_page::sync_nodes(
            &mut c,
            dialog,
            || SINGLE_PLAYER_PAGE.nodes(),
            rect_of,
            &[(0x0689, false)],
        );
        assert_eq!(menu_page::hovered_help(&c, dialog), None);
        c.on_input(vera20k_gui::InputEvent::PointerMove { x: 700, y: 250 });
        assert_eq!(
            menu_page::hovered_help(&c, dialog).as_deref(),
            Some("STT:SingleButtonLoadSavedGame")
        );
    }

    #[test]
    fn gsi_13_26_menu_page_steady_frame_uses_rgb565_presenter_after_full_composition() {
        let source = include_str!("menu_page_render.rs");
        let production = source
            .split_once("#[cfg(test)]")
            .expect("test module follows production renderer")
            .0;
        let renderer = &production[production
            .find("pub(crate) fn render_menu_page")
            .expect("production renderer")..];
        assert!(renderer.contains("destination: &wgpu::Texture"));
        let fallback_returns: Vec<_> = renderer
            .match_indices("return Ok(MenuPageRenderResult::Fallback)")
            .map(|(index, _)| index)
            .collect();
        let pass = renderer
            .find("encode_shell_pass(")
            .expect("shared RGB565 composition pass");
        assert_eq!(fallback_returns.len(), 2);
        assert!(fallback_returns.iter().all(|&index| index < pass));

        // The shared pass composes everything, the cursor last, before the
        // RGB565 presentation.
        let shared = include_str!("shell_pass.rs");
        let encoder = &shared[shared
            .find("pub(crate) fn encode_shell_pass")
            .expect("shared encoder")..];
        let source_view = encoder
            .find("shell_surface_presenter.source_render_view()")
            .expect("RGB565 presenter source view");
        let render_pass = encoder
            .find("encoder.begin_render_pass")
            .expect("complete shell render pass");
        let cursor = encoder.find("if let (Some((texture, _))").expect("cursor");
        let retained = encoder
            .find("stage_cursor_free_composition(")
            .expect("cursor-free backing");
        let pass_end = encoder
            .rfind("drop(pass);")
            .expect("cursor render pass end");
        let present = encoder.find("presenter.encode_present(").expect("present");
        assert!(source_view < render_pass);
        assert!(render_pass < cursor);
        assert!(render_pass < retained);
        assert!(retained < cursor);
        assert!(cursor < pass_end);
        assert!(pass_end < present);

        // Steady dispatch presents the page directly to the swapchain.
        let app_source = include_str!("../frame.rs");
        let dispatch = &app_source[app_source
            .find("ScreenPage::SinglePlayer | ScreenPage::MoviesAndCredits =>")
            .expect("menu page steady dispatch")..];
        let shell_call = dispatch
            .find("render_active_menu_page")
            .expect("menu page renderer call");
        let dispatch_end = dispatch[shell_call..]
            .find("MainMenuShellRenderResult")
            .expect("next shell dispatch");
        assert!(dispatch[shell_call..shell_call + dispatch_end].contains("&output.texture"));
    }
}
