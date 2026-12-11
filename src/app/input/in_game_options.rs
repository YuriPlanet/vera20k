//! The init of gamemd's Game Controls (BBB, 4E1FE0 message 0x497) for the
//! in-game menu's Game Controls page (`app::input::pause_menu`), which shows
//! BBB's settings: which way the Game Speed slider runs, whether its row
//! shows and the speed it stands at.

use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::state::MatchState;
use crate::net::live_commands::MatchSpeedStatus;
use crate::sim::world::Simulation;
use crate::ui::shell::game_speed::{MAX_POSITION, SpeedContext};
use crate::ui::shell::in_game_options_state::InGameOptionsState;

/// Every opening of the menu's page runs BBB's init ([`init`]).
pub(crate) fn on_open(match_state: &mut MatchState) {
    let relay_speed = match_state
        .live_network
        .as_ref()
        .and_then(|live| live.match_speed());
    let mode = match_state.session_mode();
    let world = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| &runtime.simulation);
    init(
        match_state.match_presentation.in_game_options_mut(),
        world,
        mode,
        relay_speed,
    );
}

/// BBB's init: the GameSpeed row hides after the local defeat (below). The
/// slider stands at the speed in effect: BBB reads `[0xA8EB60]`
/// (`0x004E209E`), which every player's GAMESPEED event writes
/// (`0x004C794E`), so here the world's speed.
///
/// VERA: under the relay's clock (`relay_speed`) the row sets the match's
/// speed for every player instead (relay README "Speed"). It shows while the
/// relay takes speed changes, stands at the speed players last set, and runs
/// from Slowest to the lobby's speed.
fn init(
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
    // Under the relay's clock: the speed set and the fastest position, or
    // None while the relay takes no speed change.
    let relay = relay_speed.map(|speed| {
        speed
            .available
            .then(|| position(speed.frames_per_second).zip(position(speed.fastest)))
            .flatten()
    });
    // BBB init hides the row in GameMode 0 without `-SPEEDCONTROL`
    // ([0xA8EDDC], read at 4E2036..4E2079), or with Session+0x300, which
    // MPlayer_Defeated (4FC205) sets only for the local House. VERA shows it
    // in every campaign mission (`docs/en/campaign-game-speed.md`), and to
    // the player who picked Skirmish's Observer, whose House falls at once
    // while the computers play on: the speed is theirs alone offline.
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
        None => crate::app::loading::transitions::mirror_world_speed(options, world),
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    /// VERA shows the Game Speed row in every campaign mission, where BBB's
    /// init hides it without `-SPEEDCONTROL` (`docs/en/campaign-game-speed.md`).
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
            init(&mut options, None, mode, None);
            assert!(!options.game_speed_hidden, "{mode:?}");
        }
    }

    /// VERA (relay README "Speed"): under the relay's clock the row stands
    /// at the speed players set and ends at the lobby's, and hides while the
    /// relay takes no change.
    #[test]
    fn the_relay_speed_row_stands_at_the_speed_set_and_ends_at_the_lobbys() {
        let mut options = InGameOptionsState::default();
        let relay = |available| MatchSpeedStatus {
            available,
            frames_per_second: 30,
            fastest: 45,
        };
        init(&mut options, None, SessionMode::Wol, Some(relay(true)));
        assert!(!options.game_speed_hidden);
        assert_eq!(options.game_speed_position(), 4, "Fast, 30 a second");
        assert_eq!(options.game_speed_fastest, 5, "Faster, 45 a second");
        init(&mut options, None, SessionMode::Wol, Some(relay(false)));
        assert!(options.game_speed_hidden);
    }

    /// Another player's speed event changes the world, not the app's copy:
    /// the slider opens at the speed it set, so the player can choose the
    /// one before it again.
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
        // Installing the world copied its speed.
        let mut options = InGameOptionsState::default();
        crate::app::loading::transitions::mirror_world_speed(&mut options, Some(&world));

        world.queue_command(CommandEnvelope::new(
            other,
            1,
            Command::LiveGameSpeed { speed: 1 },
        ));
        let due = world.take_due_commands();
        world.advance_tick(&due, None, None, None, 33);
        assert_eq!(world.session().game_options().game_speed, 1);
        init(&mut options, Some(&world), SessionMode::Lan, None);
        assert_eq!(options.game_speed_position(), 5, "Faster, which Other set");
    }
}
