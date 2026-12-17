//! Read the three local column-store writers. Keep the released save
//! format on disk, including all of its existing migration paths.

use super::migration::CONVERTED_RULES_HASH;
use super::{GameSnapshot, SNAPSHOT_ENVELOPE_VERSION, SnapshotError, save_codec, snapshot_layout};

/// The first epoch-3 writer. It stored the same dense entity state, but
/// predates corridor orders and several optional Phobos fields. A native
/// read can supply their defaults without rewriting the user's save.
pub(super) const INITIAL_EPOCH_3: u32 = 0xeb08_c6fb;

/// The writer with approach and arrival orders, before voluntary pacing.
pub(super) const BEFORE_PACING: u32 = 0xbdd4_9946;

/// The coordinated movement writer predates the optional adaptive AI state.
pub(super) const BEFORE_ADAPTIVE: u32 = 0x83c8d9ba;

pub(super) fn accepts(version: u32, layout: u32) -> bool {
    version == 3 && matches!(layout, INITIAL_EPOCH_3 | BEFORE_PACING | BEFORE_ADAPTIVE)
}

pub(super) fn decode(bytes: &[u8], source: u32) -> Result<GameSnapshot, SnapshotError> {
    let Some(layout) = layout(source) else {
        return Err(SnapshotError::LayoutMismatch {
            expected: snapshot_layout(),
            found: source,
        });
    };
    let (mut snapshot, rest): (GameSnapshot, _) =
        crate::sim::game_entity::read_early_columns(|| {
            save_codec::deserialize_previous_with_removals(
                bytes,
                layout,
                &mut Vec::new(),
                &mut Vec::new(),
            )
        })?;
    if !rest.is_empty() {
        return Err(save_codec::Error::Custom("trailing bytes in epoch-3 save".into()).into());
    }
    snapshot.envelope_version = SNAPSHOT_ENVELOPE_VERSION;
    snapshot.layout = snapshot_layout();
    // New type defaults and the newer corridor rules enter the rules digest.
    // Use the converted-save policy only after the audited layout decoded.
    snapshot.rules_hash = CONVERTED_RULES_HASH;
    Ok(snapshot)
}

