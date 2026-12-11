//! Full-screen B8, original6B6300 and shared native shell/control owners.
//!
//! Its trackbars, boxes, list, Play/Stop (MNBTTN, type-2 captions) and
//! slider captions paint from its `vera20k-gui` nodes ([`super::gui_paint`]),
//! made current first every frame.

use super::gui_paint::{ButtonArt, GuiStyle};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_cursor::ShellCursorContext;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::input::sound::DIALOG;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::sound;

pub(crate) fn render_sound_shell(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    screen: &GameScreen,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    match_presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    cursor_ctx: ShellCursorContext,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    crate::app::input::sound::sync(
        platform,
        renderer,
        screen,
        sim_runtime,
        match_presentation,
        menus,
        rules,
        settings,
    )
    .expect("active B8 geometry");
    let frame = super::in_game_shell::paint_dialog(
        platform,
        renderer,
        shell_art,
        screen,
        dialogs,
        shell_layout,
        sim_runtime,
        input,
        match_presentation,
        menus,
        rules,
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
                rules,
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
        screen,
        shell_layout,
        sim_runtime,
        input,
        match_presentation,
        menus,
        rules,
        settings,
        cursor_ctx,
        encoder,
        destination,
        frame,
    )
}
