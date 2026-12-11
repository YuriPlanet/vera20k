//! Paint Single Player's Load Saved Game `0xB7`. Outside a suspended game it
//! paints as a family page (`0x00621FB1..0x00621FFE`): the default parent
//! background (`0x0060D20B`, MNSCRNL), the right panel, heading `0x694`,
//! status line `0x695`, Load and Back, and the list `0x525`. The template has
//! no monitor and no movie static, and the prompt `0x40C` is hidden.

use anyhow::Result;

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::main_menu_shell_render as main_menu;
use crate::app::frontend::menu_page_render::{
    FamilyFrame, encode_family_page, family_art_ready, page_panel_state,
};
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_transition::ShellSlideKind;
use crate::app::frontend::skirmish_shell_render::gui_paint::ButtonArt;
use crate::app::frontend::skirmish_shell_render::{paint_saved_browser, push_saved_browser_box};
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::render::hud_paint::Material;
use crate::render::movie_backdrop::WidePage;
use crate::ui::shell::controller::DialogController;
use crate::ui::skirmish_shell::saved_seed_browser::BROWSER_DIALOG;
use vera20k_gui::shell::list::{ListMetrics, ShellListGeometry};

/// Paint `0xB7`. Returns `false` when the shell chrome is missing.
pub(crate) fn render_load_saved_game_page<R>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    dialogs: &DialogController,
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
) -> Result<bool> {
    if saved_games.browser().is_none()
        || !family_art_ready(renderer, shell_art, process_assets, settings)
    {
        return Ok(false);
    }
    let layout = crate::app::frontend::shell_layout::load_saved_game_layout(
        &renderer.gpu,
        saved_games,
        shell_layout,
    );
    if let Some(browser) = saved_games.browser() {
        let heading = strings.text(browser.game_title_label().0);
        frontend
            .chrome.page_title_mut()
            .set_text(&heading, crate::util::time::Instant::now());
    }
    let panel = page_panel_state(
        shell_art,
        frontend,
        strings,
        ShellSlideKind::LoadSavedGame,
        false,
        |_| crate::app::App::load_saved_game_status_key(saved_games.browser()),
        layout.page.status_help,
    );
    let leaving = panel.leaving;
    let Some(browser) = saved_games.browser() else {
        return Ok(false);
    };
    // The browser's own Load and Back are the column's buttons; a message
    // box drops their press, so they paint released under it.
    let title = browser.game_title_label().0;
    let mut frame = FamilyFrame::new("Load Saved Game Shell", &layout.page, panel, title);
    let ui = &browser.ui;
    frame.buttons = ui.root_in(BROWSER_DIALOG).map(|root| (ui.gui(), root));
    frame.backdrop = !layout.page.is_wide();
    frame.wide = main_menu::wide_still_draws(
        renderer,
        shell_art,
        None,
        &layout.page,
        WidePage::LoadGame,
    );
    if !leaving && layout.page.is_wide() {
        let backing = main_menu::wide_list_backing(shell_art, layout.list_window);
        frame.under.extend(backing);
    } else if !leaving {
        let geometry = ShellListGeometry::new(
            layout.browser.list,
            browser.entries.len(),
            browser.top(),
            ListMetrics::scaled(layout.browser.scale),
        );
        frame
            .list_boxes
            .push((layout.list_window, geometry.scrollbar));
    }
    // The list and its rows, blank while the teardown slide runs, then the box.
    let mut over = paint_saved_browser(
        &platform.ime,
        &renderer.bit_font,
        shell_art,
        dialogs,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        strings,
        shell_art.skirmish_chrome(),
        &layout.browser,
        browser,
        ButtonArt::Host,
        !leaving,
    );
    let atlas = shell_art.skirmish_chrome();
    over.draw(Material::Controls, |sprites, texts| {
        push_saved_browser_box(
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
            atlas,
            &layout.browser,
            browser,
            None,
            sprites,
            texts,
        )
    });
    frame.over = over;
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    let cursor_ctx = crate::app::frontend::shell_cursor::cursor_context(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        shell_layout,
        match_state,
        rules,
        settings,
        saved_games,
    );
    encode_family_page(
        platform,
        renderer,
        shell_art,
        &mut frontend.chrome,
        dialogs,
        &mut match_state.input,
        &match_state.match_presentation,
        cursor_ctx,
        rules,
        strings,
        encoder,
        destination,
        frame,
    );
    Ok(true)
}
