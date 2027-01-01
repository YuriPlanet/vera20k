//! VERA's HD art switch: the original picture, or the HD art pack while the
//! camera is at 100% or zoomed in.
//!
//! VERA-only presentation extension, `[VERA] HdArtWithPack=` (on by default,
//! and drawing nothing without a pack), the Options page's HD art list and the
//! HD art key (Page Up), which flip the same setting. On, every zoom from 1 up
//! (`hd_art::HD_MIN_ZOOM`) draws buildings, infantry, effects, terrain and
//! overlays from the 2x HD art pack, sampled by the ordinary world blitters at
//! the level the zoom needs (`render::hd_art`, `hd_terrain`;
//! `docs/en/zoom-one-pass.md`), and the smooth sidebar its HD pictures
//! (`render::sidebar_smoothing`). Voxels show their 2x pictures at any zoom
//! above 1 whatever the switch (`vxl_raster::VxlHd`). Off, nothing is encoded
//! and the picture is the original, byte for byte. Nothing here reaches `sim/`,
//! the network, a save or a replay, so clients may differ without a desync.

/// `VERA20K_HD_ART=0|1|debug` replaces the profile's switch for this process.
/// A run without a window starts with HD art off (`app::initialize`), so with
/// this a tactical capture can take before and after pictures with one build.
/// `debug` is on with the HD art tinted green and the HD terrain magenta as it
/// is put on its twins.
/// Returns (on, debug tint).
pub fn env_override() -> Option<(bool, bool)> {
    static ENV: std::sync::OnceLock<Option<(bool, bool)>> = std::sync::OnceLock::new();
    *ENV.get_or_init(|| parse_env(&std::env::var("VERA20K_HD_ART").ok()?))
}

fn parse_env(text: &str) -> Option<(bool, bool)> {
    match text.trim() {
        "0" | "off" => Some((false, false)),
        "1" | "on" => Some((true, false)),
        "debug" => Some((true, true)),
        _ => None,
    }
}

/// What HD art draws, as (on, debug tint): nothing without a `pack`, else
/// what [`env_override`] `forced`, else the player's `switch`.
pub fn drawn(pack: bool, forced: Option<(bool, bool)>, switch: bool) -> (bool, bool) {
    if !pack {
        return (false, false);
    }
    forced.unwrap_or((switch, false))
}

static INTERFACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the interface draws from HD art, set at the start and once a frame
/// (`app::frame`): its text with smooth outlines (`render::text_engine`), the
/// menus' and loading screens' pictures from their HD twins
/// (`render::hd_interface`), in all the colours the window has
/// (`render::shell_surface_present`), and the pointers, pips and markers from
/// HD pictures (`render::interface_picture`). Returns whether that changed.
pub fn set_interface(on: bool) -> bool {
    INTERFACE.swap(on, std::sync::atomic::Ordering::Relaxed) != on
}

/// [`set_interface`]'s last word.
pub fn interface() -> bool {
    INTERFACE.load(std::sync::atomic::Ordering::Relaxed)
}

/// `VERA20K_HD_CAPTURE_ZOOM=<percent>` holds the wheel zoom at that percent
/// (50 to 400 for HD captures) for this process. Tactical captures have no wheel gesture;
/// this lets them show the HD art. Presentation only: the camera's zoom never
/// reaches the simulation.
pub fn capture_zoom() -> Option<f32> {
    static ZOOM: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *ZOOM.get_or_init(|| {
        let percent: f32 = std::env::var("VERA20K_HD_CAPTURE_ZOOM")
            .ok()?
            .trim()
            .parse()
            .ok()?;
        // The HD capture helper only needs one octave below native size.
        Some((percent / 100.0).clamp(0.5, 4.0))
    })
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::{drawn, parse_env};

    #[test]
    fn env_reads_off_on_and_debug_only() {
        assert_eq!(parse_env("0"), Some((false, false)));
        assert_eq!(parse_env(" 1 "), Some((true, false)));
        assert_eq!(parse_env("debug"), Some((true, true)));
        assert_eq!(parse_env("5,6,3"), None);
    }

    #[test]
    fn a_pack_draws_unless_the_player_or_the_override_says_off() {
        assert_eq!(drawn(true, None, true), (true, false));
        assert_eq!(drawn(true, None, false), (false, false));
        assert_eq!(drawn(true, Some((false, false)), true), (false, false));
        assert_eq!(drawn(true, Some((true, true)), false), (true, true));
        for forced in [None, Some((true, false)), Some((true, true))] {
            assert_eq!(drawn(false, forced, true), (false, false));
        }
    }
}
