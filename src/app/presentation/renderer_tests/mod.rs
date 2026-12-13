//! The renderer's tests that draw what the app captures or builds (its
//! presentation frame, lasers, lighting, minimap transaction and loaded
//! rules), or that read the app's sources, so they run in the client crate,
//! which holds both.

mod color_vision_present_tests;
mod depth_gpu_tests;
mod draw_state_tests;
mod laser_tests;
mod live_world_minimap_tests;
mod minimap_gpu_tests;
mod minimap_tests;
mod radar_interaction_tests;
mod radar_visibility_tests;
mod sidebar_gpu_tests;
mod smudge_gpu_tests;
