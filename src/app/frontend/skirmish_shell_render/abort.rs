//! Full-screen B6: campaign mode0 (Restart712 shown), Skirmish mode5
//! (712 hidden) and LAN/WOL (Observe712 or hidden). Original4F1840/4F18B0
//! and 60C540→621FB1→72F540; no modal
//! card and no title694.
//!
//! Its buttons and question paint from its `vera20k-gui` nodes
//! ([`super::gui_paint`]), made current first every frame.

use super::gui_paint::{ButtonArt, GuiStyle};
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::abort::DIALOG;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::ui::shell::abort::{AbortButton, QUESTION, QUESTION_LABEL};
use crate::ui::shell::controller::DialogController;

pub(crate) fn render_abort_shell<R>(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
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
) -> anyhow::Result<()> {
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    let layout = crate::app::input::abort::sync(
        platform,
        renderer,
        frontend.chrome.screen(),
        &match_state.sim_runtime,
        &mut match_state.match_presentation,
        &mut match_state.menus,
        rules,
        settings,
    )
    .expect("active B6 geometry");
    let secondary = layout.secondary_kind;
    let frame = super::in_game_shell::paint_dialog(
        platform,
        renderer,
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        strings,
        settings,
        &DIALOG,
        |paint, ui| {
            let (ime, bit_font) = (&platform.ime, &renderer.bit_font);
            let text_of = |id: i32| -> Option<String> {
                let id = u16::try_from(id).ok()?;
                let (key, fallback) = match AbortButton::from_id(id) {
                    Some(button) => button.label(secondary),
                    None if id == QUESTION => QUESTION_LABEL,
                    None => return None,
                };
                Some(strings.label(key, fallback))
            };
            let style = GuiStyle {
                buttons: ButtonArt::Side,
                side: Some(paint.side_buttons()),
                text_of: Some(&text_of),
                ..Default::default()
            };
            // Resume 686 is the lower button; 712 shows only where the mode
            // gives it a rect.
            let ids = [
                AbortButton::Leave.id(),
                AbortButton::Secondary.id(),
                QUESTION,
            ];
            paint.nodes(
                ime,
                bit_font,
                shell_art,
                dialogs,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                strings,
                ui,
                &ids,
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
