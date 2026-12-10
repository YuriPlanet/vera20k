//! Who services the sound arbiter while a clip plays: the pump policy
//! `sim_tick::pump_audio_service` follows.

use crate::ui::game_screen::GameScreen;

/// Whether the clip [`super::sim_tick::MoviePlayer`] holds owns the audio pump.
///
/// A full-screen `Play_Movie @ 0x005BED40` runs its own Bink loop
/// (`0x00432C70`), which never reaches `Network_ServiceLoop @ 0x0048D080`, so
/// nothing services the sound arbiter, EVA or Theme while a clip plays on
/// screen. Only such a clip is in that loop: gamemd reaches `Play_Movie` from
/// the shell alone, and its caller's dialog comes back before any match can
/// start, so no clip ever outlives the screen it played on. A clip still held
/// while the world is on screen is a VERA leftover — the quickplay shortcut
/// loads a match under `Init_Game`'s logo — and the match's own pump serves the
/// arbiter again.
pub(crate) fn movie_owns_the_audio_pump(movie_playing: bool, screen: &GameScreen) -> bool {
    movie_playing && !matches!(screen, GameScreen::InGame)
}
