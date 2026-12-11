//! Physical input and layout sync for the multiplayer connection-wait dialog (`Layer::Menus`).

use super::dialog_page::InGameDialog;
use crate::app::PlatformState;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::network_match::NetworkMatchWait;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::connection::{self, ConnectionButton, ConnectionLayout, connection_layout};
use crate::ui::shell::page::PageEvent;
use winit::event::MouseButton;

/// Connection-wait dialog descriptor: no title, Quit Game as lower right button,
/// on its own controller.
pub const DIALOG: InGameDialog = InGameDialog {
    id: connection::DIALOG,
    title: None,
    lower: (0x2, connection::QUIT_LABEL),
    label: "Active Connection Shell EA",
    controller: super::dialog_page::InGameDialogController::Connection,
    own_checkbox_sound: false,
    help_under_held: false,
    help_fallback: |_| "",
};

/// Whether the connection-wait dialog is open; reset controls on a fresh open.
fn open_controls(network_wait: &mut NetworkMatchWait, menus: &mut MatchMenusState) -> bool {
    let Some(page) = network_wait.page_mut() else {
        return false;
    };
    if !std::mem::replace(&mut page.controls_built, true) {
        menus.reset_connection_ui();
    }
    true
}

/// Synchronize the connection-wait dialog's nodes before painting.
pub fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    network_wait: &mut NetworkMatchWait,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<ConnectionLayout> {
    let layout = super::dialog_page::layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        connection_layout,
    )?;
    if !open_controls(network_wait, menus) {
        return None;
    }
    let page = network_wait.page()?;
    let ui = menus.connection_ui_mut();
    super::dialog_page::sync_dialog(
        ui,
        connection::DIALOG,
        connection::spec,
        |id| page.rect(&layout, id),
        |gui, root| {
            connection::sync_nodes(gui, root, page, |source| network_wait.bar_timing(source))
        },
    );
    Some(layout)
}

/// Route one pointer message (`down`: `None` for move) on the connection-wait dialog.
fn pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    session: &mut MatchSession,
    network_wait: &mut NetworkMatchWait,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    down: Option<bool>,
) {
    let Some(layout) = super::dialog_page::layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        connection_layout,
    ) else {
        return;
    };
    let event = super::dialog_page::shell_event(
        platform,
        renderer,
        screen,
        input,
        presentation,
        settings,
        down,
    );
    if !open_controls(network_wait, menus) {
        return;
    }
    let Some(page) = network_wait.page() else {
        return;
    };
    let ui = menus.connection_ui_mut();
    let events = super::dialog_page::route(
        ui,
        connection::DIALOG,
        connection::spec,
        |id| page.rect(&layout, id),
        |gui, root| {
            connection::sync_nodes(gui, root, page, |source| network_wait.bar_timing(source))
        },
        event,
    );
    for event in super::dialog_page::take_cues(sounds, events) {
        let PageEvent::Activated(id) = event else {
            continue;
        };
        let Some(button) = network_wait.page().and_then(|page| page.button(id)) else {
            continue;
        };
        match button {
            ConnectionButton::Quit => {
                crate::app::match_runtime::network_match::request_leave(network_wait);
            }
            ConnectionButton::Player(row) => {
                crate::app::match_runtime::network_match::propose_kick(
                    &renderer.bit_font,
                    layout.list,
                    session,
                    network_wait,
                    strings,
                    row,
                );
            }
            ConnectionButton::PreviousPage | ConnectionButton::NextPage => {
                if let Some(page) = network_wait.page_mut()
                    && page.change_page(button == ConnectionButton::NextPage)
                {
                    let ui = menus.connection_ui_mut();
                    ui.restart_instance(connection::DIALOG);
                }
                platform.window.request_redraw();
            }
        }
    }
}

pub fn cursor_moved(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    session: &mut MatchSession,
    network_wait: &mut NetworkMatchWait,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    pointer(
        platform,
        renderer,
        screen,
        sim_runtime,
        input,
        presentation,
        session,
        network_wait,
        menus,
        rules,
        strings,
        sounds,
        settings,
        None,
    );
}

pub fn mouse(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    session: &mut MatchSession,
    network_wait: &mut NetworkMatchWait,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    button: MouseButton,
    pressed: bool,
) {
    if button == MouseButton::Left {
        pointer(
            platform,
            renderer,
            screen,
            sim_runtime,
            input,
            presentation,
            session,
            network_wait,
            menus,
            rules,
            strings,
            sounds,
            settings,
            Some(pressed),
        );
    }
}
