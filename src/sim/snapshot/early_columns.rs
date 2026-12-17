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
    let mut layout = match source {
        INITIAL_EPOCH_3 => initial_layout(),
        BEFORE_ADAPTIVE => save_codec::PreviousLayout {
            absent_fields: &[],
            common_absent_fields: &[],
            always_absent_fields: &[
                super::migration::writer_lists::HELD_ROUTINES,
                super::migration::writer_lists::EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                super::migration::writer_lists::NON_MFB_FACTORIES_FIELD,
                super::migration::writer_lists::PLANT_RESTRICTIONS_FIELD,
                super::migration::writer_lists::RESTRICTED_PLANTS_FIELD,
                super::migration::writer_lists::WARP_IN_EXTRA_DELAY_FIELD,
                super::migration::writer_lists::AI_BUILDING_QUEUE_FIELDS,
                super::migration::writer_lists::GRINDING_WEAPON_FIELD,
                super::migration::writer_lists::OVERLAY_HIGH_FIELD,
                ("TerrainObjectType", &["minimap_color"]),
                ("TerrainTypeReadState", &["minimap_color"]),
                ("TerrainObjectState", &["minimap_color"]),
                ("ResolvedTerrainCell", &["terrain_object_minimap_color"]),
                super::migration::writer_lists::COMMANDER_TEAM_FIELD,
                super::migration::writer_lists::DROP_POD_START_FRAME_FIELD,
                super::migration::writer_lists::PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                super::migration::writer_lists::CHARGE_TURRET_TIMER_FIELD,
                super::migration::writer_lists::SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                super::migration::writer_lists::ANIM_FIRING_ANIM_FIELD,
                super::migration::writer_lists::SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                super::migration::writer_lists::WARHEAD_ANIM_RUNTIME_FIELD,
                super::migration::writer_lists::ANIM_KRATOS_DAMAGE_FIELDS,
                super::migration::writer_lists::PROCESSED_TYPE_WARHEAD_PARASITE,
                super::migration::writer_lists::NATIVE_RULES_PARASITE_FIELDS,
                super::migration::writer_lists::PROCESSED_TYPE_WARHEAD_JUMPJET,
                super::migration::writer_lists::MIND_CONTROL_THREAT_FRAME_FIELD,
                super::migration::writer_lists::KRATOS_AIRCRAFT_ATTITUDE_FIELD,
                super::migration::writer_lists::ANIM_DETACHED_REPORT_FIELD,
                super::migration::writer_lists::SHIELD_ATTACHED_FIELD,
                super::migration::writer_lists::SELDOM_SAVED_SHIELD_FIELD,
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
                    super::migration::writer_lists::PARASITE_DEFAULT_READ,
                ),
                (
                    "ProcessedType",
                    "warhead_jumpjet",
                    super::migration::writer_lists::JUMPJET_DEFAULT_READ,
                ),
                ("AnimTypeReferences", "detached_report", &[0]),
                (
                    "ShieldState",
                    "attached",
                    super::migration::writer_lists::SHIELD_ATTACHED_LEGACY,
                ),
                (
                    "Seldom",
                    "saved_shield",
                    super::migration::writer_lists::NONE_OPTION,
                ),
            ],
            removed_fields: &[],
            absent_variants: &[],
        },
        BEFORE_PACING => save_codec::PreviousLayout {
            absent_fields: &[("PathBatch", &["paced"])],
            common_absent_fields: &[],
            always_absent_fields: &[
                super::migration::writer_lists::HELD_ROUTINES,
                super::migration::writer_lists::EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                super::migration::writer_lists::NON_MFB_FACTORIES_FIELD,
                super::migration::writer_lists::PLANT_RESTRICTIONS_FIELD,
                super::migration::writer_lists::RESTRICTED_PLANTS_FIELD,
                super::migration::writer_lists::WARP_IN_EXTRA_DELAY_FIELD,
                super::migration::writer_lists::AI_BUILDING_QUEUE_FIELDS,
                super::migration::writer_lists::GRINDING_WEAPON_FIELD,
                super::migration::writer_lists::OVERLAY_HIGH_FIELD,
                ("TerrainObjectType", &["minimap_color"]),
                ("TerrainTypeReadState", &["minimap_color"]),
                ("TerrainObjectState", &["minimap_color"]),
                ("ResolvedTerrainCell", &["terrain_object_minimap_color"]),
                super::migration::writer_lists::COMMANDER_TEAM_FIELD,
                super::migration::writer_lists::DROP_POD_START_FRAME_FIELD,
                super::migration::writer_lists::PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                super::migration::writer_lists::CHARGE_TURRET_TIMER_FIELD,
                super::migration::writer_lists::SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                super::migration::writer_lists::ANIM_FIRING_ANIM_FIELD,
                super::migration::writer_lists::SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                super::migration::writer_lists::WARHEAD_ANIM_RUNTIME_FIELD,
                super::migration::writer_lists::ANIM_KRATOS_DAMAGE_FIELDS,
                super::migration::writer_lists::PROCESSED_TYPE_WARHEAD_PARASITE,
                super::migration::writer_lists::NATIVE_RULES_PARASITE_FIELDS,
                super::migration::writer_lists::PROCESSED_TYPE_WARHEAD_JUMPJET,
                super::migration::writer_lists::MIND_CONTROL_THREAT_FRAME_FIELD,
                super::migration::writer_lists::KRATOS_AIRCRAFT_ATTITUDE_FIELD,
                super::migration::writer_lists::ANIM_DETACHED_REPORT_FIELD,
                super::migration::writer_lists::SHIELD_ATTACHED_FIELD,
                super::migration::writer_lists::SELDOM_SAVED_SHIELD_FIELD,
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
                    super::migration::writer_lists::PARASITE_DEFAULT_READ,
                ),
                (
                    "ProcessedType",
                    "warhead_jumpjet",
                    super::migration::writer_lists::JUMPJET_DEFAULT_READ,
                ),
                ("AnimTypeReferences", "detached_report", &[0]),
                (
                    "ShieldState",
                    "attached",
                    super::migration::writer_lists::SHIELD_ATTACHED_LEGACY,
                ),
                (
                    "Seldom",
                    "saved_shield",
                    super::migration::writer_lists::NONE_OPTION,
                ),
            ],
            removed_fields: &[],
            absent_variants: &[],
        },
        _ => {
            return Err(SnapshotError::LayoutMismatch {
                expected: snapshot_layout(),
                found: source,
            });
        }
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
            super::migration::writer_lists::HELD_ROUTINES,
            super::migration::writer_lists::EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
            super::migration::writer_lists::NON_MFB_FACTORIES_FIELD,
            super::migration::writer_lists::PLANT_RESTRICTIONS_FIELD,
            super::migration::writer_lists::RESTRICTED_PLANTS_FIELD,
            super::migration::writer_lists::WARP_IN_EXTRA_DELAY_FIELD,
            super::migration::writer_lists::AI_BUILDING_QUEUE_FIELDS,
            super::migration::writer_lists::GRINDING_WEAPON_FIELD,
            super::migration::writer_lists::OVERLAY_HIGH_FIELD,
            ("TerrainObjectType", &["minimap_color"]),
            ("TerrainTypeReadState", &["minimap_color"]),
            ("TerrainObjectState", &["minimap_color"]),
            ("ResolvedTerrainCell", &["terrain_object_minimap_color"]),
            super::migration::writer_lists::COMMANDER_TEAM_FIELD,
            super::migration::writer_lists::DROP_POD_START_FRAME_FIELD,
            super::migration::writer_lists::PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
            super::migration::writer_lists::CHARGE_TURRET_TIMER_FIELD,
            super::migration::writer_lists::SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
            super::migration::writer_lists::ANIM_FIRING_ANIM_FIELD,
            super::migration::writer_lists::SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
            super::migration::writer_lists::WARHEAD_ANIM_RUNTIME_FIELD,
            super::migration::writer_lists::ANIM_KRATOS_DAMAGE_FIELDS,
            super::migration::writer_lists::PROCESSED_TYPE_WARHEAD_PARASITE,
            super::migration::writer_lists::NATIVE_RULES_PARASITE_FIELDS,
            super::migration::writer_lists::PROCESSED_TYPE_WARHEAD_JUMPJET,
            super::migration::writer_lists::MIND_CONTROL_THREAT_FRAME_FIELD,
            super::migration::writer_lists::KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            super::migration::writer_lists::ANIM_DETACHED_REPORT_FIELD,
            super::migration::writer_lists::SHIELD_ATTACHED_FIELD,
            super::migration::writer_lists::SELDOM_SAVED_SHIELD_FIELD,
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
                super::migration::writer_lists::PARASITE_DEFAULT_READ,
            ),
            (
                "ProcessedType",
                "warhead_jumpjet",
                super::migration::writer_lists::JUMPJET_DEFAULT_READ,
            ),
            ("AnimTypeReferences", "detached_report", &[0]),
            (
                "ShieldState",
                "attached",
                super::migration::writer_lists::SHIELD_ATTACHED_LEGACY,
            ),
            (
                "Seldom",
                "saved_shield",
                super::migration::writer_lists::NONE_OPTION,
            ),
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
