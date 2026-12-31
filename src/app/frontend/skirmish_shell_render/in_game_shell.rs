//! Active-scenario shell composition: 621E90 -> 72F540, geometry 72FC60.
//! A complete RGB565 surface over the match frame: gamemd lays it out at the
//! game resolution, so a zoomed match zooms it with the battlefield. Here the
//! game resolution is the window chrome size in sidebar pixels
//! ([`in_game_shell_size`]): the frame's own while the window shows it, and
//! the window's under a whole-map spectator frame, which the window never
//! shows. At a larger Sidebar size (Options) the shell grows with the sidebar
//! and its column covers the battle's.

use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_cursor::{ShellCursorContext, shell_cursor_sprite};
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::input::dialog_page::InGameDialog;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::app::types::ImeState;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::main_menu_shell_chrome::CampaignScoreArt;
use crate::render::movie_backdrop::{MovieBackdrop, WidePage};
use crate::render::scaled_copy::ScaledSurface;
use crate::render::sidebar_chrome::{SidebarChromeAtlas, SidebarChromeEntry};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::in_game_shell::InGameShellLayout;
use crate::ui::sidebar::command_bar::spacer_pieces;
use crate::ui::sidebar::{ArtKey, SidebarPart};

pub use crate::app::input::in_game_shell_layout::{
    InGameShellGeometry, current_in_game_shell_layout, in_game_shell_cursor, in_game_shell_size,
};

/// Shared active-game art gate for the implemented full-screen modals.
pub fn native_in_game_shell_active(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    match_presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
) -> bool {
    *screen == GameScreen::InGame
        && matches!(
            menus.in_game_menu(),
            crate::ui::pause_menu::InGameMenuState::Menu
                | crate::ui::pause_menu::InGameMenuState::GameControls
                | crate::ui::pause_menu::InGameMenuState::AbortConfirm
                | crate::ui::pause_menu::InGameMenuState::Sound
                | crate::ui::pause_menu::InGameMenuState::Keyboard
                | crate::ui::pause_menu::InGameMenuState::SavedGame(_)
                | crate::ui::pause_menu::InGameMenuState::Diplomacy
                | crate::ui::pause_menu::InGameMenuState::MissionBriefing
                | crate::ui::pause_menu::InGameMenuState::DropshipLoadout
        )
        && (matches!(
            menus.in_game_menu(),
            crate::ui::pause_menu::InGameMenuState::Menu
                | crate::ui::pause_menu::InGameMenuState::GameControls
                | crate::ui::pause_menu::InGameMenuState::AbortConfirm
        ) || shell_art.skirmish_chrome().is_some())
        && crate::app::presentation::sidebar_render::current_sidebar_chrome_parts(
            sim_runtime,
            match_presentation,
            rules,
        )
        .is_some_and(|atlas| atlas.in_game_shell.panel_tile.is_some())
        && current_in_game_shell_layout(
            platform,
            renderer,
            screen,
            sim_runtime,
            match_presentation,
            menus,
            rules,
            settings,
        )
        .is_some()
}

/// Whether the software cursor (mouse.shp) should be active this frame.
pub fn software_cursor_active(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    screen: &GameScreen,
    has_shell_error: bool,
    sim_runtime: &SimHost,
    match_presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    paused: bool,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
) -> bool {
    let in_game_shell = || {
        native_in_game_shell_active(
            platform,
            renderer,
            shell_art,
            screen,
            sim_runtime,
            match_presentation,
            menus,
            rules,
            settings,
        )
    };
    platform.owns_pointer()
        && !(*screen == GameScreen::MainMenu && has_shell_error)
        && (match_presentation.atlases().software_cursor().is_some()
            || (match_presentation.atlases().has_ra2_shell_cursor()
                && (*screen != GameScreen::InGame || in_game_shell())))
        && (!paused
            || in_game_shell()
            || menus.in_game_menu().draws_over_battlefield())
}

/// Native blit at canvas size, with an optional source-preserving clip. Only
/// the background and LSPACER are stretched ([`push_art_scaled`]).
pub fn push_art(
    out: &mut Vec<SpriteInstance>,
    entry: SidebarChromeEntry,
    rect: RectPx,
    clip: RectPx,
) {
    let [w, h] = entry.pixel_size.map(|v| v as i32);
    push_art_scaled(out, entry, RectPx::new(rect.x, rect.y, w, h), clip);
}

/// What an in-game shell dialog draws over the shell art, in order.
pub struct InGamePaint<'a> {
    pub atlas: &'a SidebarChromeAtlas,
    pub shell: InGameShellGeometry,
    /// The side whose colours the buttons' captions take.
    pub theme: crate::ui::sidebar::SidebarTheme,
    pub art: Vec<SpriteInstance>,
    pub controls: Vec<SpriteInstance>,
    pub texts: Vec<crate::render::shell_text::ShellTextDraw>,
    /// An open drop-down list, over all of these. Its page takes it out and
    /// hands it to [`render_shell_frame`].
    pub overlay: ShellFrameOverlay,
}

