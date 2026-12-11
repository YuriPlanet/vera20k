//! Game Controls page initialization and live speed mirroring for the in-game
//! menu (`Layer::Menus`): determines Game Speed slider orientation, visibility,
//! and current value.

use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimHost;
use crate::net::live_commands::{LiveCommandSession, MatchSpeedStatus};
use crate::sim::world::Simulation;
use crate::ui::shell::game_speed::{MAX_POSITION, SpeedContext};
use crate::ui::shell::in_game_options_state::InGameOptionsState;

/// Mirror the simulation's projected game speed into `options`, when available.
pub fn mirror_world_speed(options: &mut InGameOptionsState, world: Option<&Simulation>) {
    if let Some(game_speed) = world.and_then(Simulation::projected_in_game_options_speed) {
        options.game_speed = u32::from(game_speed);
    }
}

/// Schedule the accepted in-game `GameSpeed` command on the local house and
/// re-mirror the simulation's speed back into `options`.
pub fn apply_in_game_speed(
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
    options: &mut InGameOptionsState,
) {
    if sim_runtime.is_installed() {
        let owner = crate::app::input::commands::preferred_local_owner_name(sim_runtime);
        let speed = u8::try_from(options.game_speed).ok();
        let command = speed.and_then(|speed| {
            crate::app::persistence::options::in_game_speed_command(
                &sim_runtime.runtime().unwrap().simulation,
                speed,
            )
        });
        if let Some(command) = command
            && owner
                .as_deref()
                .and_then(|owner| {
                    crate::app::input::commands::try_schedule_command(
                        sim_runtime,
                        match_diagnostics,
                        live_network,
                        owner,
                        command,
                    )
                })
                .is_none()
        {
            log::warn!(
                target: "vera20k::app::persistence::commands",
                "In-game Options could not queue GameSpeed={} for the local house",
                options.game_speed
            );
        }
        // Retain the accepted speed when scheduling fails in a network match.
        let world = sim_runtime.runtime().map(|rt| &rt.simulation);
        mirror_world_speed(options, world);
    }
}

/// Initialize the in-game Game Controls speed row on menu open.
///
/// Under the relay clock (`relay_speed`), the slider controls the shared match
/// speed up to the lobby's configured ceiling and hides while the relay does
/// not accept speed changes. Offline observers keep speed control because they
/// are alone in the match.
pub fn on_open(
    options: &mut InGameOptionsState,
    world: Option<&Simulation>,
    mode: SessionMode,
    relay_speed: Option<MatchSpeedStatus>,
) {
    let context = if matches!(mode, SessionMode::Lan | SessionMode::Wol) {
        SpeedContext::Network
    } else {
        SpeedContext::Offline
    };
    let position = |frames_per_second| {
        crate::net::lockstep::game_speed_for_frame_rate(frames_per_second)
            .map(|speed| (speed, context.visual_position(speed)))
            .filter(|&(_, position)| position >= 0)
    };
    let relay = relay_speed.map(|speed| {
        speed
            .available
            .then(|| position(speed.frames_per_second).zip(position(speed.fastest)))
            .flatten()
    });
    let offline_observer = |world: &Simulation| {
        context == SpeedContext::Offline
            && world
                .session()
                .current_house()
                .is_some_and(|house| world.session().is_observer_house(house))
    };
    options.game_speed_hidden = matches!(relay, Some(None))
        || world.is_some_and(|world| world.local_player_defeated() && !offline_observer(world));
    options.speed_context = context;
    options.game_speed_fastest = MAX_POSITION as u32;
    match relay.flatten() {
        Some(((speed, _), (_, fastest))) => {
            options.game_speed = speed as u32;
            options.game_speed_fastest = fastest as u32;
        }
        None => mirror_world_speed(options, world),
    }
}

#[cfg(all(test, tests_app_menus))]
mod tests {
    use super::*;

    /// VERA shows the Game Speed row in every campaign mission.
    #[test]
    fn gamespeed_row_shows_in_a_campaign_too() {
        for mode in [
            SessionMode::Campaign,
            SessionMode::Skirmish,
            SessionMode::Lan,
            SessionMode::Wol,
        ] {
            let mut options = InGameOptionsState::default();
            options.game_speed_hidden = true;
            on_open(&mut options, None, mode, None);
            assert!(!options.game_speed_hidden, "{mode:?}");
        }
    }

    /// Under the relay clock, the row stands at the active speed, caps at the
    /// lobby ceiling, and hides when relay speed changes are unavailable.
    #[test]
    fn the_relay_speed_row_stands_at_the_speed_set_and_ends_at_the_lobbys() {
        let mut options = InGameOptionsState::default();
        let relay = |available| MatchSpeedStatus {
            available,
            frames_per_second: 30,
            fastest: 45,
        };
        on_open(&mut options, None, SessionMode::Wol, Some(relay(true)));
        assert!(!options.game_speed_hidden);
        assert_eq!(options.game_speed_position(), 4, "Fast, 30 a second");
        assert_eq!(options.game_speed_fastest, 5, "Faster, 45 a second");
        on_open(&mut options, None, SessionMode::Wol, Some(relay(false)));
        assert!(options.game_speed_hidden);
    }

    /// Another player's speed event updates the world, so opening Game Controls
    /// reflects the live world speed.
    #[test]
    fn game_speed_opens_at_the_speed_another_player_set() {
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::house_state::HouseState;
        let mut world = Simulation::new();
        let local = world.intern("Local");
        let other = world.intern("Other");
        for (side, house) in [local, other].into_iter().enumerate() {
            world.houses_mut_for_test().register(HouseState::new(
                house,
                side as i32,
                None,
                true,
                0,
                10,
            ));
        }
        world
            .session_mut_for_test()
            .set_current_house_for_test(Some(local));
        world.session_mut_for_test().set_game_mode(SessionMode::Lan);
        world
            .session_mut_for_test()
            .game_options_mut_for_test()
            .game_speed = 4;
        let mut options = InGameOptionsState::default();
        mirror_world_speed(&mut options, Some(&world));

        world.queue_command(CommandEnvelope::new(
            other,
            1,
            Command::LiveGameSpeed { speed: 1 },
        ));
        let due = world.take_due_commands();
        world.advance_tick(&due, None, None, None, 33);
        assert_eq!(world.session().game_options().game_speed, 1);
        on_open(&mut options, Some(&world), SessionMode::Lan, None);
        assert_eq!(options.game_speed_position(), 5, "Faster, which Other set");
    }
}
