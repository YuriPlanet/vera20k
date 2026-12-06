//! Active-scenario shell composition: 621E90 -> 72F540, geometry 72FC60.
//! A complete RGB565 surface over the match frame: gamemd lays it out at the
//! game resolution, so a zoomed match zooms it with the battlefield. Here the
//! game resolution is the frame in sidebar pixels ([`in_game_shell_size`]),
//! so at a larger Sidebar size (Options) the shell grows with the sidebar and
//! its column covers the battle's.

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::dialog_page::InGameDialog;
use crate::app::input::ime::ImeState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::movie_backdrop::{MovieBackdrop, WidePage};
use crate::render::scaled_copy::ScaledSurface;
use crate::render::sidebar_chrome::{SidebarChromeAtlas, SidebarChromeEntry};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::in_game_shell::{InGameShellLayout, InGameShellSizes};
use crate::ui::sidebar::command_bar::spacer_pieces;
use crate::ui::sidebar::{ArtKey, SidebarPart};

pub(super) fn shell_layout(
    atlas: &SidebarChromeAtlas,
    width: i32,
    height: i32,
    center_background: bool,
) -> Option<InGameShellLayout> {
    let size = |entry: SidebarChromeEntry| entry.pixel_size.map(|v| v as i32);
    let layout = InGameShellLayout::new(
        width,
        height,
        InGameShellSizes {
            background_small: size(atlas.background_small?),
            background_medium: size(atlas.background_medium?),
            background_large: size(atlas.background_large?),
            credits: size(atlas.art(SidebarPart::Credits, ArtKey::Art, 0)?),
            top: size(atlas.art(SidebarPart::Top, ArtKey::Art, 0)?),
            radar: size(atlas.art(SidebarPart::Radar, ArtKey::Art, 0)?),
            side1: size(atlas.art(SidebarPart::Middle, ArtKey::Art, 0)?),
            side2: size(atlas.art(SidebarPart::Cameos, ArtKey::RowArt, 0)?),
            side3: size(atlas.art(SidebarPart::Cameos, ArtKey::EndArt, 0)?),
            addon: size(atlas.art(SidebarPart::Cameos, ArtKey::FootArt, 0)?),
            bottom_spacer: size(atlas.command_bar.spacer?),
            left_cap: size(atlas.command_bar.left_cap[2]?),
            button_background: size(atlas.command_bar.background?),
            right_cap: size(atlas.command_bar.right_cap?),
        },
    )?;
    // Phobos `[Sidebar] CenterPauseMenuBackground`; the hook rewrites the same
    // rectangle every active-game modal paints first. Without the switch the
    // art is stretched over the battlefield, VERA's frames being any size.
    Some(if center_background {
        layout.with_centered_background(width, height)
    } else {
        layout.with_battlefield_background()
    })
}

/// The pixels every active-game shell lays out, paints and hit-tests in: the
/// match frame in sidebar pixels (`SidebarFrame::layout_size`), the frame
/// itself at Normal.
pub(crate) fn in_game_shell_size(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> (i32, i32) {
    let (width, height) = crate::app::state::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        &presentation.sidebar_layout_spec,
    )
    .layout_size();
    (width as i32, height as i32)
}

/// The pointer in [`in_game_shell_size`]'s pixels: the shell pixel shown at
/// the frame pixel under it.
pub(crate) fn in_game_shell_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> (i32, i32) {
    let (x, y) = match_state.input.cursor_position();
    crate::app::state::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        &match_state.match_presentation.sidebar_layout_spec,
    )
    .pixel_to_layout(x.round() as i32, y.round() as i32)
}

/// An active-game shell's pixel space and its native layout there.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InGameShellGeometry {
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) layout: InGameShellLayout,
    /// The shell button art's canvas.
    pub(crate) button_size: [i32; 2],
}

impl InGameShellGeometry {
    /// A dialog's `layout` on this shell, from its pixel size, native layout
    /// and button canvas.
    pub(crate) fn place<L>(
        self,
        layout: impl FnOnce(i32, i32, InGameShellLayout, [i32; 2]) -> L,
    ) -> L {
        layout(self.width, self.height, self.layout, self.button_size)
    }
}