impl<'a> InGamePaint<'a> {
    /// The active-game shell's art, nothing over it yet.
    pub fn new(
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        screen: &GameScreen,
        shell_layout: &ShellLayout,
        sim_runtime: &SimHost,
        match_presentation: &'a MatchPresentationState,
        menus: &MatchMenusState,
        rules: Option<&'a crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> Self {
        let shell = current_in_game_shell_layout(
            platform,
            renderer,
            screen,
            sim_runtime,
            match_presentation,
            menus,
            rules,
            settings,
        )
        .expect("active-game shell geometry");
        let atlas = crate::app::presentation::sidebar_render::current_sidebar_chrome_parts(
            sim_runtime,
            match_presentation,
            rules,
        )
        .expect("active-game shell art");
        InGamePaint {
            atlas,
            shell,
            theme: crate::app::presentation::sidebar_render::current_sidebar_theme_parts(
                sim_runtime,
                match_presentation,
                rules,
            ),
            art: background_instances(
                renderer,
                shell_art,
                shell_layout,
                sim_runtime,
                match_presentation,
                rules,
                atlas,
                &shell,
            ),
            controls: Vec::new(),
            texts: Vec::new(),
            overlay: ShellFrameOverlay::default(),
        }
    }

    pub fn finish(self, label: &'static str) -> InGameShellFrame {
        InGameShellFrame {
            art: self.art,
            controls: self.controls,
            texts: self.texts,
            label,
        }
    }

    pub fn screen(&self) -> RectPx {
        RectPx::new(0, 0, self.shell.width, self.shell.height)
    }

    /// This shell's type-2 button art for [`super::gui_paint::ButtonArt::Side`].
    pub fn side_buttons(&self) -> super::gui_paint::SideButtons {
        super::gui_paint::SideButtons {
            frames: self.atlas.in_game_shell.buttons,
            theme: self.theme,
            clip: self.screen(),
        }
    }

    /// The controls `ids` of `ui`'s top dialog, each with its subtree, in
    /// that order, painted by [`super::gui_paint`] in `style` and appended
    /// lane by lane: [`super::gui_paint::ButtonArt::Side`] art on `art`, the
    /// rest on `controls` and `texts`. A missing id paints nothing. The
    /// nodes must be current this frame
    /// ([`crate::app::input::dialog_page::InGameDialog::sync`]).
    pub fn nodes(
        &mut self,
        ime: &ImeState,
        bit_font: &BitFont,
        shell_art: &ShellArt,
        dialogs: &DialogController,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        strings: &Strings,
        ui: &DialogController,
        ids: &[u16],
        style: super::gui_paint::GuiStyle<'_>,
    ) {
        if let Some(root) = ui.top_id().and_then(|dialog| ui.root_in(dialog)) {
            self.nodes_in(
                ime,
                bit_font,
                shell_art,
                dialogs,
                rules,
                strings,
                ui.gui(),
                root,
                ids,
                style,
            );
        }
    }

    /// [`Self::nodes`] of the dialog rooted at `root` in `gui`, which may lie
    /// under another.
    pub fn nodes_in(
        &mut self,
        ime: &ImeState,
        bit_font: &BitFont,
        shell_art: &ShellArt,
        dialogs: &DialogController,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        strings: &Strings,
        gui: &vera20k_gui::Gui,
        root: vera20k_gui::NodeId,
        ids: &[u16],
        style: super::gui_paint::GuiStyle<'_>,
    ) {
        let atlas = shell_art.skirmish_chrome();
        // The controls and texts move in and back out: no new buffers.
        let (controls, texts) = (
            std::mem::take(&mut self.controls),
            std::mem::take(&mut self.texts),
        );
        let mut paint = HudPaint::from_lane(Material::Controls, controls, texts);
        let scale = crate::ui::shell::geom::RETAIL_SCALE;
        let style = super::gui_paint::GuiStyle {
            in_game_menu: true,
            status_strip: Some(self.shell.layout.closed_status_strip()),
            ..style
        };
        for node in ids
            .iter()
            .filter_map(|id| gui.find_id(root, i32::from(*id)))
        {
            super::gui_paint::paint_gui_into(
                &mut paint,
                ime,
                bit_font,
                shell_art,
                dialogs,
                rules,
                strings,
                atlas,
                gui,
                node,
                scale,
                &[],
                style,
            );
        }
        // The type-2 buttons' art under the rest, onto this shell's lanes.
        paint.drain_lane(Material::Side, &mut self.art);
        paint.drain_lane(Material::Popup, &mut self.overlay.controls);
        self.overlay.texts.append(&mut paint.popup_texts);
        self.controls = paint.take_lane(Material::Controls);
        self.texts = std::mem::take(&mut paint.texts);
    }
}

