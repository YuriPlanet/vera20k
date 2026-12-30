//! Full-screen B6: campaign mode0 (Restart712 shown), Skirmish mode5
//! (712 hidden) and LAN/WOL (Observe712 or hidden). Original4F1840/4F18B0
//! and 60C540→621FB1→72F540; no modal
//! card and no title694.
//!
//! Its buttons and question paint from its `vera20k-gui` nodes
//! ([`super::gui_paint`]), made current first every frame.

use super::gui_paint::{ButtonArt, GuiStyle};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_cursor::ShellCursorContext;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::input::abort::DIALOG;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::abort::{AbortButton, QUESTION, QUESTION_LABEL};
use crate::ui::shell::controller::DialogController;

pub fn render_abort_shell(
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
    let layout = crate::app::input::abort::sync(
        platform,
        renderer,
        screen,
        sim_runtime,
        match_presentation,
        menus,
        rules,
        settings,
    )
    .expect("active B6 geometry");
    let secondary = layout.secondary_kind;
    let for_now = menus.abort_for_now();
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
                let id = u16::try_from(id).ok()?;
                let (key, fallback) = match AbortButton::from_id(id) {
                    Some(button) => button.label(secondary),
                    None if id == QUESTION && for_now => {
                        let (key, fallback) = QUESTION_LABEL;
                        let question = strings.label(key, fallback);
                        return Some(format!(
                            "{question}\n\n{}",
                            crate::i18n::tr("VERA:QuitForNow")
                        ));
                    }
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
            paint.nodes(ime, bit_font, shell_art, dialogs, rules, strings, ui, &ids, style);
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
