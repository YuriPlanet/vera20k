//! What each older writer is listed as lacking.

use super::*;

#[test]
fn the_current_writer_layout_is_the_audited_migration_target() {
    assert_eq!(snapshot_layout(), KRATOS_AIRCRAFT_ATTITUDE);
    let shield_transfer =
        previous_layout(PHOBOS_SHIELD_TRANSFER_STATE).expect("the shield transfer-state writer");
    assert!(shield_transfer.absent_fields.is_empty());
    assert!(shield_transfer.common_absent_fields.is_empty());
    assert_eq!(
        shield_transfer.always_absent_fields,
        [KRATOS_AIRCRAFT_ATTITUDE_FIELD]
    );
    assert!(shield_transfer.removed_fields.is_empty());
    assert!(shield_transfer.absent_variants.is_empty());
    let combined = previous_layout(PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED)
        .expect("the combined anim writer");
    assert!(combined.absent_fields.is_empty());
    assert!(combined.common_absent_fields.is_empty());
    assert_eq!(
        combined.always_absent_fields,
        [
            SHIELD_ATTACHED_FIELD,
            SELDOM_SAVED_SHIELD_FIELD,
            KRATOS_AIRCRAFT_ATTITUDE_FIELD
        ]
    );
    assert!(combined.removed_fields.is_empty());
    assert!(combined.absent_variants.is_empty());
    assert!(combined.absent_fills.iter().any(|&(owner, field, fill)| {
        (owner, field, fill) == ("ShieldState", "attached", SHIELD_ATTACHED_LEGACY)
    }));
    assert!(combined.absent_fills.iter().any(|&(owner, field, fill)| {
        (owner, field, fill) == ("Seldom", "saved_shield", NONE_OPTION)
    }));
    let crater_detached = previous_layout(PHOBOS_ANIM_CRATER_DETACHED_REPORT)
        .expect("the crater and detached-report writer");
    assert!(crater_detached.absent_fields.is_empty());
    assert!(crater_detached.common_absent_fields.is_empty());
    assert_eq!(
        crater_detached.always_absent_fields,
        [
            ANIM_PHOBOS_ATTACH_FIELDS,
            SHIELD_ATTACHED_FIELD,
            SELDOM_SAVED_SHIELD_FIELD,
            KRATOS_AIRCRAFT_ATTITUDE_FIELD
        ]
    );
    assert!(crater_detached.removed_fields.is_empty());
    assert!(crater_detached.absent_variants.is_empty());
    let weapon_attach =
        previous_layout(PHOBOS_ANIM_WEAPON_ATTACH).expect("the anim weapon-attach writer");
    assert!(weapon_attach.absent_fields.is_empty());
    assert!(weapon_attach.common_absent_fields.is_empty());
    assert_eq!(
        weapon_attach.always_absent_fields,
        [
            ANIM_DETACHED_REPORT_FIELD,
            SHIELD_ATTACHED_FIELD,
            SELDOM_SAVED_SHIELD_FIELD,
            KRATOS_AIRCRAFT_ATTITUDE_FIELD
        ]
    );
    assert!(weapon_attach.removed_fields.is_empty());
    assert!(weapon_attach.absent_variants.is_empty());
    let mind_control = previous_layout(PHOBOS_MIND_CONTROL_THREAT_DELAY)
        .expect("the mind-control threat-delay writer");
    assert!(mind_control.absent_fields.is_empty());
    assert!(mind_control.common_absent_fields.is_empty());
    assert_eq!(
        mind_control.always_absent_fields,
        [
            ANIM_PHOBOS_ATTACH_FIELDS,
            MIND_CONTROL_THREAT_FRAME_FIELD,
            ANIM_DETACHED_REPORT_FIELD,
            SHIELD_ATTACHED_FIELD,
            SELDOM_SAVED_SHIELD_FIELD,
            KRATOS_AIRCRAFT_ATTITUDE_FIELD
        ]
    );
    assert!(mind_control.removed_fields.is_empty());
    assert!(mind_control.absent_variants.is_empty());
    assert!(
        mind_control
            .absent_fills
            .iter()
            .any(|&(owner, field, fill)| {
                (owner, field, fill)
                    == (
                        "AnimObject",
                        "phobos_firepower_mult",
                        ANIM_FIREPOWER_MULT_ONE,
                    )
            })
    );
    assert!(
        mind_control
            .absent_fills
            .iter()
            .any(|&(owner, field, fill)| {
                (owner, field, fill)
                    == (
                        "AnimObject",
                        "phobos_attached_position",
                        ATTACHED_ANIM_POSITION_DEFAULT,
                    )
            })
    );
    assert!(
        mind_control
            .absent_fills
            .iter()
            .any(|&(owner, field, fill)| {
                (owner, field, fill) == ("AnimTypeReferences", "detached_report", NONE_OPTION)
            })
    );
    let jumpjet = previous_layout(PHOBOS_JUMPJET_OVERRIDES).expect("the Jumpjet-overrides writer");
    assert!(jumpjet.absent_fields.is_empty());
    assert!(jumpjet.common_absent_fields.is_empty());
    assert_eq!(
        jumpjet.always_absent_fields,
        [
            ANIM_PHOBOS_ATTACH_FIELDS,
            MIND_CONTROL_THREAT_FRAME_FIELD,
            ANIM_DETACHED_REPORT_FIELD,
            SHIELD_ATTACHED_FIELD,
            SELDOM_SAVED_SHIELD_FIELD,
            KRATOS_AIRCRAFT_ATTITUDE_FIELD
        ]
    );
    assert!(jumpjet.removed_fields.is_empty());
    assert!(jumpjet.absent_variants.is_empty());
    let parasite = previous_layout(PHOBOS_PARASITE).expect("the parasite writer");
    assert!(parasite.absent_fields.is_empty());
    assert!(parasite.common_absent_fields.is_empty());
    assert_eq!(
        parasite.always_absent_fields,
        [
            PROCESSED_TYPE_WARHEAD_JUMPJET,
            ANIM_PHOBOS_ATTACH_FIELDS,
            MIND_CONTROL_THREAT_FRAME_FIELD,
            ANIM_DETACHED_REPORT_FIELD,
            SHIELD_ATTACHED_FIELD,
            SELDOM_SAVED_SHIELD_FIELD,
            KRATOS_AIRCRAFT_ATTITUDE_FIELD,
        ]
    );
    assert!(parasite.removed_fields.is_empty());
    assert!(parasite.absent_variants.is_empty());
    assert!(parasite.absent_fills.iter().any(|&(owner, field, fill)| {
        (owner, field, fill) == ("ProcessedType", "warhead_jumpjet", JUMPJET_DEFAULT_READ)
    }));
    let kratos = previous_layout(KRATOS_ANIM_DAMAGE).expect("the kratos writer");
    assert!(kratos.absent_fields.is_empty());
    assert!(kratos.common_absent_fields.is_empty());
    assert_eq!(
        kratos.always_absent_fields,
        [
            PROCESSED_TYPE_WARHEAD_PARASITE,
            NATIVE_RULES_PARASITE_FIELDS,
            PROCESSED_TYPE_WARHEAD_JUMPJET,
            ANIM_PHOBOS_ATTACH_FIELDS,
            MIND_CONTROL_THREAT_FRAME_FIELD,
            ANIM_DETACHED_REPORT_FIELD,
            SHIELD_ATTACHED_FIELD,
            SELDOM_SAVED_SHIELD_FIELD,
            KRATOS_AIRCRAFT_ATTITUDE_FIELD,
        ]
    );
    assert!(kratos.removed_fields.is_empty());
    assert!(kratos.absent_variants.is_empty());
    let warhead_anim = previous_layout(PHOBOS_WARHEAD_ANIM).expect("the warhead-anim writer");
    assert!(warhead_anim.absent_fields.is_empty());
    assert!(warhead_anim.common_absent_fields.is_empty());
    assert_eq!(
        warhead_anim.always_absent_fields,
        [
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
        ]
    );
    assert!(warhead_anim.removed_fields.is_empty());
    assert!(warhead_anim.absent_variants.is_empty());
    let firing_anim = previous_layout(PHOBOS_FIRING_ANIM).expect("the firing-anim writer");
    assert!(firing_anim.absent_fields.is_empty());
    assert!(firing_anim.common_absent_fields.is_empty());
    assert_eq!(
        firing_anim.always_absent_fields,
        [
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
        ]
    );
    assert!(firing_anim.removed_fields.is_empty());
    assert!(firing_anim.absent_variants.is_empty());
    let weapon_firing = previous_layout(PHOBOS_WEAPON_FIRING).expect("the weapon-firing writer");
    assert!(weapon_firing.absent_fields.is_empty());
    assert!(weapon_firing.common_absent_fields.is_empty());
    assert_eq!(
        weapon_firing.always_absent_fields,
        [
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
        ]
    );
    assert!(weapon_firing.removed_fields.is_empty());
    assert!(weapon_firing.absent_variants.is_empty());
    let drop_pod = previous_layout(PHOBOS_DROP_POD).expect("the drop-pod writer");
    assert!(drop_pod.absent_fields.is_empty());
    assert!(drop_pod.common_absent_fields.is_empty());
    assert_eq!(
        drop_pod.always_absent_fields,
        [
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
        ]
    );
    assert!(drop_pod.removed_fields.is_empty());
    assert!(drop_pod.absent_variants.is_empty());
    let team_command = previous_layout(VERA_TEAM_COMMAND).expect("the team-command writer");
    assert!(team_command.absent_fields.is_empty());
    assert!(team_command.common_absent_fields.is_empty());
    assert_eq!(
        team_command.always_absent_fields,
        [
            DROP_POD_START_FRAME_FIELD,
            PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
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
        ]
    );
    assert!(team_command.removed_fields.is_empty());
    assert!(team_command.absent_variants.is_empty());
    let radar_color =
        previous_layout(PHOBOS_TERRAIN_RADAR_COLOR).expect("the terrain-radar-color writer");
    assert!(radar_color.absent_fields.is_empty());
    assert!(radar_color.common_absent_fields.is_empty());
    assert_eq!(
        radar_color.always_absent_fields,
        [
            COMMANDER_TEAM_FIELD,
            DROP_POD_START_FRAME_FIELD,
            PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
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
        ]
    );
    assert!(radar_color.removed_fields.is_empty());
    assert!(radar_color.absent_variants.is_empty());
    let attach_routines =
        previous_layout(MODULE_ATTACH_ROUTINES).expect("the attach-routines writer");
    assert!(attach_routines.absent_fields.is_empty());
    assert!(attach_routines.common_absent_fields.is_empty());
    assert_eq!(
        attach_routines.always_absent_fields,
        [
            TERRAIN_MINIMAP_COLOR_TYPE,
            TERRAIN_MINIMAP_COLOR_READ,
            TERRAIN_MINIMAP_COLOR_OBJECT,
            TERRAIN_MINIMAP_COLOR_CELL,
            COMMANDER_TEAM_FIELD,
            DROP_POD_START_FRAME_FIELD,
            PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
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
        ]
    );
    assert!(attach_routines.removed_fields.is_empty());
    assert!(attach_routines.absent_variants.is_empty());
    let previous = previous_layout(PHOBOS_GRINDING_EXTRAS).expect("the grinder-extras writer");
    assert_eq!(
        previous.always_absent_fields,
        then_weapon_firing(&[
            WARP_IN_EXTRA_DELAY_FIELD,
            TERRAIN_EXTENSION_FIELDS,
            TERRAIN_ANIMATION_STATE_FIELDS,
        ])
    );
    let landed = previous_layout(PHOBOS_TERRAIN_ANIMATION).expect("the terrain-animation writer");
    assert!(landed.absent_fields.is_empty());
    assert!(landed.common_absent_fields.is_empty());
    assert_eq!(
        landed.always_absent_fields,
        then_weapon_firing(&[WARP_IN_EXTRA_DELAY_FIELD])
    );
    assert!(landed.removed_fields.is_empty());
    assert_eq!(landed.absent_variants, BEFORE_PLAN_ORDERS);
    let terrain_objects =
        previous_layout(PHOBOS_TERRAIN_OBJECTS).expect("the terrain-objects writer");
    assert_eq!(
        terrain_objects.always_absent_fields,
        [
            EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
            NON_MFB_FACTORIES_FIELD,
            PLANT_RESTRICTIONS_FIELD,
            RESTRICTED_PLANTS_FIELD,
            OVERLAY_HIGH_FIELD,
            HELD_ROUTINES,
            TERRAIN_MINIMAP_COLOR_TYPE,
            TERRAIN_MINIMAP_COLOR_READ,
            TERRAIN_MINIMAP_COLOR_OBJECT,
            TERRAIN_MINIMAP_COLOR_CELL,
            COMMANDER_TEAM_FIELD,
            DROP_POD_START_FRAME_FIELD,
            PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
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
        ]
    );
    assert!(terrain_objects.removed_fields.is_empty());
    let orders = previous_layout(PLAN_ORDERS).expect("the plan-orders writer");
    assert!(orders.absent_fields.is_empty());
    assert!(orders.common_absent_fields.is_empty());
    assert_eq!(orders.always_absent_fields, then_weapon_firing(&[]));
    assert!(orders.removed_fields.is_empty());
    assert!(orders.absent_variants.is_empty());
    let restrictions =
        previous_layout(PHOBOS_FACTORY_RESTRICTIONS).expect("the factory-restrictions writer");
    assert!(restrictions.absent_fields.is_empty());
    assert!(restrictions.common_absent_fields.is_empty());
    assert_eq!(
        restrictions.always_absent_fields,
        [
            OVERLAY_HIGH_FIELD,
            HELD_ROUTINES,
            TERRAIN_MINIMAP_COLOR_TYPE,
            TERRAIN_MINIMAP_COLOR_READ,
            TERRAIN_MINIMAP_COLOR_OBJECT,
            TERRAIN_MINIMAP_COLOR_CELL,
            COMMANDER_TEAM_FIELD,
            DROP_POD_START_FRAME_FIELD,
            PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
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
        ]
    );
    assert!(restrictions.removed_fields.is_empty());
    assert!(restrictions.absent_variants.is_empty());
    let wide_overlays = previous_layout(OVERLAY_IDS_ABOVE_A_BYTE).expect("the overlay-id writer");
    assert!(wide_overlays.absent_fields.is_empty());
    assert!(wide_overlays.common_absent_fields.is_empty());
    assert_eq!(
        wide_overlays.always_absent_fields,
        [
            HELD_ROUTINES,
            TERRAIN_MINIMAP_COLOR_TYPE,
            TERRAIN_MINIMAP_COLOR_READ,
            TERRAIN_MINIMAP_COLOR_OBJECT,
            TERRAIN_MINIMAP_COLOR_CELL,
            COMMANDER_TEAM_FIELD,
            DROP_POD_START_FRAME_FIELD,
            PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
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
        ]
    );
    assert!(wide_overlays.removed_fields.is_empty());
    assert!(wide_overlays.absent_variants.is_empty());
}