/// What a column writer's saves lack, or `None` for any other layout.
fn layout(source: u32) -> Option<save_codec::PreviousLayout> {
    let mut layout = match source {
        INITIAL_EPOCH_3 => initial_layout(),
        BEFORE_ADAPTIVE => save_codec::PreviousLayout {
            absent_fields: &[],
            common_absent_fields: &[],
            always_absent_fields: &[
                super::migration::HELD_ROUTINES,
                super::migration::EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                super::migration::NON_MFB_FACTORIES_FIELD,
                super::migration::PLANT_RESTRICTIONS_FIELD,
                super::migration::RESTRICTED_PLANTS_FIELD,
                super::migration::WARP_IN_EXTRA_DELAY_FIELD,
                super::migration::AI_BUILDING_QUEUE_FIELDS,
                super::migration::GRINDING_WEAPON_FIELD,
                super::migration::OVERLAY_HIGH_FIELD,
                ("TerrainObjectType", &["minimap_color"]),
                ("TerrainTypeReadState", &["minimap_color"]),
                ("TerrainObjectState", &["minimap_color"]),
                ("ResolvedTerrainCell", &["terrain_object_minimap_color"]),
                super::migration::COMMANDER_TEAM_FIELD,
                super::migration::DROP_POD_START_FRAME_FIELD,
                super::migration::PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                super::migration::CHARGE_TURRET_TIMER_FIELD,
                super::migration::SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                super::migration::ANIM_FIRING_ANIM_FIELD,
                super::migration::SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                super::migration::WARHEAD_ANIM_RUNTIME_FIELD,
                super::migration::ANIM_KRATOS_DAMAGE_FIELDS,
                super::migration::PROCESSED_TYPE_WARHEAD_PARASITE,
                super::migration::NATIVE_RULES_PARASITE_FIELDS,
                super::migration::PROCESSED_TYPE_WARHEAD_JUMPJET,
                super::migration::MIND_CONTROL_THREAT_FRAME_FIELD,
                super::migration::KRATOS_AIRCRAFT_ATTITUDE_FIELD,
                super::migration::ANIM_DETACHED_REPORT_FIELD,
                super::migration::SHIELD_ATTACHED_FIELD,
                super::migration::SELDOM_SAVED_SHIELD_FIELD,
            ],
            absent_fills: &[
                (
                    "TurretSelection",
                    "charge_turret_timer",
                    &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0],
                ),
                ("BuildingPart", "grinding_weapon", &[0; 12]),
                (
                    "Seldom",
                    "wh_anim_remaining_creation_interval",
                    &[0, 0, 0, 0],
                ),
                ("Simulation", "warhead_anim_runtime", &[0; 8]),
                (
                    "AnimObject",
                    "kratos_damage_timer",
                    &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0],
                ),
                (
                    "ProcessedType",
                    "warhead_parasite",
                    super::migration::PARASITE_DEFAULT_READ,
                ),
                (
                    "ProcessedType",
                    "warhead_jumpjet",
                    super::migration::JUMPJET_DEFAULT_READ,
                ),
                ("AnimTypeReferences", "detached_report", &[0]),
                (
                    "ShieldState",
                    "attached",
                    super::migration::SHIELD_ATTACHED_LEGACY,
                ),
                ("Seldom", "saved_shield", super::migration::NONE_OPTION),
            ],
            removed_fields: &[],
            absent_variants: &[],
        },
        BEFORE_PACING => save_codec::PreviousLayout {
            absent_fields: &[("PathBatch", &["paced"])],
            common_absent_fields: &[],
            always_absent_fields: &[
                super::migration::HELD_ROUTINES,
                super::migration::EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                super::migration::NON_MFB_FACTORIES_FIELD,
                super::migration::PLANT_RESTRICTIONS_FIELD,
                super::migration::RESTRICTED_PLANTS_FIELD,
                super::migration::WARP_IN_EXTRA_DELAY_FIELD,
                super::migration::AI_BUILDING_QUEUE_FIELDS,
                super::migration::GRINDING_WEAPON_FIELD,
                super::migration::OVERLAY_HIGH_FIELD,
                ("TerrainObjectType", &["minimap_color"]),
                ("TerrainTypeReadState", &["minimap_color"]),
                ("TerrainObjectState", &["minimap_color"]),
                ("ResolvedTerrainCell", &["terrain_object_minimap_color"]),
                super::migration::COMMANDER_TEAM_FIELD,
                super::migration::DROP_POD_START_FRAME_FIELD,
                super::migration::PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                super::migration::CHARGE_TURRET_TIMER_FIELD,
                super::migration::SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                super::migration::ANIM_FIRING_ANIM_FIELD,
                super::migration::SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                super::migration::WARHEAD_ANIM_RUNTIME_FIELD,
                super::migration::ANIM_KRATOS_DAMAGE_FIELDS,
                super::migration::PROCESSED_TYPE_WARHEAD_PARASITE,
                super::migration::NATIVE_RULES_PARASITE_FIELDS,
                super::migration::PROCESSED_TYPE_WARHEAD_JUMPJET,
                super::migration::MIND_CONTROL_THREAT_FRAME_FIELD,
                super::migration::KRATOS_AIRCRAFT_ATTITUDE_FIELD,
                super::migration::ANIM_DETACHED_REPORT_FIELD,
                super::migration::SHIELD_ATTACHED_FIELD,
                super::migration::SELDOM_SAVED_SHIELD_FIELD,
            ],
            absent_fills: &[
                ("PathBatch", "paced", &[0; 8]),
                ("BuildingPart", "grinding_weapon", &[0; 12]),
                (
                    "Seldom",
                    "wh_anim_remaining_creation_interval",
                    &[0, 0, 0, 0],
                ),
                ("Simulation", "warhead_anim_runtime", &[0; 8]),
                (
                    "TurretSelection",
                    "charge_turret_timer",
                    &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0],
                ),
                (
                    "AnimObject",
                    "kratos_damage_timer",
                    &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0],
                ),
                (
                    "ProcessedType",
                    "warhead_parasite",
                    super::migration::PARASITE_DEFAULT_READ,
                ),
                (
                    "ProcessedType",
                    "warhead_jumpjet",
                    super::migration::JUMPJET_DEFAULT_READ,
                ),
                ("AnimTypeReferences", "detached_report", &[0]),
                (
                    "ShieldState",
                    "attached",
                    super::migration::SHIELD_ATTACHED_LEGACY,
                ),
                ("Seldom", "saved_shield", super::migration::NONE_OPTION),
            ],
            removed_fields: &[],
            absent_variants: &[],
        },
        _ => return None,
    };
    // Older commanders keep their original profile and have no strategy.
    layout.common_absent_fields = &[
        ("ArmyState", &["strategy"]),
        ("HouseState", &["command_driven", "driver_policy"]),
        ("ChronoWarp", &["warped_out"]),
        // The early writer stored this beside the last shot.
        ("Seldom", &["rearm_timer"]),
    ];
    layout.absent_variants = &[("AiProfile", "Adaptive")];
    Some(layout)
}

