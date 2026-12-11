//! Render glue for the Movies & Credits children: movie list `0x129`, the
//! full-screen Play_Movie presentation and the Show_Credits roll.

use anyhow::Result;

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::main_menu_shell_render as main_menu;
use crate::app::frontend::menu_page_render::{
    FamilyFrame, encode_family_page, family_art_ready, page_panel_state, page_tree,
};
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_pass::{ShellComposition, TexturedDraw, encode_shell_pass};
use crate::app::frontend::shell_transition::ShellSlideKind;
use crate::app::frontend::skirmish_shell_render::gui_paint::{
    GuiStyle, paint_gui_ids_into, paint_gui_styled_into,
};
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::render::movie_backdrop::WidePage;
use crate::render::shell_surface_present::SurfaceEffects;
use crate::render::shell_text::ShellTextDraw;
use crate::ui::movies_credits_shell::{
    FAMILY_LIST_ID, MOVIE_LIST_DIALOG, MOVIE_LIST_PAGE, MOVIE_LIST_PROMPT, MOVIE_LIST_TOOLTIP_KEY,
    find_family_list, movie_list_nodes,
};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::menu_page;
use vera20k_gui::ListView;
use vera20k_gui::shell::list::ShellListGeometry;

/// The family page `dialog`'s list as its `List` node shows it, with its
/// geometry on the node's window.
pub(crate) fn family_list_view(
    shell_controller: &DialogController,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
) -> Option<(ShellListGeometry, ListView)> {
    let gui = shell_controller.gui();
    let node = find_family_list(shell_controller, dialog)?;
    Some((gui.list_geometry(node)?, gui.list_view(node)?))
}

/// Whether the pointer is over the family page `dialog`'s list, its status
/// help's hover target. The page is the top dialog.
pub(crate) fn family_list_hovered(
    shell_controller: &DialogController,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
) -> bool {
    let controller = shell_controller;
    controller.top_id() == Some(dialog)
        && find_family_list(controller, dialog)
            .is_some_and(|node| controller.gui().hovered() == Some(node))
}

/// Hover help of dialog `0x129` for its status line `0x695`.
fn movie_list_status_key(shell_controller: &DialogController) -> Option<&'static str> {
    let controller = shell_controller;
    if controller.top_id() != Some(MOVIE_LIST_PAGE.dialog) {
        return None;
    }
    if family_list_hovered(shell_controller, MOVIE_LIST_DIALOG) {
        return Some(MOVIE_LIST_TOOLTIP_KEY);
    }
    MOVIE_LIST_PAGE
        .button(menu_page::hovered_id(controller, MOVIE_LIST_PAGE.dialog)?)
        .map(|button| button.tooltip_key)
}

