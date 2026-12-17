//! Conversions of every older player-save layout, by what they cover.

use super::writer_lists::*;
use super::*;
use crate::sim::world::Simulation;

mod rules;
mod world;
mod writer_lists;

const SHIELD_FIELDS: (&str, &[&str]) = (
    "ShieldState",
    &[
        "respawn_modifier",
        "self_healing_modifier",
        "idle_anim",
        "idle_anim_name",
    ],
);

const SHIELD_TIMER_FIELDS: (&str, &[&str]) = (
    "ShieldTimers",
    &["self_healing_wh_modifier", "respawn_wh_modifier"],
);

/// `fields` followed by the groups later writers added, so a test names
/// only the fields the writer under test itself missed.
fn then_weapon_firing(
    fields: &[(&'static str, &'static [&'static str])],
) -> Vec<(&'static str, &'static [&'static str])> {
    then_drop_pod(fields)
        .into_iter()
        .chain([
            CHARGE_TURRET_TIMER_FIELD,
            SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
            ANIM_FIRING_ANIM_FIELD,
            SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
            WARHEAD_ANIM_RUNTIME_FIELD,
            ANIM_KRATOS_DAMAGE_FIELDS,
            PROCESSED_TYPE_WARHEAD_PARASITE,
            NATIVE_RULES_PARASITE_FIELDS,
            PROCESSED_TYPE_WARHEAD_JUMPJET,
            ANIM_PHOBOS_ATTACH_FIELDS,
            MIND_CONTROL_THREAT_FRAME_FIELD,
            ANIM_DETACHED_REPORT_FIELD,
            SHIELD_ATTACHED_FIELD,
            SELDOM_SAVED_SHIELD_FIELD,
            KRATOS_AIRCRAFT_ATTITUDE_FIELD,
        ])
        .collect()
}

fn then_drop_pod(
    fields: &[(&'static str, &'static [&'static str])],
) -> Vec<(&'static str, &'static [&'static str])> {
    then_team_command(fields)
        .into_iter()
        .chain([
            DROP_POD_START_FRAME_FIELD,
            PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
        ])
        .collect()
}

fn then_team_command(
    fields: &[(&'static str, &'static [&'static str])],
) -> Vec<(&'static str, &'static [&'static str])> {
    then_radar_color(fields)
        .into_iter()
        .chain([COMMANDER_TEAM_FIELD])
        .collect()
}

fn then_radar_color(
    fields: &[(&'static str, &'static [&'static str])],
) -> Vec<(&'static str, &'static [&'static str])> {
    then_factory_restrictions(fields)
        .into_iter()
        .chain([
            TERRAIN_MINIMAP_COLOR_TYPE,
            TERRAIN_MINIMAP_COLOR_READ,
            TERRAIN_MINIMAP_COLOR_OBJECT,
            TERRAIN_MINIMAP_COLOR_CELL,
        ])
        .collect()
}

fn then_factory_restrictions(
    fields: &[(&'static str, &'static [&'static str])],
) -> Vec<(&'static str, &'static [&'static str])> {
    [
        EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
        NON_MFB_FACTORIES_FIELD,
        PLANT_RESTRICTIONS_FIELD,
        RESTRICTED_PLANTS_FIELD,
    ]
    .into_iter()
    .chain(then_terrain_objects(fields))
    .collect()
}

fn then_terrain_objects(
    fields: &[(&'static str, &'static [&'static str])],
) -> Vec<(&'static str, &'static [&'static str])> {
    fields
        .iter()
        .copied()
        .chain([
            TERRAIN_OBJECT_TYPE_KEYS,
            TERRAIN_READ_KEYS,
            TERRAIN_OBJECT_CRUMBLING,
            OVERLAY_HIGH_FIELD,
            HELD_ROUTINES,
        ])
        .collect()
}