fn initial_layout() -> save_codec::PreviousLayout {
    save_codec::PreviousLayout {
        absent_fields: &[
            (
                "NativeRulesRegistryState",
                &["rules_timer_blink_color_scheme"],
            ),
            ("InfantryArt", &["secondary_fire_sequence_land_only"]),
            ("GameEntity", &["keep_target_on_move"]),
            (
                "TechnoTypeReferences",
                &[
                    "destroy_anim_random",
                    "deploying_anims",
                    "deploying_anim_keep_unit_visible",
                    "deploying_anim_reverse_for_undeploy",
                    "deploying_anim_use_unit_drawer",
                    "deploying_anim_allow_any_direction",
                    "deploy_dir",
                    "is_simple_deployer_consider_pathfinding",
                    "is_simple_deployer_disallowed_land_types",
                ],
            ),
            ("PathBatch", &["arrivals", "paced", "files"]),
        ],
        common_absent_fields: &[],
        always_absent_fields: &[
            super::migration::HELD_ROUTINES,
            super::migration::EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
            super::migration::NON_MFB_FACTORIES_FIELD,
            super::migration::PLANT_RESTRICTIONS_FIELD,
            super::migration::RESTRICTED_PLANTS_FIELD,
            super::migration::WARP_IN_EXTRA_DELAY_FIELD,
            super::migration::AI_BUILDING_QUEUE_FIELDS,
            super::migration::GRINDING_WEAPON_FIELD,
            super::migration::OVERLAY_HIGH_FIELD,
            ("TerrainObjectType", &["minimap_color"]),
            ("TerrainTypeReadState", &["minimap_color"]),
            ("TerrainObjectState", &["minimap_color"]),
            ("ResolvedTerrainCell", &["terrain_object_minimap_color"]),
            super::migration::COMMANDER_TEAM_FIELD,
            super::migration::DROP_POD_START_FRAME_FIELD,
            super::migration::PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
            super::migration::CHARGE_TURRET_TIMER_FIELD,
            super::migration::SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
            super::migration::ANIM_FIRING_ANIM_FIELD,
            super::migration::SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
            super::migration::WARHEAD_ANIM_RUNTIME_FIELD,
            super::migration::ANIM_KRATOS_DAMAGE_FIELDS,
            super::migration::PROCESSED_TYPE_WARHEAD_PARASITE,
            super::migration::NATIVE_RULES_PARASITE_FIELDS,
            super::migration::PROCESSED_TYPE_WARHEAD_JUMPJET,
            super::migration::MIND_CONTROL_THREAT_FRAME_FIELD,
            super::migration::KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            super::migration::ANIM_DETACHED_REPORT_FIELD,
            super::migration::SHIELD_ATTACHED_FIELD,
            super::migration::SELDOM_SAVED_SHIELD_FIELD,
        ],
        absent_fills: &[
            (
                "TurretSelection",
                "charge_turret_timer",
                &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0],
            ),
            (
                "NativeRulesRegistryState",
                "rules_timer_blink_color_scheme",
                &[5, 0, 0, 0],
            ),
            ("PathBatch", "arrivals", &[0; 8]),
            ("PathBatch", "paced", &[0; 8]),
            ("PathBatch", "files", &[0; 8]),
            ("BuildingPart", "grinding_weapon", &[0; 12]),
            (
                "Seldom",
                "wh_anim_remaining_creation_interval",
                &[0, 0, 0, 0],
            ),
            ("Simulation", "warhead_anim_runtime", &[0; 8]),
            (
                "AnimObject",
                "kratos_damage_timer",
                &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0],
            ),
            (
                "ProcessedType",
                "warhead_parasite",
                super::migration::PARASITE_DEFAULT_READ,
            ),
            (
                "ProcessedType",
                "warhead_jumpjet",
                super::migration::JUMPJET_DEFAULT_READ,
            ),
            ("AnimTypeReferences", "detached_report", &[0]),
            (
                "ShieldState",
                "attached",
                super::migration::SHIELD_ATTACHED_LEGACY,
            ),
            ("Seldom", "saved_shield", super::migration::NONE_OPTION),
            (
                "TechnoTypeReferences",
                "deploying_anim_reverse_for_undeploy",
                &[1],
            ),
            (
                "TechnoTypeReferences",
                "deploying_anim_use_unit_drawer",
                &[1],
            ),
        ],
        removed_fields: &[],
        absent_variants: &[],
    }
}

