//! The rules' tests that run against the engine above them: they load a
//! stock Battle map, drive the simulation or read the skirmish modes, so
//! they build in this crate rather than in `vera20k-rules`. Each says which
//! rules module it tests.

mod absorber_pip_tests;
mod airstrike_tests;
mod ammo_pip_tests;
mod area_guard_tests;
mod ares_gunner_tests;
mod art_data_tests;
mod building_extra_power_tests;
mod building_pip_tests;
mod building_rubble_tests;
mod campaign_start_tests;
mod command_bar_sound_rules_tests;
mod control_line_rules_tests;
mod deploy_voice_tests;
mod disk_laser_tests;
mod effect_asset_catalog_tests;
mod foundation_custom_tests;
mod gattling_type_tests;
mod global_promotion_tests;
mod gunner_turret_rules_tests;
mod infantry_infiltration_tests;
mod infantry_pip_tests;
mod kratos_switch_tests;
mod mirage_disguise_tests;
mod move_sound_tests;
mod multiplayer_rules_tests;
mod native_processing_tests;
mod native_type_reader_tests;
mod npatch_switch_tests;
mod object_image_tests;
mod object_type_tests;
mod phobos_transport_tests;
mod planning_rules_tests;
mod process_owner_tests;
mod projectile_art_tests;
mod radial_indicator_tests;
mod recoil_tests;
mod retail_sources_tests;
mod room_inis_tests;
mod ruleset_sound_names_tests;
mod ruleset_tests;
mod selection_voice_tests;
mod shp_vehicle_sequence_tests;
mod sinking_sound_tests;
mod terrain_asset_catalog_tests;
mod terrain_object_type_tests;
mod vehicle_speed_type_tests;
mod weapon_speed_tests;
mod weapon_type_tests;