/// Shared active-game art gate for the implemented full-screen modals.
pub(crate) fn native_in_game_shell_active(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
) -> bool {
    frontend.screen == crate::app::GameScreen::InGame
        && matches!(
            match_state.match_presentation.in_game_menu,
            crate::ui::pause_menu::InGameMenuState::Menu
                | crate::ui::pause_menu::InGameMenuState::AbortConfirm
                | crate::ui::pause_menu::InGameMenuState::Sound
                | crate::ui::pause_menu::InGameMenuState::Keyboard
                | crate::ui::pause_menu::InGameMenuState::SavedGame(_)
                | crate::ui::pause_menu::InGameMenuState::Diplomacy
                | crate::ui::pause_menu::InGameMenuState::MissionBriefing
        )
        && (matches!(
            match_state.match_presentation.in_game_menu,
            crate::ui::pause_menu::InGameMenuState::Menu
                | crate::ui::pause_menu::InGameMenuState::AbortConfirm
        ) || shell_art.skirmish_chrome().is_some())
        && crate::app::presentation::sidebar_render::current_sidebar_chrome(match_state, rules)
            .is_some_and(|atlas| atlas.in_game_shell.panel_tile.is_some())
        && current_in_game_shell_layout(platform, renderer, frontend, match_state, rules, settings)
            .is_some()
}

pub(crate) fn current_in_game_shell_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<InGameShellGeometry> {
    let atlas =
        crate::app::presentation::sidebar_render::current_sidebar_chrome(match_state, rules)?;
    let (width, height) = in_game_shell_size(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        settings,
    );
    // The Phobos switch is absent from builds without the capability, so those
    // keep the native top-left placement.
    #[cfg(feature = "phobos")]
    let center_background = match_state.match_presentation.center_pause_menu_background;
    #[cfg(not(feature = "phobos"))]
    let center_background = false;
    Some(InGameShellGeometry {
        width,
        height,
        layout: shell_layout(atlas, width, height, center_background)?,
        button_size: atlas.in_game_shell.buttons[0]?
            .pixel_size
            .map(|value| value as i32),
    })
}

/// Native blit at canvas size, with an optional source-preserving clip. Only
/// the background and LSPACER are stretched ([`push_art_scaled`]).
pub(super) fn push_art(
    out: &mut Vec<SpriteInstance>,
    entry: SidebarChromeEntry,
    rect: RectPx,
    clip: RectPx,
) {
    let [w, h] = entry.pixel_size.map(|v| v as i32);
    push_art_scaled(out, entry, RectPx::new(rect.x, rect.y, w, h), clip);
}

/// What an in-game shell dialog draws over the shell art, in order.
pub(super) struct InGamePaint<'a> {
    pub(super) atlas: &'a SidebarChromeAtlas,
    pub(super) shell: InGameShellGeometry,
    /// The side whose colours the buttons' captions take.
    pub(super) theme: crate::ui::sidebar::SidebarTheme,
    pub(super) art: Vec<SpriteInstance>,
    pub(super) controls: Vec<SpriteInstance>,
    pub(super) texts: Vec<crate::render::shell_text::ShellTextDraw>,
}

impl<'a> InGamePaint<'a> {
    /// The active-game shell's art, nothing over it yet.
    pub(super) fn new(
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &'a FrontendState,
        shell_layout: &ShellLayout,
        match_state: &'a MatchState,
        rules: Option<&'a crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> Self {
        let shell = current_in_game_shell_layout(
            platform,
            renderer,
            frontend,
            match_state,
            rules,
            settings,
        )
        .expect("active-game shell geometry");
        let atlas =
            crate::app::presentation::sidebar_render::current_sidebar_chrome(match_state, rules)
                .expect("active-game shell art");
        InGamePaint {
            atlas,
            shell,
            theme: crate::app::presentation::sidebar_render::current_sidebar_theme(
                match_state,
                rules,
            ),
            art: background_instances(
                renderer,
                shell_art,
                shell_layout,
                match_state,
                rules,
                atlas,
                &shell,
            ),
            controls: Vec::new(),
            texts: Vec::new(),
        }
    }

    pub(super) fn finish(self, label: &'static str) -> InGameShellFrame {
        InGameShellFrame {
            art: self.art,
            controls: self.controls,
            texts: self.texts,
            label,
        }
    }

    pub(super) fn screen(&self) -> RectPx {
        RectPx::new(0, 0, self.shell.width, self.shell.height)
    }