/// The values the column format kept elsewhere or not at all, whatever the
/// released writers of the day stored. The early writer stored the rearm
/// timer beside the last shot.
#[cfg(all(test, tests_sim_snapshot))]
const COLUMN_ONLY: &[(&str, &[&str])] = &[
    ("HouseState", &["command_driven", "driver_policy"]),
    ("ChronoWarp", &["warped_out"]),
    ("Seldom", &["rearm_timer"]),
];

/// Values later released writers added that the hand-written lists for the
/// column writers never named, although no column writer stored them. They
/// stay unnamed so this build reads those saves exactly as the last one did:
/// a save holding a terrain type, a terrain object or an animation is read as
/// if it stored them, which it cannot survive.
#[cfg(all(test, tests_sim_snapshot))]
const UNLISTED: &[(&str, &[&str])] = &[
    ("TerrainTypeReadState", &["phobos_terrain_ext"]),
    (
        "TerrainAnimationState",
        &["animation_length", "has_damaged_frames"],
    ),
    (
        "TerrainObjectType",
        &[
            "is_passable",
            "can_be_built_on",
            "has_crumbling_frames",
            "crumbling_sound",
        ],
    ),
    (
        "TerrainTypeReadState",
        &["is_passable", "can_be_built_on", "has_crumbling_frames"],
    ),
    ("TerrainObjectState", &["crumbling", "passable"]),
    (
        "AnimObject",
        &["phobos_firepower_mult", "phobos_attached_position"],
    ),
];

