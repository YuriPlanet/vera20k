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
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_cursor::ShellCursorContext;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::diplomacy::DIALOG;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::messages::MatchMessagesState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::diplomacy::{
    DIPLOMACY_ROWS, DiplomacyControl, DiplomacyHeader, TAUNTS_LABEL,
};
use crate::ui::shell::paging;
use crate::ui::skirmish_shell::SkirmishShellState;

pub fn render_diplomacy_shell(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    screen: &GameScreen,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &MatchSession,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    messages: &MatchMessagesState,
    match_presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    cursor_ctx: ShellCursorContext,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let mode = crate::app::match_runtime::scenario_pause::held_session_mode(
        session,
        sim_runtime.runtime().map(|rt| rt.simulation.session()),
    );
    let taunts_on = multiplayer_shell_runtime.taunts_on(mode);
    let skirmish_map = super::skirmish_selected_map_name(skirmish_shell_state, maps);
    let (_, view) = crate::app::input::diplomacy::sync(
        platform,
        renderer,
        screen,
        session,
        sim_runtime,
        messages,
        match_presentation,
        menus,
        maps,
        rules,
        strings,
        settings,
        taunts_on,
        skirmish_map,
    )
    .expect("active 0x73 geometry");
    let mut overlay = super::in_game_shell::ShellFrameOverlay::default();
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
                rules,
                strings,
                ui,
                &[paging::PREVIOUS, paging::NEXT, paging::COUNTER],
                style,
            );
            // The Allies and Chat headers hide as their columns do.
            let headers = DiplomacyHeader::ALL.map(|header| DiplomacyControl::Header(header).id());
            paint.nodes(ime, bit_font, shell_art, dialogs, rules, strings, ui, &headers, style);
            for row in 0..DIPLOMACY_ROWS {
                let ids = [
                    DiplomacyControl::Insignia(row),
                    DiplomacyControl::Name(row),
                    DiplomacyControl::Kills(row),
                    DiplomacyControl::Allies(row),
                    DiplomacyControl::Chat(row),
                ]
                .map(|c| c.id());
                paint.nodes(ime, bit_font, shell_art, dialogs, rules, strings, ui, &ids, style);
            }
            // Taunts with its caption 26 px right of the box, vertically centred
            // (0x0061663A..0x00616674), then the mode and map statics and
            // VERA's list of who plays the player's own base.
            let tail = [
                DiplomacyControl::Taunts,
                DiplomacyControl::ModeName,
                DiplomacyControl::MapName,
                DiplomacyControl::PlayedByCaption,
                DiplomacyControl::PlayedBy,
            ]
            .map(|c| c.id());
            paint.nodes(ime, bit_font, shell_art, dialogs, rules, strings, ui, &tail, style);
            overlay = std::mem::take(&mut paint.overlay);
        },
    );
    super::in_game_shell::render_shell_frame(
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
        super::in_game_shell::ShellFrameArt::Sidebar,
        overlay,
        super::in_game_shell::ShellFrameCursor::Visible(cursor_ctx),
    )
}
