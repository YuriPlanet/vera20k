//! In-battle Diplomacy 0x73 over the active-game shell (621FB1 -> 72F540):
//! title, Return and status line in the right-panel places, the rows and
//! headers as ordinary children.
//!
//! Return, the paging buttons and VERA's "page n of m" line, the headers,
//! the rows (insignia, names and kills in the House colour, the dual-state
//! Allies and the Chat boxes, dimmed while disabled), Taunts and the mode
//! and map statics paint from the dialog's `vera20k-gui` nodes
//! ([`super::gui_paint`]), made current first every frame.

use super::gui_paint::{ButtonArt, GuiStyle};
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::diplomacy::DIALOG;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::diplomacy::{
    DIPLOMACY_ROWS, DiplomacyControl, DiplomacyHeader, TAUNTS_LABEL,
};
use crate::ui::shell::paging;

pub(crate) fn render_diplomacy_shell<R>(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let (layout, view) = crate::app::input::diplomacy::sync(
        platform,
        renderer,
        frontend,
        maps,
        match_state,
        rules_source,
        shell_rules,
        strings,
        settings,
    )
    .expect("active 0x73 geometry");
    let frame = super::in_game_shell::paint_dialog(
        platform,
        renderer,
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime),
        strings,
        settings,
        &DIALOG,
        |paint, ui| {
            let (ime, bit_font) = (&platform.ime, &renderer.bit_font);
            let text_of = |id: i32| -> Option<String> {
                let id = u16::try_from(id).ok()?;
                if id == paging::COUNTER {
                    return Some(paging::counter_text(view.page_index, view.page_count));
                }
                let (key, fallback) = if id == DiplomacyControl::Taunts.id() {
                    TAUNTS_LABEL
                } else {
                    DiplomacyHeader::ALL
                        .into_iter()
                        .find(|header| DiplomacyControl::Header(*header).id() == id)?
                        .label()
                };
                Some(strings.label(key, fallback))
            };
            let style = GuiStyle {
                buttons: ButtonArt::Side,
                side: Some(paint.side_buttons()),
                text_of: Some(&text_of),
                dim_disabled_checkboxes: true,
                ..Default::default()
            };
            // The paging buttons and their counter show only where there is
            // more than one page.
            paint.nodes(
                ime,
                bit_font,
                shell_art,
                dialogs,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                ),
                strings,
                ui,
                &[paging::PREVIOUS, paging::NEXT, paging::COUNTER],
                style,
            );
            // The Allies and Chat headers hide as their columns do.
            let headers = DiplomacyHeader::ALL.map(|header| DiplomacyControl::Header(header).id());
            paint.nodes(
                ime,
                bit_font,
                shell_art,
                dialogs,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                ),
                strings,
                ui,
                &headers,
                style,
            );
            for row in 0..DIPLOMACY_ROWS {
                let ids = [
                    DiplomacyControl::Insignia(row),
                    DiplomacyControl::Name(row),
                    DiplomacyControl::Kills(row),
                    DiplomacyControl::Allies(row),
                    DiplomacyControl::Chat(row),
                ]
                .map(|c| c.id());
                paint.nodes(
                    ime,
                    bit_font,
                    shell_art,
                    dialogs,
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        &match_state.sim_runtime,
                    ),
                    strings,
                    ui,
                    &ids,
                    style,
                );
            }
            // VERA house control: who plays each House, and new AI Houses.
            if let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) {
                let requests = &match_state.match_presentation.house_control_requests;
                for (cell, rect) in
                    crate::app::input::house_control::cells(sim, requests, &layout, &view)
                {
                    paint.texts.push(crate::render::shell_text::draw_in_rect_scaled(
                        bit_font,
                        &crate::app::input::house_control::text(strings, &cell),
                        crate::render::shell_text::TextRect::of(rect),
                        super::SHELL_LABEL_TEXT_RGB,
                        crate::ui::shell::geom::ShellAlign::NONE,
                        [0.0; 2],
                        super::SHELL_CONTROL_TEXT_DEPTH,
                        1.0,
                    ));
                }
            }
            // Taunts with its caption 26 px right of the box, vertically centred
            // (0x0061663A..0x00616674), then the mode and map statics.
            let tail = [
                DiplomacyControl::Taunts,
                DiplomacyControl::ModeName,
                DiplomacyControl::MapName,
            ]
            .map(|c| c.id());
            paint.nodes(
                ime,
                bit_font,
                shell_art,
                dialogs,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                ),
                strings,
                ui,
                &tail,
                style,
            );
        },
    );
    super::in_game_shell::render_in_game_shell_frame(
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
    )
}