/// The movie and replay pickers share a list and a playback button.
pub(crate) fn render_playback_list<R>(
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
) -> Result<bool> {
    if !family_art_ready(renderer, shell_art, process_assets, settings) {
        return Ok(false);
    }
    use crate::app::frontend::shell_layout;
    use crate::ui::movies_credits_shell::family_list_selected;
    use crate::ui::replays_shell;
    let replays = frontend.chrome.shell_route() == crate::app::shell_route::ShellRoute::Replays;
    let (spec, layout, kind, nodes) = if replays {
        (
            &replays_shell::PAGE,
            shell_layout::replays_layout(&renderer.gpu, shell_layout.wide()),
            ShellSlideKind::Replays,
            replays_shell::nodes as fn() -> _,
        )
    } else {
        (
            &MOVIE_LIST_PAGE,
            shell_layout::movie_list_layout(&renderer.gpu, settings.wide_main_menu()),
            ShellSlideKind::MovieList,
            movie_list_nodes as fn() -> _,
        )
    };
    let (page, dialog) = (&layout.page, spec.dialog);
    let enabled = [(
        replays_shell::WATCH,
        family_list_selected(dialogs, dialog).is_some(),
    )];
    let rect_of = |id| layout.rect_of(id);
    let tree = page_tree(
        dialogs,
        dialog,
        nodes,
        rect_of,
        if replays { &enabled } else { &[] },
    );
    let status = |_: &FrontendState| {
        if replays {
            spec.button(menu_page::hovered_id(dialogs, dialog)?)
                .map(|button| button.tooltip_key.to_owned())
        } else {
            movie_list_status_key(dialogs).map(str::to_owned)
        }
    };
    let panel = page_panel_state(
        shell_art,
        frontend,
        strings,
        kind,
        true,
        status,
        page.status_help,
    );
    // The teardown slide covers every child with the dialog's own repaint
    // (`0x00622C4F`), and nothing repaints them before the dialog is gone:
    // the list box and the prompt stay blank.
    let leaving = panel.leaving;
    let title = spec.title_key;
    let mut frame =
        FamilyFrame::new("Playback List Shell", page, panel, title).on(dialogs, dialog, &tree);
    frame.backdrop = !page.is_wide();
    frame.wide =
        main_menu::wide_still_draws(renderer, shell_art, None, page, WidePage::MovieList);
    if !leaving {
        // The list over its widget, its rows the movies' captions: only the
        // rows it shows are named.
        let controller = &*dialogs;
        let gui = controller.gui();
        let mut bar = None;
        if let Some(node) = find_family_list(controller, dialog)
            && let Some(geometry) = gui.list_geometry(node)
        {
            bar = geometry.scrollbar;
            let top = gui.list_view(node).map_or(0, |view| view.top);
            let shown = top..top + geometry.visible_rows;
            let rows_of = |id: i32| {
                (id == FAMILY_LIST_ID).then(|| {
                    if replays {
                        frontend
                            .replays
                            .entries()
                            .iter()
                            .enumerate()
                            .map(|(row, replay)| {
                                (
                                    shown
                                        .contains(&row)
                                        .then(|| replay.label(strings))
                                        .unwrap_or_default(),
                                    u32::MAX,
                                )
                            })
                            .collect()
                    } else {
                        movies
                            .list()
                            .into_iter()
                            .flatten()
                            .enumerate()
                            .map(|(row, movie)| {
                                (
                                    shown
                                        .contains(&row)
                                        .then(|| strings.text(movie.label_key))
                                        .unwrap_or_default(),
                                    u32::MAX,
                                )
                            })
                            .collect()
                    }
                })
            };
            let style = GuiStyle {
                rows_of: Some(&rows_of),
                ..Default::default()
            };
            let over = &mut frame.over;
            paint_gui_styled_into(
                over,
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
                node,
                page.scale,
                &[],
                style,
            );
        }
        if page.is_wide() {
            let backing = main_menu::wide_list_backing(shell_art, layout.list);
            frame.under.extend(backing);
        } else {
            frame.list_boxes.push((layout.list, bar));
        }
        if let Some((gui, root)) = frame.buttons
            && (!replays || frontend.replays.entries().is_empty())
        {
            let prompt = [MOVIE_LIST_PROMPT];
            let style = GuiStyle::default();
            let over = &mut frame.over;
            paint_gui_ids_into(
                over,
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
                prompt,
                page.scale,
                style,
            );
        }
    }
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

/// A cleared black frame: Play_Movie's closing clear (`arg1 == 1`) and the
/// end of Show_Credits, shown for the frame on which the presentation ends.
pub(crate) fn render_fullscreen_black(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    encode_shell_pass(
        renderer,
        encoder,
        destination,
        "Shell black",
        ShellComposition::default(),
    );
}

/// Paint the active full-screen movie on black, without a cursor.
pub(crate) fn render_fullscreen_movie<R>(
    renderer: &RendererState,
    movie_player: &MoviePlayer<R>,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<()> {
    let Some(movie) = movie_player.movie() else {
        return Ok(());
    };
    let instance = movie.instance(
        renderer.gpu.config().width as i32,
        renderer.gpu.config().height as i32,
    );
    let draws = [TexturedDraw {
        texture: movie.surface().batch_texture(),
        instances: vec![instance],
    }];
    let subtitle: Vec<_> = movie.subtitle_text(
        &renderer.bit_font,
        renderer.gpu.config().width as i32,
        renderer.gpu.config().height as i32,
    );
    encode_shell_pass(
        renderer,
        encoder,
        destination,
        "Play_Movie",
        ShellComposition {
            draws: &draws,
            text: &subtitle,
            ..ShellComposition::default()
        },
    );
    Ok(())
}

/// Paint the credits roll on black with the 16-bit band fade, no cursor.
pub(crate) fn render_credits_roll(
    window_active: bool,
    renderer: &RendererState,
    movies: &mut MoviesPage,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<()> {
    let screen_w = renderer.gpu.config().width;
    let screen_h = renderer.gpu.config().height;
    let viewport = super::credits_roll::CreditsViewport::new(screen_w, screen_h);
    let Some(glyphs) = movies.credits_text(&renderer.bit_font, viewport, window_active) else {
        return Ok(());
    };
    // Glyphs are clipped to the 520 px box (0x006211D0 sets the clip rect).
    let text = [ShellTextDraw {
        instances: glyphs.to_vec(),
        scissor: viewport.scissor,
    }];
    encode_shell_pass(
        renderer,
        encoder,
        destination,
        "Show_Credits",
        ShellComposition {
            text: &text,
            effects: Some(SurfaceEffects {
                fade_rows: viewport.fade_rows,
            }),
            ..ShellComposition::default()
        },
    );
    Ok(())
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use crate::ui::main_menu_shell::RectPx;
    use vera20k_gui::shell::list::{ListMetrics, list_box_geometry};

    #[test]
    fn list_rows_match_the_native_capture() {
        let list = RectPx::new(120, 128, 399, 304);
        // Selection fill measured at x 121..=518, y 129..=147.
        let state = crate::ui::movies_credits_shell::MovieCatalog::YurisRevenge
            .entries(crate::ui::movies_credits_shell::MovieProgress::default());
        let geometry = |rows, top| list_box_geometry(list, rows, top, ListMetrics::RETAIL);
        let short = geometry(state.len(), 0);
        assert_eq!(short.row(0), RectPx::new(121, 129, 398, 19));
        assert_eq!(short.visible_rows, 15);
        assert!(short.scrollbar.is_none());
        // Retail list with all 17 movies (`list17-*.png`): bar columns
        // 499..=518, thumb rows 151..=352 at top 0 and 208..=409 at top 2.
        let rows = crate::ui::movies_credits_shell::MovieCatalog::YurisRevenge.entries(
            crate::ui::movies_credits_shell::MovieProgress {
                soviet: 7,
                allied: 7,
            },
        );
        assert_eq!(rows.len(), 17);
        let full = geometry(rows.len(), 0);
        assert_eq!(full.scrollbar, Some(RectPx::new(499, 128, 20, 305)));
        assert_eq!(full.thumb, Some(RectPx::new(500, 151, 18, 202)));
        assert_eq!(full.row(0), RectPx::new(121, 129, 378, 19));
        assert_eq!(
            geometry(rows.len(), 2).thumb,
            Some(RectPx::new(500, 208, 18, 202))
        );
    }
}
