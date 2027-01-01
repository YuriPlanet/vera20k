//! Shared utilities used across the engine.
//!
//! Contains helpers that don't belong to any specific game module:
//! config loading, fixed-point math wrappers, color conversion, rectangles.
//!
//! ## Dependency rules
//! - util/ has NO dependencies on other game modules.
//! - Any module may depend on util/.

/// Stack size shared by the native game and simulation worker threads.
pub const GAME_STACK_BYTES: usize = 8 << 20;

pub mod android_autofill;
pub mod android_credentials;
pub mod android_editable;
pub mod android_ime;
pub mod android_memory;
#[cfg(target_os = "android")]
pub mod app_icon;
pub mod archive_names;
pub mod ares_launch;
pub mod base64;
pub mod bit_span;
pub mod case_insensitive_path;
pub mod config;
pub mod content_crypt;
pub mod crash;
pub mod device_identity;
pub mod diagnostics;
pub mod direction;
pub mod direction_tables;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub mod discord_ipc;
pub mod display_insets;
pub mod extension_setting;
pub mod fixed_math;
pub mod flh_transform;
pub mod fnv;
pub mod folder_picker;
pub mod gzip;
pub mod import_status;
pub mod ini_roots;
pub mod ini_writer;
pub mod input_device;
pub mod kratos_launch;
#[cfg(target_os = "android")]
pub mod lan_network;
pub mod launch_ticket;
pub mod lcw;
pub mod legacy_crt_rng;
pub mod lepton;
pub mod logging;
pub mod lookup_hash;
pub mod lzo;
pub mod match_exit;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub mod match_rejoin;
pub mod mod_actions;
pub mod mod_library;
pub mod mod_package;
pub mod multi_mod_manifest;
pub mod native_ballistics;
pub mod native_color;
pub mod native_coord;
pub mod native_heap;
pub mod native_quaternion;
pub mod native_random;
pub mod native_string;
pub mod native_trig;
pub mod native_x87;
pub mod npatch_launch;
pub mod observability;
pub mod phobos_launch;
pub mod pixel_conversion;
pub mod platform_dir;
pub mod play_profiles;
pub mod prefetch;
pub mod ra2_launch;
pub mod read_helpers;
pub mod rect;
pub mod retail_pointer_sort;
pub mod retail_trig;
pub mod save_codec;
pub mod sha1;
pub mod sha256;
pub mod single_instance;
pub mod small_ids;
pub mod sparse;
pub mod synced;
pub mod transfer_digest;
pub mod version;
// Portable state hashing; `rules` and `sim` both fold identities through it.
pub mod state_hasher;
// pub mod color;

pub mod native_file_time;

pub mod native_file_name;

pub mod native_affine;
pub mod voxel_pose;
pub mod voxel_slope;

// Platform services retain the standard-library types on native targets.
pub mod file_system;
pub mod mappic;
pub mod sync;
pub mod thread_stack;
pub mod time;

pub mod debug_checks;

// Fixture files that library tests read from the checkout; other crates'
// tests reach them through the `test-support` feature.
#[cfg(any(test, feature = "test-support"))]
pub mod test_fixture;