#[test]
fn the_classified_cameos_writer_converts_to_the_current_layout() {
    let previous = previous_layout(CLASSIFIED_CAMEOS).expect("the classified-cameos writer");
    assert!(previous.absent_fields.is_empty());
    assert!(previous.common_absent_fields.is_empty());
    assert_eq!(
        previous.always_absent_fields,
        then_weapon_firing(&[
            WARP_IN_EXTRA_DELAY_FIELD,
            GRINDING_WEAPON_FIELD,
            TERRAIN_EXTENSION_FIELDS,
            TERRAIN_ANIMATION_STATE_FIELDS,
        ])
    );
    assert!(previous.removed_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_PLAN_ORDERS);

    let source =
        crate::test_fixture::bytes("tools/save_compatibility/fixtures/classified-cameos.sav")
            .to_vec();
    let converted = migrate_named(source, "converted").unwrap();
    assert_eq!(
        GameSnapshot::read_header(&converted).unwrap().layout,
        KRATOS_AIRCRAFT_ATTITUDE
    );
}

#[test]
fn the_adaptive_commander_writer_lacks_the_ai_building_tail() {
    let previous = previous_layout(ADAPTIVE_COMMANDER).expect("the adaptive-commander writer");
    assert_eq!(previous.absent_fields, &[]);
    assert_eq!(
        previous.always_absent_fields,
        then_weapon_firing(&[
            WARP_IN_EXTRA_DELAY_FIELD,
            AI_BUILDING_QUEUE_FIELDS,
            GRINDING_WEAPON_FIELD,
            TERRAIN_EXTENSION_FIELDS,
            TERRAIN_ANIMATION_STATE_FIELDS,
        ])
    );
    assert!(previous.removed_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_CLASSIFIED_CAMEOS);
}

