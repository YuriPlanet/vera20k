//! Map loading, terrain, tile system, and theater management.
//!
//! RA2 maps are INI files with binary-encoded sections:
//! - [Map] — metadata (size, theater name)
//! - [IsoMapPack5] — base64-encoded terrain tile data
//! - [OverlayDataPack] — base64-encoded overlay data (ore, gems, walls)
//! - [Structures] / [Units] / [Infantry] — entity placements
//!
//! Each map specifies a theater (temperate, snow, urban, etc.) which determines
//! which terrain tileset (.tmp files) and palette to use.
//!
//! ## Dependency rules
//! - map/ depends on: assets/ (reads .tmp terrain tiles), rules/ (terrain type definitions),
//!   and the neutral Layer-0 `vera20k-values` vocabulary
//! - map/ does NOT depend on: sim/, render/, ui/, audio/, net/
//! - trigger_runtime (runtime evaluation) lives in sim/ — map/ only holds static definitions

pub mod actions;
pub mod authored_overlay;
pub mod basic;
pub mod bridge_facts;
pub mod bridge_pavement;
pub mod bridge_rim_tiles;
pub mod bridge_spans;
pub mod campaign_manifest;
pub mod cell_index;
mod cell_text;
pub mod construction_trace;
pub mod corner_heights;
pub mod default_dropship;
pub mod scenario_menu;
pub mod scenario_sources;
pub mod skirmish_scenarios;
pub mod source;
pub mod entities;
pub mod events;
// Wasm extension modules embedded in a map (RFC 0001).
pub mod ext_module_pack;
pub mod houses;
pub mod installed;
pub mod iso_tile_flood;
pub mod lat;
pub mod lighting;
pub mod map_export;
pub mod map_file;
pub mod overlay;
pub mod overlay_mark;
pub mod packed;
pub mod playfield;
pub mod preview;
pub mod ranking;
pub mod resolved_terrain;
mod retail_asset_fixes;
pub mod rmg;
pub mod tags;
pub mod terrain;
pub mod theater;
pub mod tiberium_cell;
pub mod tile_variant_selector;
pub mod triggers;
pub mod tube_facts;
pub mod tubes;
pub mod variable_names;
pub mod waypoints;
pub mod zone_build;

// Keep the map API for callers that previously read slope matrices here.
pub use crate::util::{voxel_pose, voxel_slope};
