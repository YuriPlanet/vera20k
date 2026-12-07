//! A touch screen's quantity menu on a build card: build one, five or ten,
//! build endlessly, hold or cancel. A finger swiped left from a card of the
//! touch HUD's Build drawer opens it (`TouchHud.kt`, command `cameoMenu`).
//!
//! Not native: gamemd's sidebar takes one left or right click at a time
//! (`SelectClass::Action @ 0x006AAD00`). Every choice is made of the same
//! input a mouse gives, so other players, replays and the sync hash see
//! nothing but ordinary clicks: the first copy is the cameo's own left press
//! (it also resumes a held build), more copies are plain PRODUCE events
//! (`commands::queue_build_by_type`, as Shift-Click Batch Queue issues them),
//! endless is the Ctrl + left click repeat (`build_repeat`), hold is SUSPEND
//! and cancel ABANDON_ALL. The factory's own `[General]
//! MaximumQueuedObjects=` and build-limit checks still decide every copy.

// Its callers are the touch HUD and the original sidebar's touch controls,
// both Android's; the menu's rules stay testable everywhere.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use crate::app::input::{build_repeat, commands, dispatch, sidebar_eva};
use crate::app::state::AppState;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::sim::production::{BuildQueueState, ProductionCategory};
use crate::ui::sidebar::SidebarAction;

/// One choice of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CameoMenuAction {
    /// Build this many more.
    Build(u32),
    /// Keep building until held or cancelled (`build_repeat`).
    Endless,
    /// Hold the running build and end an endless one.
    Hold,
    /// Cancel every build of the type and end an endless one.
    Cancel,
}

/// The menu's rows, top to bottom.
pub(crate) const ACTIONS: [CameoMenuAction; 6] = [
    CameoMenuAction::Build(1),
    CameoMenuAction::Build(5),
    CameoMenuAction::Build(10),
    CameoMenuAction::Endless,
    CameoMenuAction::Hold,
    CameoMenuAction::Cancel,
];

/// Whether the menu offers `action` for a type of `category`: a structure
/// strip builds one at a time, so more than one and endless are the mobile
/// strips' (ships too, which Ctrl + left click does not repeat), and only with
/// the player's `[VERA] ShiftQueue=` on (`batch`), like Shift-click's batch
/// and Ctrl-click's endless build.
pub(crate) fn offers(category: ProductionCategory, action: CameoMenuAction, batch: bool) -> bool {
    let mobile = build_repeat::repeats(category) || category == ProductionCategory::Ship;
    match action {
        CameoMenuAction::Build(n) if n > 1 => batch && mobile,
        CameoMenuAction::Endless => batch && mobile,
        _ => true,
    }
}

/// The production strip `type_id` builds on, in the scenario's rules.
pub(crate) fn category(state: &AppState, type_id: &str) -> Option<ProductionCategory> {
    rules(state)
        .and_then(|rules| rules.object(type_id))
        .map(crate::sim::production::category_for_object)
}

/// Carry out `action` on `type_id`'s cameo, which must be on the shown strip
/// (its left press reads it).
pub(crate) fn apply(state: &mut AppState, type_id: &str, action: CameoMenuAction) {
    let Some(category) = category(state, type_id) else {
        return;
    };
    if !offers(category, action, state.settings.shift_queue())
        || crate::app::input::campaign_input::is_locked(&state.match_state)
    {
        return;
    }
    match action {
        CameoMenuAction::Build(count) => {
            state.match_state.input.build_repeat.stop(type_id);
            // On a held build the press only resumes it, so all `count`
            // copies follow as PRODUCE events.
            let held = queue_states(state, type_id).contains(&BuildQueueState::Paused);
            press(state, type_id);
            let more = if held { count } else { count - 1 };
            if count > 1 && more > 0 {
                queue(state, type_id, more);
            }
        }
        CameoMenuAction::Endless => {
            // The checked row turns the repeat off again, as a second Ctrl +
            // left click does (`dispatch::sidebar`), and builds nothing.
            if state.match_state.input.build_repeat.stop(type_id) {
                let mut sounds = UiSounds::default();
                sounds.push(UiSound::GuiBuild);
                play(state, sounds);
                return;
            }
            state.match_state.input.build_repeat.toggle(type_id);
            // A held build goes on; an idle strip starts the first copy now,
            // and `build_repeat::top_up` keeps one more waiting.
            press(state, type_id);
        }
        CameoMenuAction::Hold => {
            state.match_state.input.build_repeat.stop(type_id);
            if queue_states(state, type_id).contains(&BuildQueueState::Building) {
                let mut sounds = UiSounds::default();
                let source = rules_source(state);
                commands::suspend_build(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    source,
                    &state.shell_rules,
                    &state.strings,
                    &mut sounds,
                    &state.settings,
                    type_id,
                );
                sounds.push(UiSound::GuiBuild);
                play(state, sounds);
                dispatch::push_local_eva(
                    &mut state.match_state.match_audio,
                    sidebar_eva::EVA_ON_HOLD,
                );
            }
        }
        CameoMenuAction::Cancel => {
            state.match_state.input.build_repeat.stop(type_id);
            if !queue_states(state, type_id).is_empty() {
                let mut sounds = UiSounds::default();
                let source = rules_source(state);
                commands::cancel_build_by_type(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    source,
                    &state.shell_rules,
                    &state.strings,
                    &mut sounds,
                    &state.settings,
                    type_id,
                    true,
                );
                sounds.push(UiSound::GuiBuild);
                play(state, sounds);
                dispatch::push_local_eva(
                    &mut state.match_state.match_audio,
                    sidebar_eva::EVA_CANCELED,
                );
            }
        }
    }
}

