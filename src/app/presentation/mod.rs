//! Presentation owner (F12): the in-game render pipeline, per-entity instance
//! builders, sidebar rendering, building/fire/light/chute animation runtimes,
//! UI overlays, selection brackets, target lines, and the overlay render index.

pub(crate) mod airstrike_lines;
pub mod ares_tactical_text;
pub mod beacon_labels;
pub mod building_anim;
pub(crate) mod build_perimeter;
pub(crate) mod chat_box_render;
pub mod combat_lights;
pub(crate) mod control_links;
pub mod detail;
pub(crate) mod digital_display;
pub mod display_members;
pub mod electric_bolts;
pub mod entity_atlases;
pub(crate) mod field_parts;
pub(crate) mod health_templates;
pub mod layout_parts;
pub(crate) mod picture_hud;
pub(crate) mod text_hud;
pub mod player_layout;
pub(crate) mod fire_effects;
pub mod flying_credits;
mod fog_memory;
pub mod frame;
pub mod frame_cache;
pub(crate) mod frame_scene;
pub mod house_ui;
pub mod instances;
pub(crate) mod ion_blasts;
pub(crate) mod kratos_damage_text;
pub(crate) mod kratos_health_text;
pub mod lasers;
pub mod laser_trails;
pub mod left_sw_bar;
pub mod line_trails;
pub(crate) mod messages_render;
pub(crate) mod observer_strip;
pub mod outcome_banner;
pub mod overlay_index;
pub mod per_factory_bar;
#[cfg_attr(
    not(target_os = "android"),
    expect(dead_code, reason = "only the Android touch HUD and the Phobos placement ghost use it")
)]
pub(crate) mod placement_geometry;
pub(crate) mod placement_preview;
pub(crate) mod radial_indicators;
pub mod radar_coverage;
pub mod radiation_beams;
pub mod render;
pub mod render_pose;
pub mod screen_shake;
pub(crate) mod selection_brackets;
pub mod sidebar_actions;
pub mod sidebar_build;
pub mod sidebar_gadgets;
pub mod sidebar_render;
pub use vera20k_app_leaf::app::presentation::sidebar_surface;
pub(crate) mod sidebar_text;
pub mod state;
pub mod teammate_cursor_marks;
pub mod state_owners;
pub mod sw_sidebar;
pub(crate) mod sw_sidebar_build;
pub mod super_timer_groups;
pub mod super_timers;
pub mod tactical_composite;
pub mod talk_bubble;
pub mod target_lines;
pub mod ui_overlays;
pub mod unit_motion;
pub mod unit_panel;
/// Upgrade symbols under units and the pop-up of a gain.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub mod upgrade_icons;
pub mod window_ui;
pub mod world;

#[cfg(all(test, any(tests_app_presentation, tests_app_presentation_render)))]
mod passenger_pip_tests;

#[cfg(all(test, tests_app_presentation))]
mod ammo_pip_tests;

#[cfg(all(test, tests_app_presentation))]
mod spawn_pip_tests;

#[cfg(all(test, tests_app_presentation_render))]
mod renderer_tests;

#[cfg(all(test, tests_app_presentation))]
mod absorber_pip_tests;

pub mod lighting;

#[cfg(all(test, tests_app_presentation))]
mod lighting_gpu_tests;

#[cfg(all(test, tests_app_presentation))]
mod placement_preview_tests;