/// What a column writer's saves lack, from the released writers' table: all
/// that the released writer of the same day lacked, and [`COLUMN_ONLY`].
#[cfg(all(test, tests_sim_snapshot))]
fn table_layout(source: u32) -> Option<save_codec::PreviousLayout> {
    use std::sync::OnceLock;

    static LACKS: [OnceLock<Vec<(&str, &[&str])>>; 3] = [const { OnceLock::new() }; 3];
    let (writer, same_day) = match source {
        INITIAL_EPOCH_3 => (0, super::migration::PHOBOS_TEAM_CONSIDERED_AS),
        BEFORE_PACING => (1, super::migration::ASTAR_CORRIDOR),
        BEFORE_ADAPTIVE => (2, super::migration::MOVE_TOGETHER),
        _ => return None,
    };
    let released = super::migration::derived_previous_layout(same_day)?;
    let lacks = LACKS[writer].get_or_init(|| {
        released
            .absent_fields
            .iter()
            .filter(|fields| !UNLISTED.contains(fields))
            .copied()
            .collect()
    });
    Some(save_codec::PreviousLayout {
        absent_fields: lacks,
        common_absent_fields: COLUMN_ONLY,
        always_absent_fields: &[],
        absent_fills: released.absent_fills,
        removed_fields: &[],
        // The one appended variant these saves have been checked against.
        absent_variants: &[("AiProfile", "Adaptive")],
    })
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn lacked(layout: &save_codec::PreviousLayout) -> BTreeSet<(&'static str, &'static str)> {
        layout
            .absent_fields
            .iter()
            .chain(layout.common_absent_fields)
            .chain(layout.always_absent_fields)
            .flat_map(|&(owner, fields)| fields.iter().map(move |&field| (owner, field)))
            .collect()
    }

    #[test]
    fn the_table_describes_the_column_writers_as_the_hand_written_lists_do() {
        for source in [INITIAL_EPOCH_3, BEFORE_PACING, BEFORE_ADAPTIVE] {
            let hand = layout(source).expect("a column writer");
            let table = table_layout(source).expect("a column writer");
            assert_eq!(lacked(&hand), lacked(&table), "{source:#010x}");
            // An absent field with no entry reads from zero bytes.
            for (owner, field) in lacked(&hand) {
                let fill = |layout: &save_codec::PreviousLayout| {
                    layout
                        .absent_fills
                        .iter()
                        .find(|&&(o, f, _)| (o, f) == (owner, field))
                        .map(|&(_, _, bytes)| bytes)
                };
                match (fill(&hand), fill(&table)) {
                    (Some(hand), Some(table)) => assert_eq!(hand, table, "{owner}.{field}"),
                    (None, Some(table)) => {
                        assert!(table.iter().all(|&byte| byte == 0), "{owner}.{field}")
                    }
                    (hand, None) => assert_eq!(hand, None, "{owner}.{field}"),
                }
            }
            assert_eq!(hand.removed_fields, table.removed_fields);
            assert_eq!(hand.absent_variants, table.absent_variants);
        }
        assert!(layout(0).is_none() && table_layout(0).is_none());
    }

    #[test]
    fn the_table_reads_both_frozen_column_saves_as_the_hand_written_lists_do() {
        crate::test_fixture::on_game_stack(|| {
            for name in ["m2-epoch3-skirmish", "m2-epoch3-corridor"] {
                let path = crate::test_fixture::checkout_root()
                    .join(format!("tools/save_compatibility/fixtures/{name}.sav"));
                let bytes = super::super::storage::decode(&std::fs::read(path).unwrap()).unwrap();
                let source = GameSnapshot::read_preamble(&bytes).unwrap().layout;
                let read = |layout| {
                    let mut missing = Vec::new();
                    let (_, rest): (GameSnapshot, _) =
                        crate::sim::game_entity::read_early_columns(|| {
                            save_codec::deserialize_previous_with_removals(
                                &bytes,
                                layout,
                                &mut missing,
                                &mut Vec::new(),
                            )
                        })
                        .unwrap_or_else(|error| panic!("{name}: {error}"));
                    (missing, rest.len())
                };
                assert_eq!(
                    read(layout(source).expect("a column writer")),
                    read(table_layout(source).expect("a column writer")),
                    "{name}"
                );
            }
        });
    }
}
