//! Conversions of every older player-save layout, by what they cover.

use super::history::{can_hold, ends, layouts};
use super::*;
use crate::sim::world::Simulation;

mod history;
mod rules;
mod world;

// The writers these tests convert from, by what each added last.
const V0_4_0: u32 = 0x9BB2_0D64;
const HELD_IMAGES: u32 = 0xAA20_1352;
const DRIVER_POLICY: u32 = 0xD5A9_6CCA;
const NO_HARVESTER_AUTO_ATTACK: u32 = 0xD9EF_86C1;
const V0_4_4: u32 = 0xD745_1610;
const NPATCH_SENSOR_DEPOSIT: u32 = 0xC2DC_4080;
const VERA_AI_PROFILE: u32 = 0xE1C5_4EBA;
const BUNKER_AIR: u32 = 0xC85F_82C5;
const PHOBOS_INPUTS: u32 = 0xC6F9_1C13;
const NPATCH_SIDE_FEATURES: u32 = 0xE1B2_6E8B;
const COMMANDER_FACTORY_ORDERS: u32 = 0xCBE3_C4AD;
const COMMANDER_ORDERS_AND_NPATCH_SIDES: u32 = 0x9528_E5DF;
const RA2_BASE_DEFENSE: u32 = 0xB7E1_5F39;
const NPATCH_MANAGER_STORES: u32 = 0xA98C_3390;
const DERELICT_POWER_LATCH: u32 = 0xDF56_0DF7;
const DERELICT_MANAGER_STORES: u32 = 0xE4D8_B70C;
const RA2_BASE_DEFENSE_AND_MANAGER_STORES: u32 = 0xAF52_7369;
const PHOBOS_AIRSTRIKE_MARKER: u32 = 0xFA6F_5E61;
const PHOBOS_ALTERNATE_FLH: u32 = 0x9F61_3D16;
const RADIATION_SITE_IDS: u32 = 0x914E_4CE9;
const PHOBOS_OBJECT_STATE: u32 = 0x84A0_D500;
const PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES: u32 = 0xB868_EF26;
const PHOBOS_SIDEBAR_COLLAPSE: u32 = 0xE0D6_64DC;
const BOT_SEATS: u32 = 0xDFF2_CD6E;
/// Phobos' insignia keys, the last writer before the jumpjet-climb keys.
const CUSTOM_INSIGNIA: u32 = 0xF14A_5A5B;
const PHOBOS_SHIELDS: u32 = 0xDCC4_2271;
const PHOBOS_ORE_SPAWNERS: u32 = 0xCD11_912E;
const PHOBOS_JUMPJET_CLIMB: u32 = 0xF7DB_4561;
const PHOBOS_FALLING_DAMAGE: u32 = 0xF101_8E42;
const PHOBOS_ORE_GATHERING: u32 = 0x9991_E97E;
const PHOBOS_ALTERNATE_FLH_PORTS: u32 = 0xCFD7_1875;
const PHOBOS_HEAL_BASE_NO_SCATTER: u32 = 0xE73C_0D54;
const PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE: u32 = 0x84E5_8A65;
const PHOBOS_TEAM_CONSIDERED_AS: u32 = 0xE803_4946;
const PHOBOS_TIMER_BLINK_COLOR: u32 = 0xC63F_75CC;
const PHOBOS_PRONE_SPEED_AND_LAND_ONLY: u32 = 0xEF9A_0D92;
const PHOBOS_DESTROY_ANIM_AND_DEATH_FACTS: u32 = 0xA024_1FB6;
const PHOBOS_TEAM_WAIT_AND_FORCE: u32 = 0xE22F_31C7;
const PHOBOS_DEPLOY_DIRECTION: u32 = 0x834E_7BFD;
const ASTAR_CORRIDOR: u32 = 0xCC11_C32D;
const MOVE_TOGETHER: u32 = 0xBDCF_5E7F;
const ADAPTIVE_COMMANDER: u32 = 0xA4AA_8C96;
const AI_BUILDING_QUEUE: u32 = 0x9B31_5227;
const V0_5_0: u32 = 0xDAF7_AA05;
const PHOBOS_CHRONO_TELEPORT: u32 = 0xCC17_05D7;
const PHOBOS_FACTORY_RESTRICTIONS: u32 = 0x954F_3458;
const OVERLAY_IDS_ABOVE_A_BYTE: u32 = 0x8552_7908;
const PHOBOS_TERRAIN_RADAR_COLOR: u32 = 0x83E4_6828;
const VERA_TEAM_COMMAND: u32 = 0xE3FE_9F4A;
const PHOBOS_DROP_POD: u32 = 0xA9AA_2420;
const PHOBOS_WEAPON_FIRING: u32 = 0xE1DC_533C;
const KRATOS_ANIM_DAMAGE: u32 = 0xF6CB_DF0F;
const PHOBOS_PARASITE: u32 = 0xEABF_04B5;
const PHOBOS_JUMPJET_OVERRIDES: u32 = 0xEE1D_A9BB;
const PHOBOS_MIND_CONTROL_THREAT_DELAY: u32 = 0x9D4F_5675;
const PHOBOS_ANIM_WEAPON_ATTACH: u32 = 0xAD35_9A08;
const PHOBOS_ANIM_CRATER_DETACHED_REPORT: u32 = 0xE42D_2EFF;
const PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED: u32 = 0xB77B_FB4D;
const PHOBOS_SHIELD_TRANSFER_STATE: u32 = 0xECAC_4C4A;

