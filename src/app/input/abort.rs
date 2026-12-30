//! Abort-mission confirmation dialog input and layout (`Layer::Menus`).
//!
//! Resolves the mode-dependent secondary button (Restart in campaign, Observe
//! in multiplayer with live peers while the local house is undefeated and has
//! no shared-control teammate, or hidden) and returns plain `ModalOutcome`
//! values for the host shell to apply.

use super::dialog_page::InGameDialog;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::{AbortConfirmAction, ModalOutcome, resolve_abort_action};
use crate::ui::shell::abort::{
    self, AbortButton, AbortLayout, AbortSecondary, LeftTo, abort_layout,
};
use crate::ui::shell::page::PageEvent;

fn secondary_for(
    mode: SessionMode,
    campaign_installed: bool,
    sim: Option<&crate::sim::world::Simulation>,
) -> AbortSecondary {
    if sim.is_some_and(|sim| sim.session().is_watching() || sim.session().replay_observer()) {
        return AbortSecondary::Hidden;
    }
    let live_humans = sim.map_or(0, |sim| {
        sim.houses()
            .values()
            .filter(|house| house.is_human() && !house.is_defeated())
            .count()
    });
    let local_defeated = sim.is_some_and(|sim| sim.local_player_defeated());
    let secondary = AbortSecondary::for_mode(
        (mode == SessionMode::Campaign).then_some(campaign_installed),
        mode.is_network(),
        live_humans,
        local_defeated,
    );
    // Shared control: Observe would leave this player controlling the house
    // their teammate still plays, so offer a plain Leave instead.
    if secondary == AbortSecondary::Observe
        && sim.is_some_and(crate::sim::world::Simulation::local_house_has_teammate)
    {
        AbortSecondary::Hidden
    } else {
        secondary
    }
}

/// Latch the abort dialog's secondary option once on open; it remains fixed
/// until the dialog closes regardless of background match updates. So does
/// what it says about leaving `for_now`.
pub fn on_open(
    menus: &mut MatchMenusState,
    mode: SessionMode,
    campaign_installed: bool,
    sim: Option<&crate::sim::world::Simulation>,
    for_now: bool,
) {
    menus.set_abort_secondary(secondary_for(mode, campaign_installed, sim));
    let shared = sim.is_some_and(crate::sim::world::Simulation::local_house_has_teammate);
    menus.set_abort_for_now(for_now.then_some(if shared {
        LeftTo::Others
    } else {
        LeftTo::Computer
    }));
}

/// Abort dialog descriptor: no title, Resume Mission as the lower right button.
pub const DIALOG: InGameDialog = InGameDialog {
    id: abort::DIALOG,
    title: None,
    lower: (0x686, ("GUI:ResumeMission", "Resume Mission")),
    label: "Active Abort Shell B6",
    controller: super::dialog_page::InGameDialogController::Shared,
    own_checkbox_sound: false,
    help_under_held: false,
    help_fallback: |_| "",
};

/// Resolve the open abort dialog's geometry.
pub fn current_abort_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<AbortLayout> {
    let secondary = menus.abort_secondary();
    let for_now = menus.abort_for_now().is_some();
    super::dialog_page::layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        |w, h, shell, size| abort_layout(w, h, shell, size, secondary, for_now),
    )
}

/// Synchronize the abort dialog's GUI nodes before painting.
pub fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<AbortLayout> {
    let layout = current_abort_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
    )?;
    let nodes = || abort::spec(layout.secondary_kind);
    let rect_of = |id| layout.rect(id);
    DIALOG.sync(
        presentation,
        menus,
        nodes,
        rect_of,
        super::dialog_page::no_sync,
    );
    Some(layout)
}

/// Resolve an abort-dialog button press against its current secondary mode.
pub fn resolve_button(secondary_kind: AbortSecondary, button: AbortButton) -> Option<ModalOutcome> {
    let action = match (button, secondary_kind) {
        (AbortButton::Leave, AbortSecondary::Observe) => AbortConfirmAction::LeaveDestruct,
        (AbortButton::Leave, _) => AbortConfirmAction::Leave,
        (AbortButton::Secondary, AbortSecondary::Restart) => AbortConfirmAction::Restart,
        (AbortButton::Secondary, AbortSecondary::Observe) => AbortConfirmAction::Observe,
        (AbortButton::Secondary, AbortSecondary::Hidden) => return None,
        (AbortButton::Resume, _) => AbortConfirmAction::Cancel,
    };
    Some(resolve_abort_action(action))
}

