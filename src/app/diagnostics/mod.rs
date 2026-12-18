//! Diagnostics owner (F12): process debug overlays plus the hidden
//! shell/tactical capture harnesses. Match-lifetime diagnostic replay lives
//! in `app::match_diagnostics`.

#[cfg(feature = "telemetry-dashboard")]
pub(crate) use vera20k_app_presentation::app::diagnostics::debug_overlays;
#[cfg(feature = "video")]
pub(crate) use vera20k_app_tactical_capture::app::diagnostics::replay_video;
pub(crate) use vera20k_app_shell_capture::app::diagnostics::shell_capture;
pub(crate) use vera20k_app_tactical_capture::app::diagnostics::tactical_capture;
#[cfg(feature = "telemetry-dashboard")]
pub(crate) use vera20k_app_leaf::app::diagnostics::map_view;
#[cfg(feature = "perf")]
pub(crate) use vera20k_app_leaf::app::diagnostics::perf_recorder;
pub(crate) use vera20k_app_leaf::app::diagnostics::{performance_overlay, state};
