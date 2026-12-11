//! In-battle multiplayer taunts: `TauntCommandClass::Execute` `0x00536350`
//! (the Taunt_1..Taunt_8 keys), the taunt packet `0x1D`'s receive arm
//! `0x0048D9BD`, and the TauntsOn switch they share. Taunts are out of band:
//! not EventClass records and not part of lockstep.
//!
//! A send queues
//! [`NetworkSendRequest::Taunt`](crate::app::match_runtime::session::NetworkSendRequest),
//! which `lan_service`'s match-request drain sends as packet `0x1D` with the
//! sender's name, colour (`+0x31`) and game-name hash (`+0x35`); a received
//! `0x1D` comes through `lan_service`'s global demux to [`receive`]. Playback
//! is the taunt stream, `SfxPlayer::play_taunt`.
//!
//! RESIDUAL: the receiver reads only the taunt byte. The `-MESSAGES` hash
//! filter (`[0xA8D60D]`, off by default) is not ported; the switch is
//! accepted and ignored. WOL's relay mask (`0x00536532..0x00536570`) is WOL
//! backend. The second receive arm `0x0064A739` (packet dword `0x78`) has no
//! sender in the binary and is not ported.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::chat::ChatState;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::process_assets::ProcessAssets;

// TauntClock lives in `crate::app::types`.

/// The taunt byte `(country << 4) | (n & 0xF)` (`0x0053641E..0x00536432`).
/// The country is the local node's `+0x4B`, its `[Countries]` index.
fn taunt_byte(country: u16, number: u8) -> u8 {
    ((country as u8) << 4) | (number & 0xF)
}

/// `TauntCommandClass::Execute` `0x00536350` for taunt `number` (1..8, the
/// command's `+4` parameter). Each gate returns silently, in order:
/// GameMode 3 or 4; the local player not out (Session+0x300); the rate
/// limit; the player's own TauntsOn. Then the clock is written, the taunt
/// plays locally before any send (`0x00536438`), and the packet goes to
/// every Multiplay House whose chat-mask byte is set
/// (`0x0053645A..0x0053652B`); alliance does not matter.
pub(crate) fn execute(
    shell_runtime: &mut MultiplayerShellRuntime,
    mode: SessionMode,
    session: &mut MatchSession,
    sim_runtime: &SimHost,
    chat: &ChatState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    number: u8,
    now_ms: u64,
) {
    if !mode.is_network() {
        return;
    }
    let Some(runtime) = sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    if sim.local_player_defeated() {
        return;
    }
    let Some(local) = sim.session().current_house() else {
        return;
    };
    let country = sim
        .houses()
        .get(&local)
        .and_then(|house| house.country())
        .and_then(|country| {
            runtime
                .resources
                .rules
                .country_index(sim.interner().resolve(country))
        });
    if !shell_runtime.admit_taunt(mode, now_ms) {
        return;
    }
    // RESIDUAL: a House with no resolved country stands as 0; the local
    // node always has one natively (the 0x0069B8C0 assignment).
    let byte = taunt_byte(country.map_or(0, |index| index.0), number);
    let pattern = runtime
        .resources
        .rules
        .country_taunt_pattern_by_index(u16::from(byte >> 4))
        .map(str::to_owned);
    play(process_assets, audio, byte, pattern.as_deref());
    let recipients = crate::app::input::chat::listener_peers(session, sim_runtime, chat, local);
    if !recipients.is_empty() {
        session.request_taunt(recipients, byte);
    }
}

/// Receive `0x0048D9BD..0x0048DA35`: the receiver's own TauntsOn is the only
/// gate; it plays the sender's country voice from the byte, whoever sent it
/// and whatever the receiver's chat mask, alliances or defeat.
pub(crate) fn receive(
    shell_runtime: &MultiplayerShellRuntime,
    mode: SessionMode,
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    byte: u8,
) {
    if shell_runtime.taunts_on(mode) == Some(true) {
        let pattern = sim_runtime
            .runtime()
            .and_then(|runtime| {
                runtime
                    .resources
                    .rules
                    .country_taunt_pattern_by_index(u16::from(byte >> 4))
            })
            .map(str::to_owned);
        play(process_assets, audio, byte, pattern.as_deref());
    }
}

fn play(
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    byte: u8,
    pattern: Option<&str>,
) {
    if let (Some(sfx), Some(assets)) = (audio.sfx_player.as_mut(), process_assets.manager()) {
        sfx.play_taunt(byte, assets, pattern);
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use crate::app::types::TauntClock;

    #[test]
    fn the_clock_admits_the_first_taunt_then_one_per_five_seconds() {
        let fresh = TauntClock::default();
        assert!(fresh.admits(0), "-1 admits at any time");
        let mut sent = TauntClock::default();
        sent.sent(10_000);
        assert!(!sent.admits(15_000), "5000 ms is not more than 5000");
        assert!(sent.admits(15_001));
        assert!(!sent.admits(9_000), "an earlier time is a negative delta");
        let mut wrapped = TauntClock::default();
        wrapped.sent(u64::from(u32::MAX - 1_000));
        assert!(!wrapped.admits(1u64 << 32), "1001 ms across the wrap");
        assert!(
            wrapped.admits((1u64 << 32) + 4_000),
            "5001 ms across the wrap"
        );
    }

    #[test]
    fn the_byte_packs_the_country_over_the_taunt_number() {
        assert_eq!(taunt_byte(0, 1), 0x01);
        assert_eq!(taunt_byte(8, 8), 0x88);
        assert_eq!(taunt_byte(9, 3), 0x93);
    }
}