/// The states of the local player's builds of `type_id`, in queue order.
fn queue_states(state: &AppState, type_id: &str) -> Vec<BuildQueueState> {
    let Some(type_iid) = state
        .match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| runtime.simulation.interner().get(type_id))
    else {
        return Vec::new();
    };
    dispatch::local_queue_view(&state.match_state, rules(state))
        .into_iter()
        .filter(|item| item.type_id == type_iid)
        .map(|item| item.state)
        .collect()
}

/// The cameo's own left press: it builds, resumes or places as a click does.
fn press(state: &mut AppState, type_id: &str) {
    let at_build_limit = state
        .match_state
        .match_presentation
        .sidebar_projection
        .view()
        .and_then(|view| view.items.iter().find(|item| item.type_id == type_id))
        .is_some_and(|item| item.at_build_limit);
    let source = rules_source(state);
    dispatch::apply_sidebar_action(
        &mut state.platform,
        &state.config,
        &state.renderer,
        &state.diag,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.dialogs,
        &state.shell_layout,
        &mut state.match_state,
        source,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.persistence,
        &mut state.settings,
        SidebarAction::CameoPress {
            type_id: type_id.to_string(),
            right: false,
            shift: false,
            at_build_limit,
        },
    );
}

/// `count` more copies after the press, silently, as Shift-Click Batch Queue
/// adds them.
fn queue(state: &mut AppState, type_id: &str, count: u32) {
    let mut sounds = UiSounds::default();
    let source = rules_source(state);
    commands::queue_build_by_type(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        source,
        &state.shell_rules,
        &state.strings,
        &mut sounds,
        &state.settings,
        type_id,
        count,
    );
    play(state, sounds);
}

fn play(state: &mut AppState, sounds: UiSounds) {
    let rules = crate::app::shell_rules::active_rules(
        rules_source(state),
        &state.shell_rules,
        &state.match_state.sim_runtime,
    );
    crate::app::ui_sound::play_ui_sounds(
        rules,
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn structures_get_one_at_a_time_and_no_endless_build() {
        for action in ACTIONS {
            assert!(
                offers(ProductionCategory::Infantry, action, true),
                "{action:?}"
            );
        }
        let building = ProductionCategory::Building;
        assert!(offers(building, CameoMenuAction::Build(1), true));
        assert!(offers(building, CameoMenuAction::Hold, true));
        assert!(offers(building, CameoMenuAction::Cancel, true));
        assert!(!offers(building, CameoMenuAction::Build(5), true));
        assert!(!offers(building, CameoMenuAction::Endless, true));
    }

    #[test]
    fn batches_and_endless_build_need_the_shift_queue_option() {
        let infantry = ProductionCategory::Infantry;
        assert!(offers(infantry, CameoMenuAction::Build(1), false));
        assert!(offers(infantry, CameoMenuAction::Hold, false));
        assert!(offers(infantry, CameoMenuAction::Cancel, false));
        assert!(!offers(infantry, CameoMenuAction::Build(5), false));
        assert!(!offers(infantry, CameoMenuAction::Build(10), false));
        assert!(!offers(infantry, CameoMenuAction::Endless, false));
    }
}

/// Where this menu reads its rules from on the current screen.
fn rules_source(state: &AppState) -> crate::app::shell_rules::RulesSource {
    crate::app::shell_rules::RulesSource::of(state.frontend.shell_route, &state.frontend.screen)
}

/// The rules the current screen plays by.
fn rules(state: &AppState) -> Option<&crate::rules::ruleset::RuleSet> {
    crate::app::shell_rules::active_rules(
        rules_source(state),
        &state.shell_rules,
        &state.match_state.sim_runtime,
    )
}
