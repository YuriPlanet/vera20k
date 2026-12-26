//! VERA's per-seat starting credits (`SkirmishLaunchOptions::seat_credits`):
//! a seat the host gave its own amount builds its House with exactly that,
//! the others with the room's Credits.

use crate::headless_scenario::{battle_session, load_session};
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition, SeatCredits};

#[test]
#[ignore = "slow; CI runs it"]
fn each_seat_starts_with_its_own_credits() {
    let Some((root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let directory = crate::map::source::test_support::TestDirectory::new("seat-credits");
    let path = directory.path().join("seat-credits.map");
    std::fs::write(
        &path,
        &assets
            .resolve_ref("XMP03T4.MAP")
            .expect("physical Hills map")
            .bytes,
    )
    .unwrap();
    let name = path.to_str().unwrap();
    let mut launch = battle_session(
        name,
        &[
            (LaunchCountry::Russia, AiDifficulty::Easy),
            (LaunchCountry::Russia, AiDifficulty::Easy),
        ],
    );
    launch.local_slot_mut().start_position = LaunchStartPosition::Position(0);
    for (index, opponent) in launch.opponents.iter_mut().enumerate() {
        opponent.start_position = LaunchStartPosition::Position(index as u8 + 1);
    }
    launch.options.starting_credits = 10_000;
    launch.options.unit_count = 0;
    let player_row = launch.local_player().raw_slot_index.unwrap();
    let player_name = launch.local_player().name.clone();
    let first_ai_row = launch.opponents[0].raw_slot_index;
    // `/hc -950` in a 1v1 between the player and the first AI; the second AI
    // keeps the room's Credits.
    launch
        .options
        .set_seat_credits(vec![
            SeatCredits {
                row: first_ai_row,
                player: None,
                credits: 10_950,
            },
            SeatCredits {
                row: player_row,
                player: Some(player_name),
                credits: 9050,
            },
        ])
        .unwrap();
    let scene = load_session(&root, name, 0x1234_5678, launch)
        .expect("ordinary three-participant retail Battle startup");
    let sim = scene.sim();
    let parts = sim.test_parts();
    let credits = |house| parts.houses[&house].economy().credits();
    let player = parts.session.current_house().unwrap();
    assert_eq!(credits(player), 9050);
    assert_eq!(credits(parts.interner.get("Computer1").unwrap()), 10_950);
    assert_eq!(credits(parts.interner.get("Computer2").unwrap()), 10_000);
}