#[test]
fn the_considered_as_writer_converts_the_previous_layout() {
    let previous = previous_layout(PHOBOS_VEINHOLE_WEEDS).expect("the veinhole writer");
    assert!(previous.absent_fields.is_empty());
    assert_eq!(
        previous.common_absent_fields,
        &[
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    );
    assert!(previous.removed_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    crate::test_fixture::on_game_stack(|| {
        let mut current = crate::sim::snapshot::storage::decode(crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
        ))
        .unwrap();
        migrate(&mut current).unwrap();
        assert_eq!(
            GameSnapshot::read_preamble(&current).unwrap().layout,
            KRATOS_AIRCRAFT_ATTITUDE
        );
        let _: GameSnapshot = save_codec::deserialize(&current).unwrap();
        GameSnapshot::load_with_resources(&current).unwrap();
    });
}

/// The prone-speed writer predates the optional DestroyAnim.Random answer
/// and this branch's keep-target latch.
#[test]
fn the_prone_speed_writer_lacks_the_destroy_anim_and_keep_answers() {
    let previous =
        previous_layout(PHOBOS_PRONE_SPEED_AND_LAND_ONLY).expect("the prone-speed writer");
    assert_eq!(
        previous.common_absent_fields,
        &[
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    );
}

#[test]
fn the_previous_sidebar_writer_lacks_the_collapse_flag_and_converts_expanded() {
    let previous = previous_layout(PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES).unwrap();
    assert_eq!(
        previous.absent_fields,
        &[
            ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
            ("HouseClaim", &["by_bot", "bot_seat"][..]),
            ("SavedSlot", &["name"][..]),
            SHIELD_FIELDS,
            SHIELD_TIMER_FIELDS,
        ]
    );
    assert!(
        previous
            .absent_fills
            .iter()
            .any(|&(owner, field, fill)| owner == "SavedSidebarOrder"
                && field == "sw_sidebar_expanded"
                && fill == &[1])
    );

    let order = crate::sim::snapshot::SavedSidebarOrder::new(
        crate::sim::intern::InternedId::from_index(1),
        std::array::from_fn(|_| Vec::new()),
    )
    .with_sw_sidebar_expanded(false);
    let old = save_codec::serialize_previous(&order, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (crate::sim::snapshot::SavedSidebarOrder, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(decoded.sw_sidebar_expanded());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].1, &[1]);
}

#[test]
fn the_previous_bot_seats_writer_lacks_only_the_shield_windows() {
    let previous = previous_layout(BOT_SEATS).unwrap();
    assert_eq!(
        previous.absent_fields,
        &[SHIELD_FIELDS, SHIELD_TIMER_FIELDS]
    );
    assert!(previous.removed_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
}

#[test]
fn the_shields_writer_lacks_the_later_extensions() {
    let previous = previous_layout(PHOBOS_SHIELDS).unwrap();
    assert!(previous.absent_fields.is_empty());
    assert_eq!(
        previous.common_absent_fields,
        &[
            TERRAIN_READ_SPAWNER,
            WEED_STORAGE,
            PROCESSED_TYPE_INSIGNIA,
            CRASH_ROT,
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS,
            PROJECTILE_GRAVITY,
            PROJECTILE_FIREPOWER_MULTIPLIER,
            MISSING_CAMEO_FIELD,
            TERRAIN_VEINHOLE,
            TERRAIN_VEINHOLE_STORE,
            ANIM_IS_VEINS,
            TERRAIN_VEIN_ATTACHED,
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    );

    let state = crate::rules::terrain_object_type::TerrainTypeReadState::new();
    let old = save_codec::serialize_previous(&state, &previous).unwrap();
    let mut missing = Vec::new();
    let (_decoded, rest): (crate::rules::terrain_object_type::TerrainTypeReadState, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(
        missing.len(),
        6,
        "the two earlier extensions and the four terrain keys are absent"
    );
    assert_eq!(missing[0].1, PHOBOS_SPAWNER_CTOR);
    assert!(missing[1].1.iter().all(|&byte| byte == 0));
    assert!(
        missing[2..]
            .iter()
            .all(|(_, fill)| fill.iter().all(|&byte| byte == 0))
    );
}

#[test]
fn the_ore_spawner_constructor_fill_matches_the_codec() {
    let encoded =
        save_codec::serialize(&crate::rules::terrain_object_type::PhobosSpawnsTiberium::ctor())
            .unwrap();
    assert_eq!(encoded, PHOBOS_SPAWNER_CTOR);
}

#[test]
fn the_ore_spawner_writer_lacks_the_later_house_insignia_and_crash_rotation() {
    let previous = previous_layout(PHOBOS_ORE_SPAWNERS).unwrap();
    assert!(previous.absent_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    assert!(previous.removed_fields.is_empty());
    assert_eq!(
        previous.common_absent_fields,
        &[
            WEED_STORAGE,
            PROCESSED_TYPE_INSIGNIA,
            CRASH_ROT,
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS,
            PROJECTILE_GRAVITY,
            PROJECTILE_FIREPOWER_MULTIPLIER,
            MISSING_CAMEO_FIELD,
            TERRAIN_VEINHOLE,
            TERRAIN_VEINHOLE_STORE,
            ANIM_IS_VEINS,
            TERRAIN_VEIN_ATTACHED,
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    );

    let state = crate::sim::economy::Economy::default();
    let old = save_codec::serialize_previous(&state, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (crate::sim::economy::Economy, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].1, EMPTY_WEED_STORAGE);
    assert_eq!(decoded.weed_storage_total(), 0);
}

#[test]
fn the_pip_scale_writer_lacks_the_later_insignia_and_crash_rotation() {
    let previous = previous_layout(PHOBOS_PIP_SCALE).unwrap();
    assert!(previous.absent_fields.is_empty());
    assert_eq!(
        previous.common_absent_fields,
        &[
            PROCESSED_TYPE_INSIGNIA,
            CRASH_ROT,
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS,
            PROJECTILE_GRAVITY,
            PROJECTILE_FIREPOWER_MULTIPLIER,
            MISSING_CAMEO_FIELD,
            TERRAIN_VEINHOLE,
            TERRAIN_VEINHOLE_STORE,
            ANIM_IS_VEINS,
            TERRAIN_VEIN_ATTACHED,
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    );
}

#[test]
fn the_insignia_writer_lacks_only_the_jumpjet_crash_rotation() {
    let previous = previous_layout(PHOBOS_INSIGNIA).unwrap();
    assert!(previous.absent_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    assert!(previous.removed_fields.is_empty());
    assert_eq!(
        previous.common_absent_fields,
        &[
            CRASH_ROT,
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS,
            PROJECTILE_GRAVITY,
            PROJECTILE_FIREPOWER_MULTIPLIER,
            MISSING_CAMEO_FIELD,
            TERRAIN_VEINHOLE,
            TERRAIN_VEINHOLE_STORE,
            ANIM_IS_VEINS,
            TERRAIN_VEIN_ATTACHED,
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    );
}

/// The jumpjet-climb writer lacks only the per-factory waiting orders,
/// and a production state it wrote reads back with none.
#[test]
fn the_jumpjet_climb_writer_lacks_only_the_per_factory_waiting_orders() {
    let previous = previous_layout(PHOBOS_JUMPJET_CLIMB).unwrap();
    assert!(previous.absent_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    assert!(previous.removed_fields.is_empty());
    assert_eq!(
        previous.common_absent_fields,
        &[
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS,
            PROJECTILE_GRAVITY,
            PROJECTILE_FIREPOWER_MULTIPLIER,
            MISSING_CAMEO_FIELD,
            TERRAIN_VEINHOLE,
            TERRAIN_VEINHOLE_STORE,
            ANIM_IS_VEINS,
            TERRAIN_VEIN_ATTACHED,
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    );

    let state = crate::sim::production::ProductionState::default();
    let old = save_codec::serialize_previous(&state, &previous).unwrap();
    assert!(old.len() < save_codec::serialize(&state).unwrap().len());
    let mut missing = Vec::new();
    let (decoded, rest): (crate::sim::production::ProductionState, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 1, "only the waiting orders are absent");
    assert!(decoded.demands().is_empty());
}

/// The falling-damage writer lacks the harvester gathering lists and
/// Phobos' alternate FLH list, and the zero bytes an absent field reads
/// are the gathering lists' empty default.
#[test]
fn the_falling_damage_writer_lacks_the_ore_gathering_lists_and_phobos_ports() {
    let previous = previous_layout(PHOBOS_FALLING_DAMAGE).unwrap();
    assert!(previous.absent_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    assert!(previous.removed_fields.is_empty());
    assert_eq!(
        previous.common_absent_fields,
        &[
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS,
            PROJECTILE_GRAVITY,
            PROJECTILE_FIREPOWER_MULTIPLIER,
            MISSING_CAMEO_FIELD,
            TERRAIN_VEINHOLE,
            TERRAIN_VEINHOLE_STORE,
            ANIM_IS_VEINS,
            TERRAIN_VEIN_ATTACHED,
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    );

    let empty = crate::rules::object_type::PhobosOreGathering::default();
    let encoded = save_codec::serialize(&empty).unwrap();
    assert!(encoded.iter().all(|&byte| byte == 0));
    let decoded: crate::rules::object_type::PhobosOreGathering =
        save_codec::deserialize(&encoded).unwrap();
    assert_eq!(decoded, empty);
}

#[test]
fn the_crate_improvements_writer_lacks_heal_base_and_alternate_flhs() {
    let previous = previous_layout(PHOBOS_CRATE_IMPROVEMENTS).unwrap();
    assert!(previous.absent_fields.is_empty());
    assert_eq!(
        previous.common_absent_fields,
        &[
            HEAL_BASE_NO_SCATTER_FIELD,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            PROJECTILE_GRAVITY,
            PROJECTILE_FIREPOWER_MULTIPLIER,
            MISSING_CAMEO_FIELD,
            TERRAIN_VEINHOLE,
            TERRAIN_VEINHOLE_STORE,
            ANIM_IS_VEINS,
            TERRAIN_VEIN_ATTACHED,
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    );
}

#[test]
fn the_previous_airstrike_marker_writer_lacks_only_later_phobos_fields() {
    let previous = previous_layout(PHOBOS_AIRSTRIKE_MARKER).unwrap();
    assert_eq!(
        previous.absent_fields,
        &[
            (
                "WeaponOffsets",
                &[
                    "alternate5",
                    "extra_turret_count",
                    "extra_turret_offsets",
                    "burst_per_turret",
                    "alternate_flh_on_turret",
                    "alternate_flh_apply_vehicle",
                ][..]
            ),
            (
                "RadiationStateWire",
                &[
                    "site_cells",
                    "sites_by_id",
                    "creation_order_by_id",
                    "next_site_id",
                ][..]
            ),
            ("RadSite", &["id"][..]),
            ("Projectile", &["phobos_firer_house"][..]),
            ("ProjectilePayload", &["source_house"][..]),
            (
                "Seldom",
                &[
                    "shield",
                    "auto_death_timer",
                    "should_be_dead",
                    "passenger_deletion_timer",
                    "phobos_revert_on_exit_latch",
                    "phobos_placement",
                ][..],
            ),
            ("DigitalDisplayType", &["shape_history"][..]),
            ("HouseTracking", &["phobos_limbo_counts"][..]),
            ("AnimObject", &["invoker", "invoker_house"][..]),
            ("Simulation", &["auto_death_objects"][..]),
            (
                "HouseState",
                &[
                    "force_only_target_house_enemy_mode",
                    "force_only_target_house_enemy",
                ][..],
            ),
            (
                "TeamScriptState",
                &["phobos_move_close_enough", "phobos_move_mission_end_mode"][..],
            ),
            ("GameOptions", &["upgrade_crate_limit"][..]),
            ("CrateMultipliers", &["levels"][..]),
            ("GameOptions", &["extra_upgrade_crates"][..]),
            ("CrateMultipliers", &["extra_levels"][..]),
            ("Seldom", &["phobos_attach_effects"][..]),
            ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
            ("HouseClaim", &["by_bot", "bot_seat"][..]),
            ("SavedSlot", &["name"][..]),
            SHIELD_FIELDS,
            SHIELD_TIMER_FIELDS,
        ]
    );
    assert!(previous.removed_fields.is_empty());
}

/// The Phobos team-target and move writer lacks the upgrade crate options
/// and the AttachEffect list: they convert off/empty.
#[test]
fn the_previous_phobos_move_writer_lacks_the_upgrade_and_attach_effect_fields() {
    let previous = previous_layout(PHOBOS_MOVE_TEAM_STATE).unwrap();
    assert_eq!(
        previous.absent_fields,
        &[
            ("GameOptions", &["upgrade_crate_limit"][..]),
            ("CrateMultipliers", &["levels"][..]),
            ("GameOptions", &["extra_upgrade_crates"][..]),
            ("CrateMultipliers", &["extra_levels"][..]),
            ("Seldom", &["phobos_attach_effects"][..]),
            ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
            ("HouseClaim", &["by_bot", "bot_seat"][..]),
            ("SavedSlot", &["name"][..]),
            SHIELD_FIELDS,
            SHIELD_TIMER_FIELDS,
        ]
    );
    assert!(previous.removed_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
}

/// The Upgrade Crate Limit writer lacks the later upgrade options and the
/// AttachEffect list: they convert off/empty.
#[test]
fn the_previous_upgrade_crate_limit_writer_lacks_later_fields() {
    let previous = previous_layout(UPGRADE_CRATE_LIMIT).unwrap();
    assert_eq!(
        previous.absent_fields,
        &[
            ("GameOptions", &["extra_upgrade_crates"][..]),
            ("CrateMultipliers", &["extra_levels"][..]),
            ("Seldom", &["phobos_attach_effects"][..]),
            ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
            ("HouseClaim", &["by_bot", "bot_seat"][..]),
            ("SavedSlot", &["name"][..]),
            SHIELD_FIELDS,
            SHIELD_TIMER_FIELDS,
        ]
    );
    assert!(previous.removed_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
}

/// The Extra Upgrade Crates writer lacks the AttachEffect list and the
/// sidebar's collapsed flag.
#[test]
fn the_previous_extra_upgrade_crates_writer_lacks_later_local_fields() {
    let previous = previous_layout(EXTRA_UPGRADE_CRATES).unwrap();
    assert_eq!(
        previous.absent_fields,
        &[
            ("Seldom", &["phobos_attach_effects"][..]),
            ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
            ("HouseClaim", &["by_bot", "bot_seat"][..]),
            ("SavedSlot", &["name"][..]),
            SHIELD_FIELDS,
            SHIELD_TIMER_FIELDS,
        ]
    );
    assert!(previous.removed_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
}

/// The AlternateFLH writer already kept the managers in the envelope and
/// had `WeaponSlot::BunkerAir`: only the radiation identities, the
/// projectiles' fallback Houses and #5835's Phobos state are new.
#[test]
fn the_previous_alternate_flh_writer_lacks_only_later_writer_fields() {
    let previous = previous_layout(PHOBOS_ALTERNATE_FLH).unwrap();
    assert_eq!(
        previous.absent_fields,
        &[
            (
                "RadiationStateWire",
                &[
                    "site_cells",
                    "sites_by_id",
                    "creation_order_by_id",
                    "next_site_id",
                ][..]
            ),
            ("RadSite", &["id"][..]),
            ("Projectile", &["phobos_firer_house"][..]),
            ("ProjectilePayload", &["source_house"][..]),
            (
                "Seldom",
                &[
                    "shield",
                    "auto_death_timer",
                    "should_be_dead",
                    "passenger_deletion_timer",
                    "phobos_revert_on_exit_latch",
                    "phobos_placement",
                ][..],
            ),
            ("DigitalDisplayType", &["shape_history"][..]),
            ("HouseTracking", &["phobos_limbo_counts"][..]),
            ("AnimObject", &["invoker", "invoker_house"][..]),
            ("Simulation", &["auto_death_objects"][..]),
            (
                "HouseState",
                &[
                    "force_only_target_house_enemy_mode",
                    "force_only_target_house_enemy",
                ][..],
            ),
            (
                "TeamScriptState",
                &["phobos_move_close_enough", "phobos_move_mission_end_mode"][..],
            ),
            ("GameOptions", &["upgrade_crate_limit"][..]),
            ("CrateMultipliers", &["levels"][..]),
            ("GameOptions", &["extra_upgrade_crates"][..]),
            ("CrateMultipliers", &["extra_levels"][..]),
            ("Seldom", &["phobos_attach_effects"][..]),
            ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
            ("HouseClaim", &["by_bot", "bot_seat"][..]),
            ("SavedSlot", &["name"][..]),
            SHIELD_FIELDS,
            SHIELD_TIMER_FIELDS,
        ]
    );
    assert!(previous.removed_fields.is_empty());
    assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
}

#[test]
fn bunker_air_targets_load_from_the_writer_that_introduced_them() {
    use crate::sim::combat::combat_weapon::WeaponSlot;
    let bytes = save_codec::serialize(&WeaponSlot::BunkerAir).unwrap();
    let decode = |layout| {
        save_codec::deserialize_previous::<WeaponSlot>(
            &bytes,
            previous_layout(layout).unwrap(),
            &mut Vec::new(),
        )
    };
    assert!(decode(VERA_AI_PROFILE).is_err());
    assert_eq!(
        decode(BUNKER_AIR).unwrap(),
        (WeaponSlot::BunkerAir, &[][..])
    );
}

#[test]
fn mech_tag_is_valid_only_from_v0_4_0() {
    use crate::rules::locomotor_type::LocomotorKind;
    let bytes = save_codec::serialize(&LocomotorKind::Mech).unwrap();
    let decode = |layout| {
        save_codec::deserialize_previous::<LocomotorKind>(
            &bytes,
            previous_layout(layout).unwrap(),
            &mut Vec::new(),
        )
    };
    assert!(decode(V0_3_8_AND_0_3_9).is_err());
    assert_eq!(decode(V0_4_0).unwrap(), (LocomotorKind::Mech, &[][..]));
}

#[test]
fn current_snapshot_layout_is_never_marked_migratable() {
    assert!(
        previous_layout(snapshot_layout()).is_none(),
        "current snapshot_layout() must never appear in previous_layout()"
    );
    let current = GameSnapshot::save_validated(&Simulation::new(), 0, 0, "current", 0);
    let header = GameSnapshot::read_metadata(&current).expect("read current save header");
    assert_eq!(header.layout, snapshot_layout());
    assert!(
        !supports(&header),
        "migration::supports must return false for a current-layout save"
    );
}