/// Paints `dialog`, whose nodes are current ([`InGameDialog::sync`]), over
/// the active-game shell (`0x00621E90` -> `0x0072F540`): the shell art, its
/// lower right-panel button (its spec's control `dialog.lower.0` on the
/// layout's lower rect, a [`super::gui_paint::ButtonArt::Side`] button
/// captioned `dialog.lower.1`) and title 0x694, what `extras` adds, then the
/// status line 0x695 with the help of the control under the pointer
/// ([`crate::app::input::dialog_page::help`]), each from its node. The
/// caller draws the frame ([`render_in_game_shell_frame`]).
pub fn paint_dialog(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    screen: &GameScreen,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    match_presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    dialog: &InGameDialog,
    extras: impl FnOnce(&mut InGamePaint<'_>, &DialogController),
) -> InGameShellFrame {
    use crate::ui::shell::in_game_shell::{FOOTER, TITLE};
    let ui = dialog
        .ui(match_presentation, menus)
        .expect("the open dialog's controls");
    let mut paint = InGamePaint::new(
        platform,
        renderer,
        shell_art,
        screen,
        shell_layout,
        sim_runtime,
        match_presentation,
        menus,
        rules,
        settings,
    );
    let (lower, (key, fallback)) = dialog.lower;
    let under = dialog.help_under_held.then(|| {
        in_game_shell_cursor(
            platform,
            renderer,
            screen,
            input,
            match_presentation,
            settings,
        )
    });
    let text_of = |id: i32| -> Option<String> {
        match u16::try_from(id).ok()? {
            TITLE => dialog
                .title
                .map(|(key, fallback)| strings.label(key, fallback)),
            FOOTER => crate::app::input::dialog_page::help(ui, under)
                .map(|key| strings.label(key, (dialog.help_fallback)(key))),
            _ => Some(strings.label(key, fallback)),
        }
    };
    let style = super::gui_paint::GuiStyle {
        buttons: super::gui_paint::ButtonArt::Side,
        side: Some(paint.side_buttons()),
        text_of: Some(&text_of),
        ..Default::default()
    };
    let (ime, bit_font) = (&platform.ime, &renderer.bit_font);
    paint.nodes(
        ime,
        bit_font,
        shell_art,
        dialogs,
        rules,
        strings,
        ui,
        &[lower, TITLE],
        style,
    );
    extras(&mut paint, ui);
    paint.nodes(
        ime,
        bit_font,
        shell_art,
        dialogs,
        rules,
        strings,
        ui,
        &[FOOTER],
        style,
    );
    paint.finish(dialog.label)
}

/// The whole canvas drawn over `rect`, scaled to its size, then clipped as
/// [`push_art`] clips; at the canvas size it is that blit.
fn push_art_scaled(
    out: &mut Vec<SpriteInstance>,
    entry: SidebarChromeEntry,
    rect: RectPx,
    clip: RectPx,
) {
    let x = rect.x.max(clip.x);
    let y = rect.y.max(clip.y);
    let right = (rect.x + rect.w).min(clip.x + clip.w);
    let bottom = (rect.y + rect.h).min(clip.y + clip.h);
    if right <= x || bottom <= y {
        return;
    }
    let sx = entry.uv_size[0] / rect.w as f32;
    let sy = entry.uv_size[1] / rect.h as f32;
    out.push(SpriteInstance {
        position: [x as f32, y as f32],
        size: [(right - x) as f32, (bottom - y) as f32],
        uv_origin: [
            entry.uv_origin[0] + (x - rect.x) as f32 * sx,
            entry.uv_origin[1] + (y - rect.y) as f32 * sy,
        ],
        uv_size: [(right - x) as f32 * sx, (bottom - y) as f32 * sy],
        tint: [1.0; 3],
        alpha: 1.0,
        depth: 0.0006,
        ..Default::default()
    });
}

/// VERA: the player's own picture for the sidebar's side, behind a match's
/// menus in a window wider than 4:3 ([`ShellLayout::wide`]), and
/// the battlefield it fills. None without one: the side's art shows.
fn wide_picture<'a>(
    renderer: &RendererState,
    shell_art: &'a ShellArt,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    match_presentation: &MatchPresentationState,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    shell: &InGameShellGeometry,
) -> Option<(&'a MovieBackdrop, RectPx)> {
    if !shell_layout.wide() || shell.width * 3 <= shell.height * 4 {
        return None;
    }
    let theme = crate::app::presentation::sidebar_render::current_sidebar_theme_parts(
        sim_runtime,
        match_presentation,
        rules,
    );
    let pictures = shell_art.in_game_pictures();
    let page = WidePage::in_game(theme);
    let picture = pictures.own(&renderer.gpu, &renderer.batch_renderer, page)?;
    Some((picture, shell.layout.with_battlefield_background().background))
}

/// VERA: the pictures of the match's menus ([`wide_picture`]), from the folder
/// `[VERA] WideMainMenu=` has as the match starts, with the local side's
/// read at once: the match's start decodes it, not its first Esc, which
/// builds the Skirmish shell's art again for the frame it opens in.
pub fn prepare_in_game_pictures(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    match_presentation: &MatchPresentationState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings_dir: Option<&std::path::Path>,
) {
    let folder = shell_layout
        .wide()
        .then(|| crate::render::movie_backdrop::picture_folder(settings_dir));
    let theme = crate::app::presentation::sidebar_render::current_sidebar_theme_parts(
        sim_runtime,
        match_presentation,
        rules,
    );
    shell_art.prepare_in_game_pictures(renderer, folder.flatten(), WidePage::in_game(theme));
}