    /// This shell's type-2 button art for [`super::gui_paint::ButtonArt::Side`].
    pub(super) fn side_buttons(&self) -> super::gui_paint::SideButtons {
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
    pub(super) fn nodes(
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
    pub(super) fn nodes_in(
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
pub(super) fn paint_dialog(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    dialog: &InGameDialog,
    extras: impl FnOnce(&mut InGamePaint<'_>, &DialogController),
) -> InGameShellFrame {
    use crate::ui::shell::in_game_shell::{FOOTER, TITLE};
    let ui = (dialog.ui)(&match_state.match_presentation).expect("the open dialog's controls");
    let mut paint = InGamePaint::new(
        platform,
        renderer,
        shell_art,
        frontend,
        shell_layout,
        match_state,
        rules,
        settings,
    );
    let (lower, (key, fallback)) = dialog.lower;
    let under = dialog
        .help_under_held
        .then(|| in_game_shell_cursor(platform, renderer, &frontend.screen, match_state, settings));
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
    match_state: &MatchState,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    shell: &InGameShellGeometry,
) -> Option<(&'a MovieBackdrop, RectPx)> {
    if !shell_layout.wide() || shell.width * 3 <= shell.height * 4 {
        return None;
    }
    let theme = crate::app::presentation::sidebar_render::current_sidebar_theme(match_state, rules);
    let pictures = shell_art.in_game_pictures();
    let page = WidePage::in_game(theme);
    let picture = pictures.own(&renderer.gpu, &renderer.batch_renderer, page)?;
    Some((picture, shell.layout.with_battlefield_background().background))
}

/// VERA: the pictures of the match's menus ([`wide_picture`]), from the folder
/// `[VERA] WideMainMenu=` has as the match starts, with the local side's
/// read at once: the match's start decodes it, not its first Esc, which
/// builds the Skirmish shell's art again for the frame it opens in.
pub(crate) fn prepare_in_game_pictures(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings_dir: Option<&std::path::Path>,
) {
    let folder = shell_layout
        .wide()
        .then(|| crate::render::movie_backdrop::picture_folder(settings_dir));
    let theme = crate::app::presentation::sidebar_render::current_sidebar_theme(match_state, rules);
    shell_art.prepare_in_game_pictures(renderer, folder.flatten(), WidePage::in_game(theme));
}

/// The active-game shell's art; its background only where the compositor
/// does not draw the player's picture first ([`wide_picture`]).
pub(super) fn background_instances(
    renderer: &RendererState,
    shell_art: &ShellArt,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    atlas: &SidebarChromeAtlas,
    shell: &InGameShellGeometry,
) -> Vec<SpriteInstance> {
    let pictured =
        wide_picture(renderer, shell_art, shell_layout, match_state, rules, shell).is_some();
    shell_art_instances(atlas, shell.layout, shell.width, shell.height, pictured)
}

fn shell_art_instances(
    atlas: &SidebarChromeAtlas,
    layout: InGameShellLayout,
    width: i32,
    height: i32,
    pictured: bool,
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
        if let Some(entry) = atlas.art(part, ArtKey::Art, 0) {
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

pub(super) struct InGameShellFrame {
    pub art: Vec<SpriteInstance>,
    pub controls: Vec<SpriteInstance>,
    pub texts: Vec<crate::render::shell_text::ShellTextDraw>,
    pub label: &'static str,
}

/// One compositor for active-game shells: sidebar art, optional generic
/// controls, individually clipped text and the software cursor, in native order.
pub(super) fn render_in_game_shell_frame<R>(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    frame: InGameShellFrame,
) -> anyhow::Result<()> {
    render_shell_frame(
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
        encoder,
        destination,
        frame,
        ShellFrameArt::Sidebar,
        ShellFrameOverlay::default(),
        ShellFrameCursor::Visible,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShellFrameArt {
    Sidebar,
    Launcher,
    /// Original mode-2 overlays preserve the already composed backing.
    Retained,
    /// No compatible completed backing exists (for example, just after resize).
    Clear,
}

/// Static native progress dialogs suppress the pointer while their caller
/// blocks; ordinary interactive shell frames paint it last.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShellFrameCursor {
    Visible,
    Hidden,
}

#[derive(Default)]
pub(super) struct ShellFrameOverlay {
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
/// over the match frame at the Sidebar size, as the sidebar's surface is;
/// the cursor goes on top at the frame's own size, as over the battlefield.
/// A zoomed match then scales the frame up. Texts laid out for the window
/// ([`crate::render::bit_font::BitFont::raster`], set by the caller through
/// `window_ui::shell_raster`) are drawn there after that, with the popups
/// and the cursor over them (`app::presentation::window_ui`).
pub(super) fn render_shell_frame<R>(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    frame: InGameShellFrame,
    art: ShellFrameArt,
    overlay: ShellFrameOverlay,
    cursor_policy: ShellFrameCursor,
) -> anyhow::Result<()> {
    let window_raster = Some(renderer.bit_font.raster())
        .filter(|raster| *raster != crate::render::bit_font::TextRaster::NATIVE);
    let sidebar_frame = matches!(art, ShellFrameArt::Sidebar).then(|| {
        crate::app::state::sidebar_frame(
            platform,
            settings,
            renderer,
            &frontend.screen,
            &match_state.match_presentation.sidebar_layout_spec,
        )
    });
    // A sidebar-art frame paints the in-game shell surface at the frame's own
    // pixels (the presenter then puts it over the match); the other art paints
    // the window-sized shell source, so its pass is in window pixels. A
    // whole-map spectator frame is larger than the window, and only the
    // sidebar surface follows it.
    let (width, height) = if sidebar_frame.is_some() {
        (
            renderer.render_width(&frontend.screen),
            renderer.render_height(&frontend.screen),
        )
    } else {
        (
            renderer.window_chrome_width(&frontend.screen),
            renderer.window_chrome_height(&frontend.screen),
        )
    };
    let (shell_width, shell_height) =
        sidebar_frame.map_or((width, height), |frame| frame.layout_size());
    if let Some(frame) = sidebar_frame {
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
        crate::app::presentation::window_ui::dialog_raster(
            renderer,
            &frontend.screen,
            &match_state.input,
        )
        .unwrap_or(crate::render::bit_font::TextRaster::NATIVE)
    });
    let cursor: Vec<_> = match cursor_policy {
        ShellFrameCursor::Visible => crate::app::frontend::shell_pass::software_cursor(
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
            super::SHELL_CURSOR_DEPTH,
        )
        .map(|(_, instance)| cursor_raster.map_or(instance, |raster| raster.quad(instance)))
        .into_iter()
        .collect(),
        ShellFrameCursor::Hidden => Vec::new(),
    };
    let background_texture = match art {
        ShellFrameArt::Sidebar => Some(
            &crate::app::presentation::sidebar_render::current_sidebar_chrome(
                match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                ),
            )
            .expect("active side art")
            .texture,
        ),
        ShellFrameArt::Launcher => {
            Some(&shell_art.skirmish_chrome().expect("launcher art").texture)
        }
        ShellFrameArt::Retained | ShellFrameArt::Clear => None,
    };
    let control_atlas = shell_art.skirmish_chrome();
    let InGameShellFrame {
        art: instances,
        controls,
        texts,
        label,
    } = frame;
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
        let background = frontend
            .campaign_score_art
            .as_ref()?
            .wide_background
            .as_ref()?;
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
                frontend,
                match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                ),
                settings,
            )
        })
        .and_then(|shell| {
            let (picture, area) = wide_picture(
                renderer,
                shell_art,
                shell_layout,
                match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                ),
                &shell,
            )?;
            let quads = picture.framed(area, super::SHELL_PARENT_BACKGROUND_DEPTH);
            Some((picture, batch.create_instance_buffer(gpu, &quads)?))
        });
    let wide_background = in_game.or(wide_score).or(wide_background);
    let background_buffer = batch.create_instance_buffer(gpu, &instances);
    let control_buffer = batch.create_instance_buffer(gpu, &controls);
    let preview_buffer = overlay
        .preview
        .as_ref()
        .and_then(|instance| batch.create_instance_buffer(gpu, &[*instance]));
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
    let cursor_texture = match_state
        .match_presentation
        .shell_cursor()
        .and_then(|c| c.get(crate::app::types::CursorId::Default))
        .and_then(|s| s.frames.first())
        .map(|f| &f.texture);
    let source = renderer.shell_surface_presenter.source_render_view();
    let shell_surface = sidebar_frame.and(renderer.in_game_shell_surface.as_ref());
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
    if let (Some((buffer, count)), Some(art)) =
        (&backdrop_buffer, frontend.campaign_score_art.as_ref())
    {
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
    // The shell surface is frame-sized (`width`, `height`); this pass draws it
    // into the window-sized shell source, which the presenter then puts over
    // the match. Its viewport and scissor are the source's pixels, so a
    // whole-map spectator frame, larger than the window, is clipped to it
    // rather than overhanging.
    let (window_width, window_height) = (
        renderer.window_chrome_width(&frontend.screen),
        renderer.window_chrome_height(&frontend.screen),
    );
    if let Some(surface) = shell_surface {
        let mut pass = begin_shell_pass(
            encoder,
            label,
            &source,
            renderer.depth_target.surface_view(),
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            CLEAR_DEPTH,
        );
        pass.set_viewport(0.0, 0.0, window_width as f32, window_height as f32, 0.0, 1.0);
        surface.draw(&mut pass, None, [0, 0, window_width, window_height]);
    }
    let presenter = &renderer.shell_surface_presenter;
    if matches!(art, ShellFrameArt::Sidebar | ShellFrameArt::Launcher) {
        presenter.stage_cursor_free_composition(
            &renderer.retail_screenshot_frame_cache,
            gpu.device(),
            encoder,
            (window_width, window_height),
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
        pass.set_viewport(0.0, 0.0, window_width as f32, window_height as f32, 0.0, 1.0);
        batch.draw_with_buffer_passthrough(&mut pass, texture, buffer, *count);
    }
    match renderer.match_zoom_pass(&frontend.screen) {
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
                &frontend.screen,
                &match_state.input,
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

#[cfg(all(test, tests_app_frontend))]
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
}
