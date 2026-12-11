//! Mission restate briefing dialog: MISSIONMD loading and pointer input (`Layer::Menus`).

use super::dialog_page::InGameDialog;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::page::PageEvent;
use crate::ui::shell::restate::{self, RestateControl};

fn scenario_file_name(sim_runtime: &SimHost) -> Option<String> {
    let runtime = sim_runtime.runtime()?;
    Some(runtime.simulation.session().map_name().to_owned())
}

/// Re-read the active mission INI and resolve the mission briefing text into
/// `menus`. Returns `true` when the mission briefing dialog should open.
pub fn prepare(
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
    strings: &Strings,
    menus: &mut MatchMenusState,
) -> bool {
    let Some(file_name) = scenario_file_name(sim_runtime) else {
        log::info!("Mission briefing: no scenario file name to read MISSIONMD under");
        return false;
    };
    let Some(assets) = process_assets.manager() else {
        return false;
    };
    let Ok(selected) =
        crate::rules::retail_sources::select_ini(assets, assets.ini_roots().mission())
    else {
        // Missing mission INI: open nothing and skip redraw.
        return false;
    };
    let key = crate::rules::campaign_loading::restate_briefing_key(&selected.ini, &file_name);
    let text = strings.text(&key);
    menus.set_restate_text(text);
    true
}

/// Mission briefing dialog descriptor: title and Return button in the right panel.
pub const DIALOG: InGameDialog = InGameDialog {
    id: restate::DIALOG,
    title: Some(restate::TITLE_LABEL),
    lower: (0x423, restate::RETURN_LABEL),
    label: "Active Restate Shell 10C",
    controller: super::dialog_page::InGameDialogController::Shared,
    own_checkbox_sound: false,
    help_under_held: false,
    help_fallback: |_| "",
};

/// Synchronize the mission briefing dialog's GUI nodes before painting.
pub fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<restate::RestateLayout> {
    let layout = super::dialog_page::layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        restate::restate_layout,
    )?;
    let rect = |id| layout.rect(id);
    let briefing = menus.take_restate_text();
    DIALOG.sync(presentation, menus, restate::spec, rect, |gui, root| {
        let content = RestateControl::Content.id();
        crate::ui::shell::page::set_text(gui, root, content, vera20k_gui::Prop::Text, &briefing);
    });
    menus.set_restate_text(briefing);
    Some(layout)
}

/// Route one pointer message (`down`: `None` for move) on the mission briefing
/// dialog. Returns `true` when Return was activated and the menu should close.
pub fn pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    down: Option<bool>,
) -> bool {
    let Some(layout) = super::dialog_page::layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        restate::restate_layout,
    ) else {
        return false;
    };
    let rect = |id| layout.rect(id);
    let mut sounds = UiSounds::default();
    let events = DIALOG.route(
        platform,
        renderer,
        screen,
        input,
        presentation,
        menus,
        &mut sounds,
        settings,
        down,
        restate::spec,
        rect,
        super::dialog_page::no_sync,
    );
    play_ui_sounds(rules, process_assets.audio_catalog(), &mut audio.sfx_player, sounds);
    events.contains(&PageEvent::Activated(RestateControl::Return.id()))
}
