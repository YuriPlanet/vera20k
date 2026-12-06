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

pub(crate) mod aircraft_shadow;
pub mod area_scale;
pub(crate) mod atlas_growth;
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
pub(crate) mod chrono_screen;
pub(crate) mod color_vision;
pub mod combat_light;
pub mod cursor_atlas;
#[cfg(all(test, any(tests_render_a_r, tests_app_presentation, tests_render_s_z)))]
pub(crate) mod depth_gpu_tests;
pub(crate) mod depth_shift;
pub mod draw_state;
pub(crate) mod electric_bolt;
pub(crate) mod entity_atlas_growth;
pub(crate) mod foot_depth;
pub(crate) mod frame_handoff;
pub mod frame_readback;
pub mod gpu;
pub(crate) mod gpu_timer;
pub(crate) mod hd_art;
pub(crate) mod hd_loader;
pub(crate) mod hd_switch;
pub(crate) mod hd_terrain;
pub(crate) mod hd_voxel;
pub(crate) mod hud_paint;
pub(crate) mod interface_picture;
pub(crate) mod laser;
pub(crate) mod line_trail;
pub mod loading_screen_chrome;
pub mod locomotor_visual;
pub mod main_menu_shell_chrome;
pub(crate) mod model_draw;
pub(crate) mod movie_backdrop;
pub mod native_surface_format;
pub mod native_z;
pub mod overlay_assets;
pub mod overlay_atlas;
pub mod palette_light;
pub mod palette_textures;
pub(crate) mod picture_atlas;
pub(crate) mod picture_stream;
pub(crate) mod picture_zoom;
pub mod pixel_fx_sparkles;
pub mod radar;
pub(crate) mod radial_indicator;
pub(crate) mod radiation_beam;
pub(crate) mod retained_hud;
pub(crate) mod scaled_copy;
pub(crate) mod screen_presentation;
pub mod screenshot;
pub mod selection_overlay;
pub mod shell_paint;
pub mod shell_surface_present;
pub mod shell_text;
pub mod shell_text_reveal;
pub mod shell_transition_pass;
pub(crate) mod shell_ui_style_assets;
pub mod shroud_buffer;
#[cfg(all(test, tests_render_s_z))]
mod shroud_gpu_tests;
pub mod sidebar_cameo_atlas;
pub mod sidebar_chrome;
pub mod sidebar_smoothing;
pub mod sidebar_text;
pub(crate) mod sinking;
pub mod skirmish_shell_chrome;
pub mod smudge;
pub(crate) mod snapshot;
pub mod sprite_atlas;
// Browser build only: what the sprite atlas renders up front; host tests
// compile it for its own tests.
#[cfg(any(
    test,
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[cfg_attr(
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
    allow(dead_code)
)]
pub(crate) mod sprite_atlas_demand;
pub(crate) mod surface_line;
#[cfg(feature = "phobos")]
pub mod sw_sidebar_art;
pub mod tactical_compat;
pub mod tactical_draw_plan;
pub(crate) mod tactical_shader;
pub(crate) mod terrain_draw;
#[cfg(test)] // shared by test groups
pub(crate) mod terrain_draw_gpu_tests;
pub mod terrain_instances;
pub(crate) mod text_audit;
pub mod text_engine;
pub mod tile_atlas;
pub(crate) mod ui_pictures;
pub(crate) mod uniform_windows;
pub mod unit_atlas;
pub mod unit_pose_cache;
pub(crate) mod unit_shadow;
pub mod upscale_pass;
pub(crate) mod voxel_gpu;
pub mod voxel_image_cache;
#[cfg(all(test, tests_render_s_z))]
mod voxel_parity_tests;
pub mod vxl_normals;
pub mod vxl_raster;
pub mod wave_geometry;
pub(crate) mod webgl;
pub mod xbr;
pub(crate) mod zshape_skips;

#[cfg(all(test, tests_render_s_z))]
mod sidebar_gpu_tests;
#[cfg(all(test, tests_render_s_z))]
mod smooth_chrome_gpu_tests;
#[cfg(all(test, tests_render_s_z))]
mod ui_pictures_gpu_tests;
