//! ExecuteDoList64CD0C -> ShellMessageBox5D3490: CE over the empty
//! shell backdrop, not over the battlefield or the previous dialog.

use super::in_game_shell::{
    InGameShellFrame, ShellFrameArt, ShellFrameCursor, ShellFrameOverlay, render_shell_frame,
};
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::network_failure::{labels, vera_body};
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::ui::shell::controller::DialogController;

pub(crate) fn render_network_failure<R>(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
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
    external_launch: bool,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let (width, height) = (
        renderer.window_chrome_width(frontend.chrome.screen()),
        renderer.window_chrome_height(frontend.chrome.screen()),
    );
    let (body, button) = labels(&match_state.sim_runtime);
    let shell_box = crate::ui::shell::modal::ShellBox::notice(
        vera_body(
            &frontend.mods,
            &match_state.sim_runtime,
            match_state.session_mode(),
            match_state.control.frame_stopped(),
            process_assets,
            external_launch,
        )
        .unwrap_or_else(|| strings.label(body.0, body.1)),
        strings.label(button.0, button.1),
    )
    .on_screen();
    let parts = super::shell_box::skirmish_parts(&shell_box, (width as i32, height as i32));
    crate::app::match_runtime::network_failure::sync_box(dialogs, &shell_box, &parts);
    let pressed = crate::app::match_runtime::network_failure::ok_pressed(dialogs);
    let pressed = |id| pressed && id == crate::ui::shell::modal::control::OK;
    let mut art = Vec::new();
    let mut controls = Vec::new();
    let mut texts = Vec::new();
    let frame_art = if shell_art.skirmish_chrome().is_some() {
        ShellFrameArt::Launcher
    } else {
        // A failed optional art load must still expose the blocking message
        // and its working button through the shared text compositor.
        ShellFrameArt::Clear
    };
    let atlas = shell_art.skirmish_chrome();
    if let Some(atlas) = atlas {
        // Original5D3514 -> DrawEmptyBackdrop52FEC0 ->72E820. Reuse the
        // existing generic shell/right-panel owner with every slot closed.
        super::modals::push_message_box_backdrop_instances(
            &mut art,
            atlas,
            &crate::ui::skirmish_shell::compute_layout_on(
                crate::ui::shell::geom::RETAIL_SCALE,
                width,
                height,
            ),
        );
    }
    let look =
        super::BoxLook::skirmish(atlas.and_then(|atlas| atlas.mode_two_dialog_background(None)));
    let (controls_out, texts_out) = (&mut controls, (&mut texts, false));
    let tree = super::controller_tree(dialogs, shell_box.dialog);
    super::shell_box::push_skirmish_box(
        &platform.ime,
        &renderer.bit_font,
        shell_art,
        dialogs,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        strings,
        atlas,
        tree,
        &shell_box,
        &parts,
        pressed,
        look,
        controls_out,
        texts_out,
    );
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
        InGameShellFrame {
            art,
            controls,
            texts,
            label: "Checksum Reconnection Error CE",
        },
        frame_art,
        ShellFrameOverlay::default(),
        ShellFrameCursor::Visible,
    )
}