/// `Option::None`, `false` and an empty count's first byte.
const NONE_OPTION: &[u8] = &[0];
const EMPTY_MAP: &[u8] = &[0; 8];
/// An unstarted `CdTimer`: start -1, time left 0.
const UNSTARTED_TIMER: &[u8] = &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0];
/// No last shot and no credits owed.
const GRINDING_WEAPON_ZERO: &[u8] = &[0; 12];
/// Four empty weed-storage slots.
const EMPTY_WEED_STORAGE: &[u8] = &[0; 32];
/// No parasite keys read, with infantry culling at its default.
const PARASITE_DEFAULT_READ: &[u8] = &[0, 0, 8, 0];
/// Nine unset jumpjet overrides.
const JUMPJET_DEFAULT_READ: &[u8] = &[0; 9];
/// An unreached Phobos `InitialStrength` pass: Strength 0, no value and no
/// section reached.
const PHOBOS_INITIAL_STRENGTH_DEFAULT_READ: &[u8] = &[0; 6];
/// The stock timer blink scheme, 5.
const TIMER_BLINK_COLOR_FIVE: &[u8] = &[5, 0, 0, 0];
/// The stock missing-cameo name, `XXICON.SHP`, behind its length.
const MISSING_CAMEO_DEFAULT: &[u8] = b"\x0a\0\0\0\0\0\0\0XXICON.SHP";
const VEHICLE_CAP_FIFTY: &[u8] = &[50, 0, 0, 0];
const CREDITS_THRESHOLD_1500: &[u8] = &[0xDC, 0x05, 0, 0];
const HEAL_BASE_NO_SCATTER_ABSENT: &[u8] = &[0];

/// Whether a save with `previous` lacks struct `owner`'s `field`.
fn lacks(previous: &save_codec::PreviousLayout, owner: &str, field: &str) -> bool {
    previous
        .absent_fields
        .iter()
        .any(|&(name, fields)| name == owner && fields.contains(&field))
}

/// The bytes such a save reads for an absent field, where they are not zero.
fn fill(previous: &save_codec::PreviousLayout, owner: &str, field: &str) -> Option<&'static [u8]> {
    previous
        .absent_fills
        .iter()
        .find_map(|&(name, filled, bytes)| (name == owner && filled == field).then_some(bytes))
}