/// Resolve a direct abort-dialog button activation (e.g. keyboard or harness).
pub fn activate(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
    button: AbortButton,
) -> Option<ModalOutcome> {
    let layout = current_abort_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
    )?;
    resolve_button(layout.secondary_kind, button)
}

/// Route one pointer message (`down`: `None` for move) on the abort dialog and
/// return any modal outcomes to apply.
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
) -> Vec<ModalOutcome> {
    let Some(layout) = current_abort_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
    ) else {
        return Vec::new();
    };
    let nodes = || abort::spec(layout.secondary_kind);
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
        nodes,
        |id| layout.rect(id),
        super::dialog_page::no_sync,
    );
    play_ui_sounds(rules, process_assets.audio_catalog(), &mut audio.sfx_player, sounds);
    let mut outcomes = Vec::new();
    for event in events {
        if let PageEvent::Activated(id) = event
            && let Some(button) = AbortButton::from_id(id)
            && let Some(outcome) = resolve_button(layout.secondary_kind, button)
        {
            outcomes.push(outcome);
        }
    }
    outcomes
}

#[cfg(all(test, tests_app_menus))]
mod tests {
    use super::*;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    #[test]
    fn observe_counts_undefeated_humans_and_the_local_house() {
        let mut sim = Simulation::new();
        let names = ["Local", "Peer", "Ai"];
        let ids = names.map(|name| sim.intern(name));
        for (index, id) in ids.iter().enumerate() {
            sim.houses_mut_for_test().register(HouseState::new(
                *id,
                index as i32,
                None,
                index < 2,
                0,
                10,
            ));
        }
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(ids[0]));
        let secondary = |sim: &Simulation, mode| secondary_for(mode, false, Some(sim));
        assert_eq!(secondary(&sim, SessionMode::Lan), AbortSecondary::Observe);
        assert_eq!(secondary(&sim, SessionMode::Wol), AbortSecondary::Observe);
        assert_eq!(
            secondary(&sim, SessionMode::Skirmish),
            AbortSecondary::Hidden
        );
        assert_eq!(
            secondary_for(SessionMode::Campaign, true, Some(&sim)),
            AbortSecondary::Restart
        );
        // Live watchers and replay observers must never get the player Observe
        // button, which would try to self-destruct and clear the modal latch.
        let mut watching_sim = Simulation::new();
        let w_ids = names.map(|name| watching_sim.intern(name));
        for (index, id) in w_ids.iter().enumerate() {
            watching_sim.houses_mut_for_test().register(HouseState::new(
                *id,
                index as i32,
                None,
                index < 2,
                0,
                10,
            ));
        }
        watching_sim
            .session_mut_for_test()
            .set_current_house_for_test(Some(w_ids[0]));
        watching_sim.install_watcher();
        assert_eq!(
            secondary(&watching_sim, SessionMode::Wol),
            AbortSecondary::Hidden
        );

        // A defeated peer leaves one live human: the AI House never counts.
        sim.houses_mut_for_test()
            .get_mut(&ids[1])
            .unwrap()
            .set_is_defeated_for_test(true);
        assert_eq!(secondary(&sim, SessionMode::Lan), AbortSecondary::Hidden);
    }

    #[test]
    fn a_player_whose_teammate_still_plays_their_house_only_leaves() {
        // Senders 0 and 1 share House 0; sender 2 plays House 1.
        let secondary = |admitted: &[i8]| {
            let mut sim = Simulation::new();
            let ids = ["Shared", "Rival"].map(|name| sim.intern(name));
            for (index, id) in ids.iter().enumerate() {
                sim.houses_mut_for_test().register(HouseState::new(
                    *id,
                    index as i32,
                    None,
                    true,
                    0,
                    10,
                ));
            }
            let session = sim.session_mut_for_test();
            session.set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
            session.install_network_timing(10);
            session.set_current_house_for_test(Some(ids[0]));
            session.install_shared_house_sources_for_test(vec![0, 0, 1], Some(0));
            sim.network_command_queues().install_timing(
                0,
                std::num::NonZeroU8::new(5).unwrap(),
                admitted.iter().copied(),
            );
            secondary_for(SessionMode::Lan, false, Some(&sim))
        };
        assert_eq!(secondary(&[0, 1, 2]), AbortSecondary::Hidden);
        // Once the teammate has left, the last player may Observe again.
        assert_eq!(secondary(&[0, 2]), AbortSecondary::Observe);
    }
}