/// The active-game shell's art; its background only where the compositor
/// does not draw the player's picture first ([`wide_picture`]).
pub fn background_instances(
    renderer: &RendererState,
    shell_art: &ShellArt,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    match_presentation: &MatchPresentationState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    atlas: &SidebarChromeAtlas,
    shell: &InGameShellGeometry,
) -> Vec<SpriteInstance> {
    let pictured = wide_picture(
        renderer,
        shell_art,
        shell_layout,
        sim_runtime,
        match_presentation,
        rules,
        shell,
    )
    .is_some();
    shell_art_instances(
        atlas,
        shell.layout,
        shell.width,
        shell.height,
        pictured,
        match_presentation.sidebar_layout_spec().six_tabs,
    )
}

fn select_middle_entry(
    stock_middle: Option<SidebarChromeEntry>,
    six_tabs_middle: Option<SidebarChromeEntry>,
    six_tabs: bool,
) -> Option<SidebarChromeEntry> {
    if six_tabs {
        six_tabs_middle.or(stock_middle)
    } else {
        stock_middle
    }
}

fn shell_art_instances(
    atlas: &SidebarChromeAtlas,
    layout: InGameShellLayout,
    width: i32,
    height: i32,
    pictured: bool,
    six_tabs: bool,
) -> Vec<SpriteInstance> {
    let mut out = Vec::new();
    let screen = RectPx::new(0, 0, width, height);
    let background = match width {
        640 => atlas.background_small,
        800 => atlas.background_medium,
        _ => atlas.background_large,
    };
    // Original 72F540 order; the background clear is performed by the render
    // pass. The background fills its layout rectangle (`shell_layout`).
    if let Some(entry) = background.filter(|_| !pictured) {
        push_art_scaled(&mut out, entry, layout.background, screen);
    }
    for (part, rect) in [
        (SidebarPart::Credits, layout.credits),
        (SidebarPart::Top, layout.top),
        (SidebarPart::Radar, layout.radar),
        (SidebarPart::Middle, layout.side1),
    ] {
        let stock = atlas.art(part, ArtKey::Art, 0);
        let entry = if part == SidebarPart::Middle {
            select_middle_entry(stock, atlas.six_tabs_middle(), six_tabs)
        } else {
            stock
        };
        if let Some(entry) = entry {
            push_art(&mut out, entry, rect, screen);
        }
    }
    if let Some(tile) = atlas.in_game_shell.panel_tile {
        for row in 0..layout.side2_count {
            push_art(
                &mut out,
                tile,
                layout.side2.translate(0, row * layout.side2.h),
                screen,
            );
        }
    }
    for (key, rect) in [
        (ArtKey::EndArt, layout.side3),
        (ArtKey::FootArt, layout.addon),
    ] {
        if let Some(entry) = atlas.art(SidebarPart::Cameos, key, 0) {
            push_art(&mut out, entry, rect, screen);
        }
    }
    // LSPACER reaches the closed left cap as the match's bar lays it out
    // (`spacer_pieces`).
    if let Some(entry) = atlas.command_bar.spacer {
        let strip = layout.closed_status_strip();
        let pieces = spacer_pieces(strip.w as u32, entry.pixel_size[0] as u32);
        for piece in pieces.into_iter().flatten() {
            let rect = RectPx::new(
                strip.x + piece.x as i32,
                strip.y,
                piece.w as i32,
                strip.h,
            );
            let columns = entry.columns(piece.source_x as f32, piece.source_w as f32);
            push_art_scaled(&mut out, columns, rect, layout.bottom_clip);
        }
    }
    // 621FCE passes false: closed LENDCAP frame2, without BTTNBKGD repeats.
    if let Some(entry) = atlas.command_bar.left_cap[2] {
        push_art(&mut out, entry, layout.closed_left_cap, screen);
    }
    if let Some(entry) = atlas.command_bar.right_cap {
        push_art(&mut out, entry, layout.right_cap, screen);
    }
    out
}

pub struct InGameShellFrame {
    pub art: Vec<SpriteInstance>,
    pub controls: Vec<SpriteInstance>,
    pub texts: Vec<crate::render::shell_text::ShellTextDraw>,
    pub label: &'static str,
}

