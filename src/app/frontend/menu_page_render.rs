//! The family pages' shared shell: the right-panel pages (main menu `0xE2`,
//! Single Player `0x100`, Movies & Credits `0x101`, the movie list `0x129`,
//! Mods, campaign `0x94`, Load Saved Game `0xB7` and the score pages) paint
//! their panel, monitor, heading and status line, and their button column's
//! `vera20k-gui` nodes through `gui_paint`, in [`encode_family_page`], each
//! with what it draws under and over them. [`FamilyPage`] names the pages
//! whose buttons are `ui::shell::menu_page` specs.

use crate::app::frontend::frontend_owners::{CampaignShellOwner, MainMenuOwner};
use crate::app::frontend::main_menu_shell_render::{
    Ra2tsDialogOwner, push_family_list_backing, shell_parent_background_instances,
    shell_reveal_path_a,
};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::{ShellChromeOwner, ShellSlideKind};
use crate::app::frontend::shell_cursor::ShellCursorContext;
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_pass::{
    ShellComposition, TexturedDraw, encode_shell_pass, encode_shell_pass_with_popup,
};
use crate::app::frontend::skirmish_shell_render::gui_paint::{ButtonArt, GuiStyle, paint_gui_ids};
use crate::app::input::state::MatchInputState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_route::ShellRoute;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::app::types::ImeState;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::movie_backdrop::WidePage;
use crate::render::shell_paint::{self, CURSOR_DEPTH, PaintLabel, SHELL_TEXT_RGB_ENABLED};
use crate::ui::campaign_shell::{CampaignMenu, CampaignShellState};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::menu_page::{self, MenuPageLayout, MenuPageSpec};
use crate::ui::shell::slide::{ColumnDraw, ShellFrameWave};
use crate::ui::shell::static_reveal::Kind1RevealWindow;
use crate::ui::shell::static_reveal::PresentedKind1Static;
use crate::ui::single_player_shell::SinglePlayerShellState;
use crate::util::time::Instant;

use anyhow::Result;

use vera20k_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

pub enum MenuPageRenderResult {
    Rendered,
    Fallback,
}

/// A family page whose buttons are `vera20k-gui` nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FamilyPage {
    MainMenu,
    SinglePlayer,
    MoviesAndCredits,
    Campaign,
}

impl FamilyPage {
    /// Which RA2TS menu page owns the `MainMenu` screen, if any.
    pub fn menu_page(
        screen: &GameScreen,
        shell_route: ShellRoute,
        movie_playing: bool,
        credits_rolling: bool,
    ) -> Option<Self> {
        if *screen != GameScreen::MainMenu {
            return None;
        }
        // Play_Movie and Show_Credits run after the page is destroyed.
        if movie_playing || credits_rolling {
            return None;
        }
        match shell_route {
            ShellRoute::SinglePlayer => Some(Self::SinglePlayer),
            ShellRoute::MoviesAndCredits => Some(Self::MoviesAndCredits),
            _ => None,
        }
    }

