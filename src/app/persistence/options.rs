//! Process-profile projection and the in-game apply of its values.
//!
//! `RetailOptionsProfile` is the only persisted authority. The dialog state,
//! window, render gates, and audio players are process-local projections of it.

use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::ui::shell::in_game_options_state::{
    InGameOptionsState, OPTIONS_DETAIL_MAX, OPTIONS_SPEED_MAX,
};

pub mod audio;
pub mod launcher;

fn project_speed_control(value: i32) -> u32 {
    value.clamp(0, OPTIONS_SPEED_MAX as i32) as u32
}

/// Build the bounded dialog/live-consumer projection from the retained signed
/// profile fields. The profile keeps hand-edited out-of-range values until an
/// accepted bounded dialog selection replaces them.
pub fn in_game_options_from_profile(profile: &RetailOptionsProfile) -> InGameOptionsState {
    InGameOptionsState {
        game_speed: u32::from(crate::sim::game_options::clamp_game_speed(
            profile.game_speed(),
        )),
        scroll_rate: project_speed_control(profile.scroll_rate()),
        detail_level: profile.detail_level().clamp(0, OPTIONS_DETAIL_MAX as i32) as u32,
        unit_action_lines: profile.unit_action_lines(),
        show_hidden: profile.show_hidden(),
        tooltips: profile.tooltips(),
        ..Default::default()
    }
}

pub fn in_game_speed_command(
    sim: &crate::sim::world::Simulation,
    speed: u8,
) -> Option<crate::sim::command::Command> {
    use crate::sim::command::Command;
    if sim.session().execution_topology().is_lockstep() {
        // Network commands compare with live speed, even when events are pending.
        return (sim.session().game_options().game_speed != i32::from(speed))
            .then_some(Command::LiveGameSpeed { speed });
    }
    // Back leaves the game paused. A previous visit may already have queued
    // a speed change for the first frame after Resume. Compare with the
    // speed the reopened slider shows so the player can undo that change.
    (sim.projected_in_game_options_speed() != Some(speed))
        .then_some(Command::SetGameSpeed { speed })
}

/// Commit the retained complete profile. A settings error is non-fatal for both
/// dialog close and quit.
pub fn persist_options_profile(
    config: &crate::app::config::Config,
    profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
) {
    let Some(config) = config.game_config() else {
        return;
    };
    if let Err(error) = profile.commit_settings(config.paths.settings_dir()) {
        log::warn!("Failed to persist Options profile to VERA.INI: {error}");
    } else {
        crate::app::persistence::play_profiles::sync_options_edits_into_active_profile(
            config.paths.settings_dir(),
            profile,
        );
    }
}

/// Commit Options or hotkey edits with mutable profile access so editing an
/// Options key explicitly owned by an active built-in or mod Play Profile forks
/// it cleanly into a custom copy before writing `VERA.INI`.
pub fn persist_options_profile_mut(
    config: &crate::app::config::Config,
    profile: &mut crate::app::persistence::options_profile::RetailOptionsProfile,
) {
    let mod_ctx = config.active_mod_profile();
    let Some(game_config) = config.game_config() else {
        return;
    };
    let settings_dir = game_config.paths.settings_dir();
    let _ = crate::app::persistence::play_profiles::sync_options_edits_into_active_profile_mut(
        settings_dir,
        mod_ctx,
        profile,
    );
    if let Err(error) = profile.commit_settings(settings_dir) {
        log::warn!("Failed to persist Options profile to VERA.INI: {error}");
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::Simulation;

    fn speed_fixture(mode: ScenarioGameMode) -> Simulation {
        let mut sim = Simulation::new();
        let owner = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.session_mut_for_test().set_game_mode(mode);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .game_speed = 3;
        sim
    }

    fn queue_local(sim: &mut Simulation, command: Command) {
        let owner = sim.interner().get("Local").unwrap();
        let due_frame = sim.session().binary_frame();
        sim.queue_command(CommandEnvelope::new(owner, u64::from(due_frame), command));
    }

    #[test]
    fn reopening_game_controls_can_undo_a_speed_change_before_resume() {
        for mode in [ScenarioGameMode::Campaign, ScenarioGameMode::Skirmish] {
            let mut sim = speed_fixture(mode);
            for speed in [1, 3] {
                let command = in_game_speed_command(&sim, speed).expect("changed speed");
                queue_local(&mut sim, command);
                assert_eq!(sim.session().game_options().game_speed, 3);
                assert_eq!(sim.projected_in_game_options_speed(), Some(speed));
                assert_eq!(in_game_speed_command(&sim, speed), None);
            }
            let due = sim.take_due_commands();
            sim.advance_tick(&due, None, None, None, 33);
            assert_eq!(sim.session().game_options().game_speed, 3);
        }
    }

    #[test]
    fn unchanged_network_options_preserves_the_last_event_slot() {
        let mut sim = speed_fixture(ScenarioGameMode::Wol);
        for _ in 0..127 {
            queue_local(&mut sim, Command::Stop { entity_id: 42 });
        }
        if let Some(command) = in_game_speed_command(&sim, 3) {
            queue_local(&mut sim, command);
        }
        queue_local(&mut sim, Command::LiveGameSpeed { speed: 6 });
        let due = sim.take_due_commands();
        sim.advance_tick(&due, None, None, None, 33);
        assert_eq!(
            sim.session().game_options().game_speed,
            6,
            "unchanged Options must not consume the slot needed by the next event"
        );
    }

    #[test]
    fn options_compares_live_speed_and_does_not_deduplicate_pending_events() {
        let mut sim = speed_fixture(ScenarioGameMode::Wol);
        let owner = sim.interner().get("Local").unwrap();
        sim.queue_command(CommandEnvelope::new(
            owner,
            0,
            Command::LiveGameSpeed { speed: 6 },
        ));
        assert_eq!(in_game_speed_command(&sim, 3), None);
        assert_eq!(
            in_game_speed_command(&sim, 6),
            Some(Command::LiveGameSpeed { speed: 6 })
        );
    }

    #[test]
    fn profile_projection_is_bounded_without_mutating_profile_authority() {
        let profile = RetailOptionsProfile::from_ini_text(
            "[Options]\nGameSpeed=-7\nScrollRate=99\nDetailLevel=1\n\
             UnitActionLines=no\nShowHidden=yes\nToolTips=no\n",
        );

        let projected = in_game_options_from_profile(&profile);
        assert_eq!(projected.game_speed, 0);
        assert_eq!(projected.scroll_rate, OPTIONS_SPEED_MAX);
        assert_eq!(projected.detail_level, 1);
        assert!(!projected.unit_action_lines);
        assert!(projected.show_hidden);
        assert!(!projected.tooltips);
        assert_eq!(profile.game_speed(), -7);
        assert_eq!(profile.scroll_rate(), 99);
    }
}
