//! GPU rendering subsystem using wgpu (WebGPU API).
//!
//! Handles all visual output: terrain tiles, sprites, voxel models, UI overlays.
//! Uses wgpu for cross-platform GPU access (Vulkan, DX12, Metal backends).
//!
//! ## Architecture
//! - `gpu.rs` — wgpu device/queue/surface initialization and frame management
//! - `batch.rs` — instanced sprite batch renderer (textured quads via GPU instancing)
//! - `sprite_atlas.rs` — SHP sprite atlas builder (infantry, buildings)
//! - `unit_atlas.rs` — VXL unit atlas builder (vehicles, voxel models)
//! - `vxl_raster.rs` — software voxel rasterizer (renders .vxl to sprite textures)
//!
//! ## Dependency rules
//! - render/ may READ from: assets/, map/, rules/, sim/, util/, and the ui/
//!   view models it draws (shell geometry and slides, sidebar rects and theme,
//!   the UIMD command-bar list read with the side art at 534FA0/674650)
//! - render/ reads sim state; presentation producers may consume the explicitly
//!   borrowed process Main cursor, never Scenario/MapGen or gameplay state
//! - ui/ never depends on render/ (architecture_guards LAYER_RULES)
//! - render/ does NOT depend on: app/, audio/, net/

pub mod aircraft_shadow;
pub mod area_scale;
pub mod atlas_growth;
pub(crate) mod atlas_mips;
#[cfg(all(test, tests_render_a_r))]
mod atlas_refresh_retail_tests;
pub mod batch;
pub mod beacon_art;
pub mod bink_movie;
pub mod bit_font;
pub mod bridge_atlas;
pub mod building_light;
pub mod building_zshape;
pub mod cell_window;
pub mod chrome_atlas;
pub mod chrono_screen;
pub mod color_vision;
pub mod combat_light;
pub mod cursor_atlas;
// The GPU harnesses, which the client's tests share.
#[cfg(any(test, feature = "test-support"))]
pub mod depth_gpu_tests;
pub mod depth_shift;
pub mod draw_state;
pub mod electric_bolt;
pub mod entity_atlas_growth;
pub mod foot_depth;
pub mod frame_handoff;
pub mod frame_readback;
pub mod gpu;
pub mod gpu_memory;
pub mod gpu_timer;
// The browser's lost and restored graphics (`web` re-exports it).
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub mod graphics_loss;
pub mod hd_art;
#[cfg(all(test, tests_render_a_r))]
mod hd_edges_gpu_tests;
pub mod hd_ground;
pub mod hd_interface;
#[cfg(all(test, tests_render_a_r))]
mod hd_interface_gpu_tests;
pub mod hd_loader;
pub mod hd_outline;
pub mod hd_shelves;
pub mod hd_switch;
pub mod hd_terrain;
pub mod hd_tilt;
pub mod hd_voxel;
pub mod hud_paint;
pub mod interface_picture;
pub mod laser;
pub mod line_trail;
pub mod campaign_ui;
pub mod loading_screen_chrome;
pub mod locomotor_visual;
pub mod main_menu_shell_chrome;
pub mod main_pass;
pub mod model_draw;
pub mod movie_backdrop;
pub mod native_surface_format;
pub mod native_z;
pub mod overlay_assets;
pub mod overlay_atlas;
pub mod palette_light;
pub mod palette_textures;
pub mod picture_atlas;
pub mod picture_stream;
pub mod picture_zoom;
pub mod pixel_fx_sparkles;
pub mod radar;
pub mod radar_coverage;
pub mod radial_indicator;
pub mod radiation_beam;
pub mod retained_hud;
pub mod scaled_copy;
pub mod screen_presentation;
pub mod screenshot;
pub mod selection_overlay;
pub mod shell_paint;
pub mod shell_surface_present;
pub mod shell_text;
pub mod shell_text_reveal;
pub mod shell_transition_pass;
pub mod shell_ui_style_assets;
pub mod shroud_buffer;
#[cfg(all(test, tests_render_s_z))]
mod shroud_gpu_tests;
pub mod sidebar_cameo_atlas;
pub mod sidebar_chrome;
pub mod sidebar_smoothing;
pub mod sidebar_text;
pub mod sinking;
pub mod skirmish_shell_chrome;
pub mod smooth_lightmap;
pub mod smudge;
pub mod snapshot;
pub mod sprite_atlas;
// Browser build only: what the sprite atlas renders up front; host tests
// compile it for its own tests.
#[cfg(any(test, feature = "test-support"))]
pub mod ship_pose_tests;
#[cfg(any(
    test,
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[cfg_attr(
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
    allow(dead_code)
)]
pub mod sprite_atlas_demand;
pub mod surface_line;
pub mod sw_sidebar_art;
pub mod tactical_compat;
pub mod tactical_draw_plan;
pub mod tactical_shader;
pub mod terrain_draw;
#[cfg(any(test, feature = "test-support"))]
pub mod terrain_draw_gpu_tests;
pub mod terrain_instances;
pub mod text_audit;
pub mod text_engine;
pub mod tile_atlas;
pub mod ui_pictures;
pub mod uniform_windows;
pub mod unit_atlas;
pub mod unit_pose_cache;
pub mod unit_shadow;
pub mod upscale_pass;
pub mod voxel_gpu;
pub mod voxel_groups;
pub mod voxel_image_cache;
#[cfg(all(test, tests_render_s_z))]
mod voxel_parity_tests;
pub use vera20k_render_voxel::render::{vxl_normals, vxl_raster};
pub mod wave_geometry;
pub mod webgl;
pub mod xbr;
pub mod zshape_skips;

#[cfg(all(test, tests_render_s_z))]
mod smooth_chrome_gpu_tests;
#[cfg(all(test, tests_render_s_z))]
mod ui_pictures_gpu_tests;

// What the browser page hands the renderer: its canvas, package fetches and
// worker-pool state (`web` re-exports them).
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub mod web_host;