/// One compositor for active-game shells: sidebar art, optional generic
/// controls, individually clipped text and the software cursor, in native order.
pub fn render_in_game_shell_frame(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    cursor_ctx: ShellCursorContext,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    frame: InGameShellFrame,
) -> anyhow::Result<()> {
    render_shell_frame(
        platform,
        renderer,
        shell_art,
        screen,
        None,
        shell_layout,
        sim_runtime,
        input,
        match_presentation,
        menus,
        rules,
        settings,
        encoder,
        destination,
        frame,
        ShellFrameArt::Sidebar,
        ShellFrameOverlay::default(),
        ShellFrameCursor::Visible(cursor_ctx),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShellFrameArt {
    Sidebar,
    Launcher,
    /// Original mode-2 overlays preserve the already composed backing.
    Retained,
    /// No compatible completed backing exists (for example, just after resize).
    Clear,
}

/// Static native progress dialogs suppress the pointer while their caller
/// blocks; ordinary interactive shell frames paint it last.
#[derive(Clone, Copy)]
pub enum ShellFrameCursor {
    Visible(ShellCursorContext),
    Hidden,
}

#[derive(Default)]
pub struct ShellFrameOverlay {
    /// A dialog background from the score art's atlas (`SCRBK` under
    /// BC6), drawn before the parent art.
    pub score_backdrop: Option<SpriteInstance>,
    /// On VERA's wide BC6, whose own picture shows instead of that
    /// background, around its place. Without one the background stays, and
    /// its blurred copy fills the window first.
    pub wide_score: Option<(WidePage, RectPx)>,
    /// Whose picture a VERA wide page shows, where, and where the blurred
    /// shell background goes without one, before the parent art.
    pub wide_background: Option<(WidePage, [RectPx; 2])>,
    /// Map thumbnail from the shared preview cache, below ordinary controls.
    pub preview: Option<SpriteInstance>,
    pub controls: Vec<SpriteInstance>,
    pub texts: Vec<crate::render::shell_text::ShellTextDraw>,
    /// VERA's enlarged map preview, over everything but the cursor.
    pub zoom: Option<super::preview::ZoomDraws>,
    /// The page's chrome goes through VERA's online client's smoothing
    /// ([`crate::render::batch::BatchRenderer::draw_chrome`]).
    pub smooth_art: bool,
}

/// Shared shell compositor. Only the parent art atlas differs between launcher
/// and active-game children; popups paint after all ordinary controls. The
/// launcher paints at the window's size. An active-game shell paints at
/// [`in_game_shell_size`] into the shell surface, which a second pass copies
/// over the window; both are window chrome pixels (`RendererState::
/// window_chrome_size`), the match frame's own while a zoom pass shows it in
/// the window, and the window's under a whole-map spectator frame, which is
/// larger than the window and only ever reaches the dashboard.
/// A zoomed match then scales the frame up. Texts laid out for the window
/// ([`crate::render::bit_font::BitFont::raster`], set by the caller through
/// `window_ui::shell_raster`) are drawn there after that, with the popups
/// and the cursor over them (`app::presentation::window_ui`).
pub fn render_shell_frame(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    screen_state: &GameScreen,
    campaign_score_art: Option<&CampaignScoreArt>,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    frame: InGameShellFrame,
    art: ShellFrameArt,
    overlay: ShellFrameOverlay,
    cursor_policy: ShellFrameCursor,
) -> anyhow::Result<()> {
    // The in-game shell paints at window chrome pixels: the window's own, or
    // the zoom pass's frame while it shows the match there. A whole-map
    // spectator frame is larger than the window, and the menu the player
    // clicks must fit the window, not the streamed picture.
    let (width, height) = (
        renderer.window_chrome_width(screen_state),
        renderer.window_chrome_height(screen_state),
    );
    let window_raster = Some(renderer.bit_font.raster())
        .filter(|raster| *raster != crate::render::bit_font::TextRaster::NATIVE);
    // VERA's HD art has more pixels than the menu's own: it goes straight to
    // the window's, with no surface to copy up. (With an Options zoom the
    // frame is not the window, and the surface stays.)
    let hd_raster = (matches!(art, ShellFrameArt::Sidebar)
        && crate::render::hd_switch::interface()
        && renderer.match_zoom_pass(screen_state).is_none())
    .then(|| renderer.bit_font.raster());
    let sidebar_frame = matches!(art, ShellFrameArt::Sidebar).then(|| {
        crate::app::presentation::sidebar_surface::sidebar_frame_in(
            platform,
            settings,
            renderer,
            screen_state,
            match_presentation.sidebar_layout_spec(),
            (width, height),
        )
    });
    let (shell_width, shell_height) =
        sidebar_frame.map_or((width, height), |frame| frame.layout_size());
    if let Some(frame) = sidebar_frame.filter(|_| hd_raster.is_none()) {
        // Frame-sized, so the shell and the cursor share the frame's camera:
        // the shell fills the top-left corner at its own size.
        let gpu = &renderer.gpu;
        let surface = renderer.in_game_shell_surface.get_or_insert_with(|| {
            ScaledSurface::new(
                gpu.device(),
                "In-Game Shell Surface",
                gpu.surface_format(),
                (width, height),
                Some(wgpu::TextureFormat::Depth32Float),
            )
        });
        surface.resize(gpu.device(), (width, height));
        surface.place(
            gpu.queue(),
            frame.layout_origin(),
            frame.scale(),
            frame.is_sharp(),
        );
    }
    // The cursor's sprite, before the art and the cursor's texture borrow
    // the match state.
    let cursor_raster = window_raster.map(|_| {
        crate::app::presentation::window_ui::dialog_raster(renderer, screen_state, input)
            .unwrap_or(crate::render::bit_font::TextRaster::NATIVE)
    });
    let cursor: Vec<_> = match cursor_policy {
        ShellFrameCursor::Visible(cursor_ctx) => shell_cursor_sprite(
            platform,
            renderer,
            screen_state,
            input,
            match_presentation,
            cursor_ctx,
            false,
            super::SHELL_CURSOR_DEPTH,
        )
        .map(|(_, instance)| cursor_raster.map_or(instance, |raster| raster.quad(instance)))
        .into_iter()
        .collect(),
        ShellFrameCursor::Hidden => Vec::new(),
    };
    let InGameShellFrame {
        art: mut instances,
        controls,
        texts,
        label,
    } = frame;
    let background_texture = match art {
        ShellFrameArt::Sidebar => {
            let atlas = crate::app::presentation::sidebar_render::current_sidebar_chrome_parts(
                sim_runtime,
                match_presentation,
                rules,
            )
            .expect("active side art");
            let hd = hd_raster.and_then(|_| atlas.retarget_to_hd_shell(&mut instances));
            Some(hd.unwrap_or(&atlas.texture))
        }
        ShellFrameArt::Launcher => {
            Some(&shell_art.skirmish_chrome().expect("launcher art").texture)
        }
        ShellFrameArt::Retained | ShellFrameArt::Clear => None,
    };
    let control_atlas = shell_art.skirmish_chrome();
    let batch = &renderer.batch_renderer;
    let gpu = &renderer.gpu;
    // The frame dispatcher records this instead of the battlefield, so this
    // shared camera upload cannot alter previously recorded world commands.
    batch.update_camera(
        gpu,
        width as f32,
        height as f32,
        0.0,
        0.0,
        1.0,
        crate::render::batch::DepthAxis::NONE,
    );
    let screen = RectPx::new(0, 0, width as i32, height as i32);
    let wide_score = overlay.wide_score.and_then(|(page, place)| {
        let pictures = &control_atlas?.wide_pictures;
        let depth = super::SHELL_PARENT_BACKGROUND_DEPTH;
        let picture = pictures.own(gpu, batch, page)?;
        Some((picture, picture.around_movie(screen, place, depth)))
    });
    let score_backdrop = overlay.score_backdrop.filter(|_| wide_score.is_none());
    let blurred_score = || {
        overlay.wide_score?;
        let background = campaign_score_art?.wide_background.as_ref()?;
        let quad = background.instance(screen, super::SHELL_PARENT_BACKGROUND_DEPTH);
        Some((background, vec![quad]))
    };
    let wide_score = wide_score.or_else(blurred_score).and_then(|(picture, quads)| {
        Some((picture, batch.create_instance_buffer(gpu, &quads)?))
    });
    let backdrop_buffer = score_backdrop
        .as_ref()
        .and_then(|instance| batch.create_instance_buffer(gpu, &[*instance]));
    let wide_background = overlay
        .wide_background
        .and_then(|(page, [beside_panel, screen])| {
            let atlas = control_atlas?;
            let picture = atlas.wide_pictures.get(gpu, batch, page);
            let blurred = atlas.wide_shell_background.as_ref();
            picture
                .map(|picture| (beside_panel, picture))
                .or(blurred.map(|background| (screen, background)))
        })
        .and_then(|(area, background)| {
            let instance = background.instance(area, super::SHELL_PARENT_BACKGROUND_DEPTH);
            Some((background, batch.create_instance_buffer(gpu, &[instance])?))
        });
    let in_game = (sidebar_frame.as_ref())
        .and_then(|_| {
            current_in_game_shell_layout(
                platform,
                renderer,
                screen_state,
                sim_runtime,
                match_presentation,
                menus,
                rules,
                settings,
            )
        })
        .and_then(|shell| {
            let (picture, area) = wide_picture(
                renderer,
                shell_art,
                shell_layout,
                sim_runtime,
                match_presentation,
                rules,
                &shell,
            )?;
            let mut quads = picture.framed(area, super::SHELL_PARENT_BACKGROUND_DEPTH);
            if let Some(raster) = hd_raster {
                quads.iter_mut().for_each(|quad| *quad = raster.quad(*quad));
            }
            Some((picture, batch.create_instance_buffer(gpu, &quads)?))
        });
    let wide_background = in_game.or(wide_score).or(wide_background);
    let placed = |instances: Vec<SpriteInstance>| -> Vec<SpriteInstance> {
        match hd_raster {
            Some(raster) => instances
                .into_iter()
                .map(|quad| raster.quad(quad))
                .collect(),
            None => instances,
        }
    };
    let background_buffer = batch.create_instance_buffer(gpu, &placed(instances));
    let control_buffer = batch.create_instance_buffer(gpu, &placed(controls));
    let preview_buffer = overlay
        .preview
        .and_then(|instance| batch.create_instance_buffer(gpu, &placed(vec![instance])));
    let text_buffers: Vec<_> = texts
        .iter()
        .map(|d| batch.create_instance_buffer(gpu, &d.instances))
        .collect();
    // The open list goes to the window over its texts, moved and grown
    // there as they are.
    let overlay_buffer = match window_raster {
        Some(raster) => {
            let controls: Vec<_> = overlay
                .controls
                .iter()
                .map(|quad| raster.quad(*quad))
                .collect();
            batch.create_instance_buffer(gpu, &controls)
        }
        None => batch.create_instance_buffer(gpu, &overlay.controls),
    };
    let overlay_text_buffers: Vec<_> = overlay
        .texts
        .iter()
        .map(|d| batch.create_instance_buffer(gpu, &d.instances))
        .collect();
    let zoom_buffers = overlay.zoom.as_ref().map(|zoom| zoom.buffers(renderer));
    let cursor_buffer = batch.create_instance_buffer(gpu, &cursor);
    let cursor_texture = match_presentation
        .shell_cursor()
        .and_then(|c| c.get(crate::app::types::CursorId::Default))
        .and_then(|s| s.frames.first())
        .map(|f| &f.texture);
    let source = renderer.shell_surface_presenter.source_render_view();
    let shell_surface = sidebar_frame
        .filter(|_| hd_raster.is_none())
        .and(renderer.in_game_shell_surface.as_ref());
    let (color, depth) = match shell_surface {
        Some(surface) => (surface.color_view(), surface.depth_view()),
        None => (&source, renderer.depth_target.surface_view()),
    };
    let color_load = match art {
        ShellFrameArt::Retained => wgpu::LoadOp::Load,
        _ => wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    };
    let mut pass = begin_shell_pass(encoder, label, color, depth, color_load, CLEAR_DEPTH);
    // Both targets are at least frame-sized (the presenter's is the
    // window's); the frame is their top-left corner.
    pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
    if let Some((background, (buffer, count))) = &wide_background {
        batch.draw_with_buffer_passthrough(
            &mut pass,
            background.batch_texture(),
            buffer,
            *count,
        );
    }
    if let (Some((buffer, count)), Some(art)) = (&backdrop_buffer, campaign_score_art) {
        batch.draw_with_buffer_passthrough(&mut pass, &art.texture, buffer, *count);
    }
    if let (Some((buffer, count)), Some(background_texture)) =
        (&background_buffer, background_texture)
    {
        batch.draw_chrome(
            &mut pass,
            background_texture,
            buffer,
            *count,
            overlay.smooth_art,
        );
    }
    if let (Some((buffer, count)), Some(preview)) = (&preview_buffer, shell_art.map_preview()) {
        batch.draw_with_buffer_passthrough(&mut pass, preview.texture(), buffer, *count);
    }
    if let (Some((buffer, count)), Some(control_atlas)) = (&control_buffer, control_atlas) {
        batch.draw_chrome(
            &mut pass,
            &control_atlas.texture,
            buffer,
            *count,
            overlay.smooth_art,
        );
    }
    if window_raster.is_none() {
        crate::render::shell_text::draw_clipped(
            &mut pass,
            batch,
            renderer.bit_font.atlas(),
            &texts,
            &text_buffers,
            (shell_width, shell_height),
        );
    }
    pass.set_scissor_rect(0, 0, shell_width, shell_height);
    if let (Some((buffer, count)), Some(atlas), None) =
        (&overlay_buffer, control_atlas, window_raster)
    {
        batch.draw_chrome(
            &mut pass,
            &atlas.texture,
            buffer,
            *count,
            overlay.smooth_art,
        );
    }
    if window_raster.is_none() {
        crate::render::shell_text::draw_clipped(
            &mut pass,
            batch,
            renderer.bit_font.atlas(),
            &overlay.texts,
            &overlay_text_buffers,
            (shell_width, shell_height),
        );
    }
    if let (Some(buffers), Some(atlas)) = (&zoom_buffers, control_atlas) {
        pass.set_scissor_rect(0, 0, shell_width, shell_height);
        super::preview::draw_zoom(&mut pass, renderer, shell_art.map_preview(), atlas, buffers);
    }
    drop(pass);
    if let Some(surface) = shell_surface {
        let mut pass = begin_shell_pass(
            encoder,
            label,
            &source,
            renderer.depth_target.surface_view(),
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            CLEAR_DEPTH,
        );
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        surface.draw(&mut pass, None, [0, 0, width, height]);
    }
    let presenter = &renderer.shell_surface_presenter;
    if matches!(art, ShellFrameArt::Sidebar | ShellFrameArt::Launcher) {
        presenter.stage_cursor_free_composition(
            &renderer.retail_screenshot_frame_cache,
            gpu.device(),
            encoder,
            (width, height),
        );
    }
    if let (Some((buffer, count)), Some(texture), None) =
        (&cursor_buffer, cursor_texture, window_raster)
    {
        let mut pass = begin_shell_pass(
            encoder,
            "Shell cursor after retained composition",
            &source,
            renderer.depth_target.surface_view(),
            wgpu::LoadOp::Load,
            wgpu::LoadOp::Load,
        );
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        batch.draw_with_buffer_passthrough(&mut pass, texture, buffer, *count);
    }
    match renderer.match_zoom_pass(screen_state) {
        Some(zoom) => {
            presenter.encode_present(encoder, zoom.color_texture());
            zoom.draw(encoder, &destination.create_view(&Default::default()));
        }
        None => presenter.encode_present(encoder, destination),
    }
    if let Some(raster) = window_raster {
        let view = destination.create_view(&Default::default());
        let mut pass = renderer.window_ui.begin_pass(renderer, encoder, &view);
        let atlas = renderer.bit_font.atlas();
        for (draw, buffer) in texts.iter().zip(&text_buffers) {
            if let Some((buffer, count)) = buffer {
                pass.draw(atlas, buffer, *count, draw.scissor);
            }
        }
        if let (Some((buffer, count)), Some(control_atlas)) = (&overlay_buffer, control_atlas) {
            let shell = crate::render::shell_text::ScissorRect::of(
                crate::render::shell_text::TextRect {
                    x: 0,
                    y: 0,
                    w: shell_width,
                    h: shell_height,
                },
                raster,
            );
            pass.draw(&control_atlas.texture, buffer, *count, shell);
        }
        for (draw, buffer) in overlay.texts.iter().zip(&overlay_text_buffers) {
            if let Some((buffer, count)) = buffer {
                pass.draw(atlas, buffer, *count, draw.scissor);
            }
        }
        if let (Some((buffer, count)), Some(texture)) = (&cursor_buffer, cursor_texture) {
            let frame = crate::app::presentation::window_ui::frame_rect(
                renderer,
                screen_state,
                input,
            );
            pass.draw_cursor(texture, buffer, *count, frame);
        }
        let draws = pass.end();
        renderer.window_ui.keep(draws);
    }
    Ok(())
}

const CLEAR_DEPTH: wgpu::LoadOp<f32> = wgpu::LoadOp::Clear(1.0);

/// A shell pass over `color` and `depth`, each cleared or kept as given.
fn begin_shell_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &'static str,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    color_load: wgpu::LoadOp<wgpu::Color>,
    depth_load: wgpu::LoadOp<f32>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: color_load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: depth_load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;

    /// At the 1121x741 frame the 856x736 background reaches the 953x709
    /// battlefield's far corner and still shows its whole canvas.
    #[test]
    fn scaled_background_samples_its_whole_canvas_over_the_battlefield() {
        let entry = SidebarChromeEntry {
            uv_origin: [0.25, 0.5],
            uv_size: [0.5, 0.25],
            pixel_size: [856.0, 736.0],
        };
        let mut out = Vec::new();
        let battlefield = RectPx::new(0, 0, 953, 709);
        push_art_scaled(&mut out, entry, battlefield, RectPx::new(0, 0, 1121, 741));
        let [sprite] = out.as_slice() else {
            panic!("one background sprite, got {}", out.len());
        };
        assert_eq!((sprite.position, sprite.size), ([0.0; 2], [953.0, 709.0]));
        assert_eq!(sprite.uv_origin, entry.uv_origin);
        for (uv, expected) in sprite.uv_size.into_iter().zip(entry.uv_size) {
            assert!((uv - expected).abs() < 1e-6, "{uv} != {expected}");
        }
    }

    #[test]
    fn in_game_shell_middle_follows_six_tab_mode_with_stock_fallback() {
        let stock = SidebarChromeEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [0.5, 0.25],
            pixel_size: [168.0, 69.0],
        };
        let six = SidebarChromeEntry {
            uv_origin: [0.5, 0.25],
            uv_size: [0.5, 0.25],
            pixel_size: [168.0, 69.0],
        };
        assert_eq!(
            select_middle_entry(Some(stock), Some(six), true)
                .unwrap()
                .uv_origin,
            six.uv_origin
        );
        assert_eq!(
            select_middle_entry(Some(stock), Some(six), false)
                .unwrap()
                .uv_origin,
            stock.uv_origin
        );
        assert_eq!(
            select_middle_entry(Some(stock), None, true)
                .unwrap()
                .uv_origin,
            stock.uv_origin
        );

        // 2x2 tab grids and negative Tabs+Buildings origins disable 6-tab mode
        // so pause/modal shells consistently fall back to stock `side1.shp`.
        let mut grid_2x2 = crate::ui::sidebar::SidebarChromeLayoutSpec::stock();
        grid_2x2.part_places[SidebarPart::Buildings as usize] = [0.0, 0.0];
        grid_2x2.part_places[SidebarPart::Defenses as usize] = [32.0, 0.0];
        grid_2x2.part_places[SidebarPart::Infantry as usize] = [0.0, 28.0];
        grid_2x2.part_places[SidebarPart::Vehicles as usize] = [32.0, 28.0];
        assert_eq!(
            select_middle_entry(Some(stock), Some(six), grid_2x2.has_horizontal_tabs())
                .unwrap()
                .uv_origin,
            stock.uv_origin
        );

        let mut neg_tabs = crate::ui::sidebar::SidebarChromeLayoutSpec::stock();
        neg_tabs.part_places[SidebarPart::Tabs as usize] = [-4.0, 39.0];
        neg_tabs.part_places[SidebarPart::Buildings as usize] = [0.0, 0.0];
        assert_eq!(
            select_middle_entry(Some(stock), Some(six), neg_tabs.has_horizontal_tabs())
                .unwrap()
                .uv_origin,
            stock.uv_origin
        );
    }
}