    pub fn spec(self) -> &'static MenuPageSpec {
        match self {
            Self::MainMenu => &crate::ui::main_menu_shell::MAIN_MENU_PAGE,
            Self::SinglePlayer => &crate::ui::single_player_shell::SINGLE_PLAYER_PAGE,
            Self::MoviesAndCredits => &crate::ui::movies_credits_shell::MOVIES_CREDITS_PAGE,
            Self::Campaign => &crate::ui::campaign_shell::CAMPAIGN_PAGE,
        }
    }

    pub fn dialog(self) -> DialogResourceId {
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
    pub fn nodes(self, campaign: &CampaignMenu) -> vera20k_gui::NodeSpec {
        match self {
            Self::MainMenu => crate::ui::main_menu_shell::nodes(crate::util::ra2_launch::enabled()),
            Self::Campaign => crate::ui::campaign_shell::nodes(campaign),
            _ => self.spec().nodes(),
        }
    }

    /// `wide_main_menu` is `[VERA] WideMainMenu=`.
    pub fn layout(self, gpu: &GpuContext, wide_main_menu: bool) -> MenuPageLayout {
        match self {
            Self::MainMenu => shell_layout::main_menu_layout(gpu, wide_main_menu).page(),
            Self::SinglePlayer | Self::MoviesAndCredits => {
                shell_layout::movie_page_layout(gpu, self.spec(), wide_main_menu)
            }
            Self::Campaign => shell_layout::campaign_layout(gpu, wide_main_menu).page,
        }
    }

    /// Single Player keeps Load Saved Game available for replay history even
    /// without saves. The campaign list enables Load once it has a selection.
    pub fn enabled(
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
    pub fn status_key(self, shell_controller: &DialogController) -> Option<String> {
        let controller = shell_controller;
        self.reads(controller)
            .then(|| menu_page::hovered_help(controller, self.dialog()))
            .flatten()
    }

    /// The page's button tree ([`page_tree`]).
    pub fn tree(
        self,
        gpu: &GpuContext,
        single_player_shell_state: &SinglePlayerShellState,
        campaign_state: Option<&CampaignShellState>,
        dialogs: &mut DialogController,
        wide_main_menu: bool,
    ) -> Option<(Gui, NodeId)> {
        let layout = self.layout(gpu, wide_main_menu);
        let campaign = (self == Self::Campaign)
            .then(|| shell_layout::campaign_layout(gpu, wide_main_menu));
        let stock = CampaignMenu::Stock;
        let menu = campaign_state.map_or(&stock, CampaignShellState::menu);
        let rect_of = |id| match &campaign {
            Some(campaign) => campaign.control_rect(menu, id),
            None => layout.button_rect(id),
        };
        let enabled = self.enabled(single_player_shell_state, campaign_state);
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
pub fn page_tree(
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
pub struct PanelState {
    /// The page's teardown slide-out runs.
    pub leaving: bool,
    /// The slide engine's (or a shuttered backdrop's) tile column, drawn in
    /// place of the buttons and their captions (`0x006071E0`).
    pub column: Option<Vec<ColumnDraw>>,
    /// The `0x71C` monitor frame.
    pub monitor: Option<usize>,
    /// Heading `0x694`'s reveal.
    pub title: Option<Kind1RevealWindow>,
    /// Status line `0x695`.
    pub status: Option<PaintLabel<'static>>,
}

/// The CSF text of a status help key; empty off every control.
pub fn help_text(strings: &Strings, key: Option<&str>) -> String {
    key.map(|key| strings.text(key)).unwrap_or_default()
}

/// The slide and statics of a family page other than `0xE2`: its teardown
/// slide-out or its entry slide, then the monitor (when it has one), heading
/// and status line with `status_key`'s help. The teardown starts with a full
/// dialog repaint (`0x00622C4F`) and pumps no messages until it ends: the
/// statics stay blank and the monitor window shows the right panel's own art.
pub fn page_panel_state(
    shell_art: &ShellArt,
    chrome: &mut ShellChromeOwner,
    exit_wave: Option<&ShellFrameWave>,
    strings: &Strings,
    kind: ShellSlideKind,
    monitor: bool,
    status_key: Option<&str>,
    status_rect: RectPx,
    options_title: Option<&str>,
    wol_login_policy: Option<crate::ui::wol_login::LoginPolicy>,
) -> PanelState {
    if let Some(wave) = exit_wave {
        return PanelState {
            leaving: true,
            column: Some(wave.button_draws()),
            ..PanelState::default()
        };
    }
    let column = chrome.first_paint_slide().map(|wave| wave.button_draws());
    let slide_running = column.is_some();
    let monitor = if monitor {
        paint_shell_monitor(shell_art, chrome, slide_running)
    } else {
        None
    };
    let now = Instant::now();
    let title = match static_page_title_text(wol_login_policy, options_title, strings, kind) {
        Some(heading) => paint_shell_page_title(chrome.page_title_mut(), &heading, now),
        None => chrome.page_title_mut().paint(now),
    };
    let text = help_text(strings, status_key);
    let status = paint_shell_status_line(chrome.status_line_mut(), text, status_rect);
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
pub struct PanelStatics {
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
pub struct PanelStatic<'a> {
    pub text: std::borrow::Cow<'a, str>,
    pub rect: RectPx,
    pub align: ShellAlign,
    pub reveal: Option<crate::render::shell_text_reveal::PathAReveal>,
}

impl<'a> PanelStatic<'a> {
    /// The heading revealing `window` of its text `text`.
    pub fn title(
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
    pub fn status(label: PaintLabel<'a>) -> Self {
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
pub fn paint_panel_statics(
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    panel: &mut PanelStatics,
    dialogs: &DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    statics: [Option<PanelStatic<'_>>; 2],
    scale: crate::ui::shell::geom::ShellScale,
    strip: RectPx,
) -> Vec<crate::render::shell_text::ShellTextDraw> {
    let PanelStatics { gui, root } = panel;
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

pub fn family_status_strip(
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
pub fn paint_shell_monitor(
    shell_art: &ShellArt,
    chrome: &mut ShellChromeOwner,
    slide_running: bool,
) -> Option<usize> {
    let frames = shell_art
        .main_menu_chrome()
        .map_or(0, |chrome| chrome.warning_monitor_frames.len());
    chrome.monitor_mut().paint(Instant::now(), frames, !slide_running)
}

/// Heading `0x694` for this recomposition: keep the static's reveal window
/// matched to `text` so a live language or String Keys change never leaves a
/// longer heading truncated or stuck highlighted under the old reveal count.
pub fn paint_shell_page_title(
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
pub fn paint_shell_status_line(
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

/// Heading text of a shell page whose title depends only on its page kind and
/// `strings` (`LoadSavedGame`, `MainMenu`, `Skirmish`, and score pages supply
/// their own headings at their paint sites).
fn static_page_title_text(
    wol_login_policy: Option<crate::ui::wol_login::LoginPolicy>,
    options_title: Option<&str>,
    strings: &Strings,
    kind: ShellSlideKind,
) -> Option<String> {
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
        ShellSlideKind::MixMods => crate::ui::mix_mods_shell::PAGE.title_key,
        ShellSlideKind::GetMods => crate::ui::get_mods_shell::PAGE.title_key,
        ShellSlideKind::PlayProfiles => crate::ui::play_profiles_shell::PAGE.title_key,
        ShellSlideKind::Campaign => crate::ui::campaign_shell::CAMPAIGN_PAGE.title_key,
        ShellSlideKind::WolWelcome => crate::ui::wol_shell::WOL_WELCOME_PAGE.title_key,
        ShellSlideKind::WolLogin => wol_login_title_key(wol_login_policy),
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
            return Some(options_title.unwrap_or_default().to_owned());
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
pub fn active_page_title_text(
    wol_login_policy: Option<crate::ui::wol_login::LoginPolicy>,
    options_title: Option<&str>,
    saved_games: &SavedGamesPage,
    strings: &Strings,
    kind: ShellSlideKind,
) -> String {
    if kind == ShellSlideKind::LoadSavedGame {
        let key = saved_games.browser().map_or(
            crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE.title_key,
            |browser| browser.game_title_label().0,
        );
        return strings.text(key);
    }
    static_page_title_text(wol_login_policy, options_title, strings, kind).unwrap_or_default()
}

fn wol_login_title_key(policy: Option<crate::ui::wol_login::LoginPolicy>) -> &'static str {
    policy
        .unwrap_or(crate::ui::wol_login::LoginPolicy::Legacy)
        .page_spec()
        .title_key
}

/// Paint whichever RA2TS menu page the route selects.
pub fn render_active_menu_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    campaign_shell: &CampaignShellOwner,
    exit_wave: Option<&ShellFrameWave>,
    movie_playing: bool,
    credits_rolling: bool,
    dialogs: &mut DialogController,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    cursor_ctx: ShellCursorContext,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<MenuPageRenderResult> {
    match FamilyPage::menu_page(
        chrome.screen(),
        chrome.shell_route(),
        movie_playing,
        credits_rolling,
    ) {
        Some(page) => render_menu_page(
            platform,
            renderer,
            shell_art,
            chrome,
            main_menu,
            campaign_shell,
            exit_wave,
            dialogs,
            input,
            match_presentation,
            cursor_ctx,
            rules,
            process_assets,
            strings,
            settings,
            encoder,
            destination,
            page,
        ),
        None => Ok(MenuPageRenderResult::Fallback),
    }
}

/// Single Player `0x100` or Movies & Credits `0x101`: the RA2TS movie under
/// the shared family shell.
pub fn render_menu_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    campaign_shell: &CampaignShellOwner,
    exit_wave: Option<&ShellFrameWave>,
    dialogs: &mut DialogController,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    cursor_ctx: ShellCursorContext,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    page: FamilyPage,
) -> Result<MenuPageRenderResult> {
    use crate::app::frontend::main_menu_shell_render as movie;
    movie::ensure_movie_for_current_layout(
        renderer,
        main_menu,
        process_assets,
        settings,
        page.movie_owner(),
    )?;
    if main_menu.shell_error().is_some()
        || !family_art_ready(renderer, shell_art, process_assets, settings)
    {
        main_menu.ensure_shell_error(|| crate::i18n::tr("VERA:MenuResourcesMissing"));
        return Ok(MenuPageRenderResult::Fallback);
    }
    // While either slide runs the RA2TS static shows no movie and gets no
    // timer (`0x006071E0`; the teardown also stops it with 0x4E2), so the
    // shell background shows and the movie clock starts after the slide.
    let sliding = exit_wave.is_some() || chrome.first_paint_slide().is_some();
    if !movie::step_ra2ts_movie(platform, &renderer.gpu, main_menu, !sliding) {
        return Ok(MenuPageRenderResult::Fallback);
    }
    let wide_main_menu = settings.wide_main_menu();
    let tree = page.tree(
        &renderer.gpu,
        main_menu.single_player_shell_state(),
        campaign_shell.state(),
        dialogs,
        wide_main_menu,
    );
    let layout = page.layout(&renderer.gpu, wide_main_menu);
    movie::sync_wide_backdrop(renderer, shell_art, main_menu, &layout, page.wide_page());
    let status_key = page.status_key(dialogs);
    let panel = page_panel_state(
        shell_art,
        chrome,
        exit_wave,
        strings,
        page.slide_kind(),
        true,
        status_key.as_deref(),
        layout.status_help,
        None,
        None,
    );
    let title = page.spec().title_key;
    let mut frame = FamilyFrame::new("Menu Page Shell", &layout, panel, title);
    // Menu pages have no parent background under the movie; while a slide
    // runs the RA2TS area shows the shell background instead.
    frame.backdrop = sliding;
    frame.wide = movie::wide_backdrop_draws(
        renderer,
        shell_art,
        main_menu.movie(),
        &layout,
        page.wide_page(),
    );
    frame
        .under
        .extend(movie::movie_draw(main_menu.movie(), layout.movie).filter(|_| !sliding));
    let frame = frame.on(dialogs, page.dialog(), &tree);
    encode_family_page(
        platform,
        renderer,
        shell_art,
        chrome,
        dialogs,
        input,
        match_presentation,
        cursor_ctx,
        rules,
        strings,
        encoder,
        destination,
        frame,
    );
    Ok(MenuPageRenderResult::Rendered)
}

/// Whether the family shell's art is ready: the right panel's, and the
/// Skirmish family's that the pages' buttons and lists paint with.
pub fn family_art_ready(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) -> bool {
    shell_art.main_menu_chrome().is_some()
        && crate::app::shell_skirmish::ensure_skirmish_shell_chrome(
            renderer,
            shell_art,
            process_assets,
            options_profile,
        )
}

/// One family page frame for [`encode_family_page`].
pub struct FamilyFrame<'a> {
    pub label: &'static str,
    pub layout: &'a MenuPageLayout,
    pub panel: PanelState,
    /// Heading `0x694`'s CSF key, shown while `panel.title` reveals it.
    pub title_key: &'static str,
    /// The tree whose nodes `ids` the column's buttons are (its root): the
    /// owner-draw type-1 buttons with their captions, in `style`.
    pub buttons: Option<(&'a Gui, NodeId)>,
    pub ids: Vec<u16>,
    pub style: GuiStyle<'a>,
    /// The family parent background ([`shell_parent_background_instances`])
    /// goes under everything.
    pub backdrop: bool,
    /// A VERA wide page: the art that fills it, behind the movie and the
    /// parent background where the page draws them, which stay in the 4:3
    /// page's place. None on a page that is not wide.
    pub wide: Option<Vec<TexturedDraw<'a>>>,
    /// Family list boxes over that background, each its window and, when it
    /// shows one, its scrollbar ([`push_family_list_backing`]).
    pub list_boxes: Vec<(RectPx, Option<RectPx>)>,
    /// The page's own art under the right panel, in draw order.
    pub under: Vec<TexturedDraw<'a>>,
    /// Other art over the panel, under the buttons (a score page's own).
    pub over_panel_art: Vec<TexturedDraw<'a>>,
    /// The page's own text, drawn before the heading and status line.
    pub labels: Vec<PaintLabel<'a>>,
    /// Skirmish-atlas sprites over the buttons (a list, a prompt), with
    /// their text after all other text.
    pub over: HudPaint,
    /// Whether this pass draws the cursor (a box painted over the page next
    /// draws it instead).
    pub cursor: bool,
}

impl<'a> FamilyFrame<'a> {
    pub fn new(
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
    pub fn on(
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
pub fn encode_family_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    chrome: &mut crate::app::frontend::shell_chrome::ShellChromeOwner,
    dialogs: &DialogController,
    input: &mut crate::app::input::state::MatchInputState,
    presentation: &crate::app::presentation::state::MatchPresentationState,
    cursor_ctx: crate::app::frontend::shell_cursor::ShellCursorContext,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    frame: FamilyFrame<'_>,
) {
    let (Some(menu_chrome), Some(atlas)) =
        (shell_art.main_menu_chrome(), shell_art.skirmish_chrome())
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
            texture: &menu_chrome.texture,
            instances: shell_parent_background_instances(menu_chrome, screen.w, screen.h, placed),
        });
        let mut backings = Vec::new();
        for (window, bar) in list_boxes {
            let size = (screen.w, screen.h);
            push_family_list_backing(&mut backings, menu_chrome, size, scale, window, bar);
        }
        draws.push(TexturedDraw {
            texture: &menu_chrome.texture,
            instances: backings,
        });
    }
    draws.extend(under);
    let mut panel_sprites = shell_paint::paint_chrome(
        menu_chrome,
        layout.right_panel,
        (!is_wide).then_some(layout.lower_strip),
        screen.w,
    );
    if is_wide {
        panel_sprites.extend(shell_paint::paint_wide_lower_strip(
            menu_chrome.lower_side_large_lwscrnl,
            layout.lower_strip,
            scale,
            shell_paint::CHROME_DEPTH,
        ));
    }
    panel_sprites.extend(panel.monitor.and_then(|frame| {
        shell_paint::paint_warning_monitor(menu_chrome, layout.warning_monitor, frame, scale)
    }));
    let mut widgets = match (&panel.column, buttons) {
        (Some(draws), _) => {
            let column = shell_paint::paint_slide_column(menu_chrome, layout.right_panel, draws);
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
                rules,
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
        chrome.panel_statics_mut(),
        dialogs,
        rules,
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
    let popup = joined(&mut widgets, &mut over, Material::Popup);
    text.append(&mut widgets.texts);
    text.append(&mut over.texts);
    let mut popup_text = widgets.popup_texts;
    popup_text.append(&mut over.popup_texts);
    draws.push(TexturedDraw {
        texture: &menu_chrome.texture,
        instances: panel_sprites,
    });
    draws.extend(over_panel_art);
    draws.push(TexturedDraw {
        texture: &menu_chrome.texture,
        instances: column,
    });
    draws.push(TexturedDraw {
        texture: &atlas.texture,
        instances: controls,
    });
    let composition = ShellComposition {
        draws: &draws,
        text: &text,
        cursor: if cursor {
            crate::app::frontend::shell_cursor::shell_cursor_sprite(
                platform,
                renderer,
                chrome.screen(),
                input,
                presentation,
                cursor_ctx,
                false,
                CURSOR_DEPTH,
            )
        } else {
            None
        },
        effects: None,
        smooth_art: false,
    };
    if popup.is_empty() && popup_text.is_empty() {
        encode_shell_pass(renderer, encoder, destination, label, composition);
    } else {
        encode_shell_pass_with_popup(
            renderer,
            encoder,
            destination,
            label,
            composition,
            TexturedDraw {
                texture: &atlas.texture,
                instances: popup,
            },
            &popup_text,
        );
    }
}

#[cfg(all(test, tests_app_frontend_render))]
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
            .find("pub fn render_menu_page")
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
            .find("pub fn encode_shell_pass")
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
