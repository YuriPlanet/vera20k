//! Instance builders — per-frame SpriteInstance generation for entities and overlays.
//!
//! Split into sub-modules for the 600-line file limit.
//! This facade re-exports all public items so external consumers
//! can continue using `crate::app::presentation::instances::*`.
//!
//! ## Sub-modules
//! - `helpers` — depth sorting, visibility checks
//! - `units` — voxel unit instance generation (turrets, harvest overlays)
//! - `shp` — SHP building/infantry instances (building anims, bibs)
//! - `overlays` — map overlays, AnimClass objects, fog snapshots
//! - `cell_bodies` — the one native sweep order for every overlay body
//! - `voxel_anims` — VoxelAnimClass debris (tumbling VXL pieces)
//! - `model_art` — declared `Model=` building guns, projectiles and debris
//! - `hd_units` — HD art's pictures in place of voxel units
//! - `tether_redraw` — an unloading building's redraw of its tethered contacts
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

mod effect_sight;
pub(crate) use effect_sight::MatchEffectSight;
mod helpers;
pub(crate) use helpers::*;
#[cfg(any(test, feature = "test-support"))]
pub use helpers::tactical_entity_encounter_order;
pub use helpers::{
    drawn_type_uses_voxel, tactical_band_preflight_entity_encounter_order,
    tactical_screen_entity_encounter_order,
};
mod anim_draw;
#[cfg(all(test, tests_app_presentation_instances))]
mod anim_translucency_tests;
pub(crate) mod foot_depth;
#[cfg(all(test, tests_app_presentation_instances))]
mod parachute_scene_tests;

mod units;
pub(crate) use units::*;
pub use units::{build_unit_instances, drawn_model_id};

mod model_units;
pub(crate) use model_units::begin_model_frame;

mod model_art;

mod hd_units;
pub(crate) use hd_units::load_hd_voxels;

mod shp;
pub(crate) use shp::*;
pub use shp::resolve_object_shp_frame;

mod overlays;
pub(crate) use overlays::*;

mod fogged;
pub(crate) use fogged::build_fogged_instances;

mod cell_bodies;
pub(crate) use cell_bodies::*;

mod projectiles;
pub(crate) use projectiles::*;

mod particles;
#[cfg(feature = "perf")]
pub(crate) use particles::ParticleBuildStats;
pub use particles::ParticleDrawObservation;

mod voxel_anims;
pub(crate) use voxel_anims::*;

mod tether_redraw;
pub(crate) use tether_redraw::*;

pub mod bridges;
