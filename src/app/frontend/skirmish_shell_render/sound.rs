//! Full-screen B8, original6B6300 and shared native shell/control owners.
//!
//! Its trackbars, boxes, list, Play/Stop (MNBTTN, type-2 captions) and
//! slider captions paint from its `vera20k-gui` nodes ([`super::gui_paint`]),
//! made current first every frame.

use super::gui_paint::{ButtonArt, GuiStyle};
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::sound::DIALOG;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::sound;

pub(crate) fn render_sound_shell<R>(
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
    crate::app::input::sound::sync(
        platform,
        renderer,
        frontend.chrome.screen(),
        &match_state.sim_runtime,
        &mut match_state.match_presentation,
        &mut match_state.menus,
        rules,
        settings,
    )
    .expect("active B8 geometry");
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
                let (key, fallback) = sound::caption(u16::try_from(id).ok()?)?;
                Some(strings.label(key, fallback))
            };
            // 609FC7..609FE2/60A330 selects type3. MNBTTN uses native canvas
            // centered on the resource control, not the side column's SIDEBTTN.
            let style = GuiStyle {
                buttons: ButtonArt::ModalType2,
                text_of: Some(&text_of),
                ..Default::default()
            };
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
                &sound::PAINT_ORDER,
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
