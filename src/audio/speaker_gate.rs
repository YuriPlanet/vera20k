//! The speaker gate: whether the player hears the match right now.
//!
//! The window-activation edge and a listening telemetry dashboard decide it.
//! The desktop build's tapped output (`audio::tap_output`) applies it in its
//! device callback; every build's score follows it, so this module compiles
//! for the browser too, where only the window decides.

use std::sync::atomic::{AtomicU8, Ordering};

/// Speaker gate bits, one word so the device callback reads a single atomic
/// and everything that decides audibility is a plain store.
///
/// The gate silences the *speakers*, never the mix. Retail stops its primary
/// DirectSound buffers when `WM_ACTIVATEAPP` says the window is gone (see
/// `music::set_focus_output_active`), which would also silence the dashboard:
/// the tap sits downstream of the players. Applying the gate in the device
/// writer keeps the mix live for the browser while the speaker behaves exactly
/// as before.
const GATE_WINDOW_ACTIVE: u8 = 1 << 0;
const GATE_BROWSER_LISTENING: u8 = 1 << 1;
const GATE_LOCAL_FORCED: u8 = 1 << 2;

/// Shared by the app, the dashboard pump and the device callback.
static GATE: AtomicU8 = AtomicU8::new(GATE_WINDOW_ACTIVE);

fn set_gate_bit(bit: u8, on: bool) {
    if on {
        GATE.fetch_or(bit, Ordering::Relaxed);
    } else {
        GATE.fetch_and(!bit, Ordering::Relaxed);
    }
}

/// The activation edge. A deactivated window goes silent, as in retail.
pub fn set_window_active(active: bool) {
    set_gate_bit(GATE_WINDOW_ACTIVE, active);
}

/// Whether a dashboard is playing this audio right now. While one is, the
/// speakers stay quiet unless the player forced them back on, so the match is
/// never heard twice — once live, once from the browser a moment later.
pub fn set_browser_listening(listening: bool) {
    set_gate_bit(GATE_BROWSER_LISTENING, listening);
}

/// Keep the speakers on even while a dashboard listens (`VERA_SPECTATE_LOCAL_AUDIO`).
pub fn set_local_audio_forced(forced: bool) {
    set_gate_bit(GATE_LOCAL_FORCED, forced);
}

/// Whether the game window currently owns the foreground.
pub fn window_active() -> bool {
    GATE.load(Ordering::Relaxed) & GATE_WINDOW_ACTIVE != 0
}

/// Whether a dashboard is playing this mix right now. The score stays off
/// while it is: the stream carries the match, not retail's soundtrack.
pub fn browser_listening() -> bool {
    GATE.load(Ordering::Relaxed) & GATE_BROWSER_LISTENING != 0
}

/// Whether the speaker is sounding: the window owns the foreground, or the
/// player forced local audio, and no dashboard already carries the mix.
pub fn speaker_audible() -> bool {
    gate_gain(GATE.load(Ordering::Relaxed)) > 0.0
}

/// Speaker gain for a gate word. `1.0` only when the window owns the
/// foreground — or the player asked for local audio regardless — and the
/// browser is not already carrying the mix.
fn gate_gain(gate: u8) -> f32 {
    let window_active = gate & GATE_WINDOW_ACTIVE != 0;
    let listening = gate & GATE_BROWSER_LISTENING != 0;
    let forced = gate & GATE_LOCAL_FORCED != 0;
    if window_active && (!listening || forced) {
        1.0
    } else {
        0.0
    }
}

/// Speaker gain now, for the device callback.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn speaker_gain() -> f32 {
    gate_gain(GATE.load(Ordering::Relaxed))
}

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;

    #[test]
    fn speaker_is_silent_only_when_the_window_is_not_active() {
        assert_eq!(gate_gain(GATE_WINDOW_ACTIVE), 1.0);
        assert_eq!(gate_gain(0), 0.0);
    }

    #[test]
    fn a_listening_dashboard_mutes_the_speakers_until_local_audio_is_forced() {
        let listening = GATE_WINDOW_ACTIVE | GATE_BROWSER_LISTENING;
        assert_eq!(gate_gain(listening), 0.0);
        assert_eq!(gate_gain(listening | GATE_LOCAL_FORCED), 1.0);
        // Forcing local audio does not resurrect a deactivated window.
        assert_eq!(gate_gain(GATE_LOCAL_FORCED), 0.0);
        assert_eq!(gate_gain(GATE_BROWSER_LISTENING), 0.0);
    }

    #[test]
    fn gate_bits_toggle_independently() {
        // The gate is process-wide and other tests share it: put it back.
        let saved = GATE.load(Ordering::Relaxed);
        set_window_active(true);
        assert!(window_active());
        set_browser_listening(false);
        set_local_audio_forced(false);
        assert_eq!(gate_gain(GATE.load(Ordering::Relaxed)), 1.0);
        set_browser_listening(true);
        assert!(window_active());
        assert_eq!(gate_gain(GATE.load(Ordering::Relaxed)), 0.0);
        set_browser_listening(false);
        set_window_active(false);
        assert!(!window_active());
        assert_eq!(gate_gain(GATE.load(Ordering::Relaxed)), 0.0);
        GATE.store(saved, Ordering::Relaxed);
    }
}
