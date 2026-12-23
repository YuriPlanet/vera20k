//! Deterministic ECS ownership and narrow-component parallel-phase guards.
//!
//! Enforces two invariants as hot per-frame state moves out of `GameEntity`
//! into dense SoA component columns in `EntityStore`:
//! 1. Dense SoA stores (`HotComponents`, `HotRow`, `Columns`) keep every field
//!    private, and extracted hot columns never reappear as duplicate mirror
//!    fields on `GameEntity`.
//! 2. Narrow-component ECS modules and parallel phases listed in
//!    `HOT_PARALLEL_ECS_MODULES` never take `&Simulation` / `&mut Simulation`.

use super::{FieldDecl, owner_type_verdict, source_files, struct_definitions, world_fns};
use std::collections::{BTreeMap, BTreeSet};

/// Hot per-frame component columns extracted from `GameEntity` into
/// `EntityStore`'s dense SoA storage (`HotComponents`). Each has one
/// authoritative owner; none may reappear on `GameEntity`.
const EXTRACTED_HOT_COLUMNS: &[&str] = &[
    "animation",
    "body_frame_counter",
    "unit_firing_counter",
    "unit_death_counter",
    "estimated_health",
    "turret_rotation_latch",
    "last_fire_frame",
    "turret_rotate_latch",
    "airstrike_tint",
    "mover_facts",
    "move_sound",
    "passive_scan",
    "produce_cash",
    "turret_anim_frame",
    "cached_spatial_threat",
    "foot_occupation_enabled",
    "ion_blast_lift",
    "flashing",
    "stage",
    "rearm_timer",
    "body_facing",
    "attack_target",
    "lifecycle",
    "death",
    "in_playfield",
    "on_bridge",
    "deactivated",
    "being_warped_out",
    "health",
    "mission",
];

/// Narrow-component ECS modules and parallel pass phases that must never take
/// `&Simulation` or `&mut Simulation`.
const HOT_PARALLEL_ECS_MODULES: &[&str] = &[
    "sim/anim_class/parallel_anim.rs",
    "sim/combat/parallel_bullets.rs",
    "sim/combat/parallel_fire.rs",
    "sim/entity_store/classes.rs",
    "sim/entity_store/components.rs",
    "sim/entity_store/hot_status.rs",
    "sim/entity_store/hot_status_state.rs",
    "sim/entity_store/indexes.rs",
    "sim/entity_store/layout.rs",
    "sim/storage/slots.rs",
    "sim/storage/dense_id_map.rs",
    "sim/storage/paged_index.rs",
    "sim/storage/touch_log.rs",
    "sim/tracks/geometry.rs",
    "sim/tracks/progress.rs",
    "sim/entity_store/mut_views.rs",
    "sim/entity_store/rest.rs",
    "sim/entity_store/turn.rs",
    "sim/entity_store/views.rs",
    "sim/entity_store/walks.rs",
    "sim/movement/parallel_pass.rs",
    "sim/team_script_vm/parallel_team.rs",
    "sim/world/parallel_ai.rs",
];

/// Cold, low-frequency frame-level world orchestrators kept as clean exclusive
/// `&mut Simulation` systems rather than sliced into multi-dozen-parameter
/// `begin`/`finish` halves. Object-pass-reached cold orchestrators are
/// separately pinned in `object_pass_functions_take_the_owners_they_use`.
const COLD_FRAME_ORCHESTRATORS: &[(&str, &str)] = &[
    (
        "sim/world/ice.rs",
        "low-frequency ice crack and solidification",
    ),
    (
        "sim/ore_growth.rs",
        "low-frequency ore/tiberium spread and growth",
    ),
    (
        "sim/world/terrain_deformation.rs",
        "cliff and terrain deformation orchestration",
    ),
    (
        "sim/world/bounce_terrain.rs",
        "debris/terrain bounce and cliff collapse orchestration",
    ),
    (
        "sim/world/building_after_destruction.rs",
        "destroyed building rubble and cleanup orchestration",
    ),
    (
        "sim/world/sim_map_services.rs",
        "map-wide topology and cell-service orchestration",
    ),
    (
        "sim/world/sim_navigation_rebuild.rs",
        "full navigation graph rebuild orchestration",
    ),
];

#[test]
fn ecs_hot_component_columns_have_closed_ownership() {
    let src_root = super::src_root();
    let files = source_files(&src_root);

    for (rel, struct_name) in [
        ("sim/animation_state.rs", "Animation"),
        ("sim/entity_store/components.rs", "HotCore"),
        ("sim/entity_store/components.rs", "HotAux"),
        ("sim/entity_store/components.rs", "EventState"),
        ("sim/entity_store/components.rs", "HotComponents"),
        ("sim/entity_store/components.rs", "HotRow"),
        ("sim/entity_store/hot_status_state.rs", "HotStatus"),
        ("sim/entity_store/components.rs", "HotMut"),
        ("sim/entity_store/components.rs", "MovementHotMut"),
        ("sim/entity_store/views.rs", "ChecksumColumns"),
        ("sim/entity_store/walks.rs", "EntryMut"),
        ("sim/entity_store/walks.rs", "LiveSlot"),
        ("sim/entity_store/walks.rs", "DescendingIds"),
        ("sim/entity_store/rest.rs", "SleepCell"),
        ("sim/entity_store/rest.rs", "Rest"),
        ("sim/entity_store.rs", "Columns"),
        ("sim/entity_store/indexes.rs", "Indexes"),
        ("sim/entity_store/classes.rs", "Classes"),
        ("sim/storage/slots.rs", "Slots"),
        ("sim/tracks/progress.rs", "TrackProgress"),
        ("sim/storage/slots.rs", "EntitySlot"),
        ("sim/storage/dense_id_map.rs", "Placement"),
        ("sim/storage/dense_id_map.rs", "DenseIdMap"),
        ("sim/storage/paged_index.rs", "PagedIndex"),
        ("sim/storage/touch_log.rs", "TouchLog"),
        ("sim/movement/path_schedule.rs", "Entry"),
        ("sim/movement/path_schedule.rs", "Lane"),
        ("sim/movement/path_schedule.rs", "Dispatch"),
        ("sim/movement/path_batch.rs", "PathBatch"),
        ("sim/world/techno_ai/scan_batch.rs", "ScanBatch"),
        ("sim/combat/parallel_fire.rs", "FireAnswers"),
        ("sim/vera_commander/mod.rs", "ProfilesCache"),
        ("sim/vera_commander/view.rs", "FrameWorldIndex"),
        ("sim/order/deferred_delete.rs", "DeferredDeleteQueue"),
        ("sim/order/logic_vector.rs", "LogicVector"),
        ("sim/order/display_layers.rs", "Registration"),
        ("sim/order/display_layers.rs", "Members"),
        ("sim/order/display_layers.rs", "DisplayLayers"),
        ("sim/projectile.rs", "ProjectileStore"),
        ("sim/tesla_charging_state.rs", "BuildingCharge"),
    ] {
        let file = files
            .iter()
            .find(|file| file.rel == rel)
            .unwrap_or_else(|| panic!("{rel} exists"));
        let (_, fields) = struct_definitions(&file.blanked)
            .into_iter()
            .find(|(name, _)| name == struct_name)
            .unwrap_or_else(|| panic!("struct {struct_name} in {rel}"));
        let open: Vec<&str> = fields
            .iter()
            .filter(|field| field.non_private)
            .map(|field| field.name.as_str())
            .collect();
        assert!(
            open.is_empty(),
            "{rel}::{struct_name} has open non-private field(s): {open:?}; keep ECS component storage closed"
        );
    }

    let game_entity_file = files
        .iter()
        .find(|file| file.rel == "sim/game_entity_state.rs")
        .expect("sim/game_entity_state.rs exists");
    let defs = struct_definitions(&game_entity_file.blanked);
    for struct_name in ["GameEntity", "Seldom"] {
        let (_, fields) = defs
            .iter()
            .find(|(name, _)| name == struct_name)
            .unwrap_or_else(|| panic!("struct {struct_name} in sim/game_entity_state.rs"));
        let mirrors: Vec<&str> = fields
            .iter()
            .map(|field| field.name.as_str())
            .filter(|name| EXTRACTED_HOT_COLUMNS.contains(name))
            .collect();
        assert!(
            mirrors.is_empty(),
            "extracted hot SoA column(s) still appear as mirror field(s) on {struct_name}: {mirrors:?}"
        );
    }
}

#[test]
fn ecs_parallel_phases_take_only_narrow_components() {
    let src_root = super::src_root();
    let files = source_files(&src_root);
    for &rel in HOT_PARALLEL_ECS_MODULES {
        assert!(
            files.iter().any(|file| file.rel == rel),
            "stale HOT_PARALLEL_ECS_MODULES entry: {rel}"
        );
    }
    let violations: Vec<String> = world_fns(files)
        .into_iter()
        .filter(|f| {
            let file = f.key.split(':').next().unwrap_or("");
            HOT_PARALLEL_ECS_MODULES.contains(&file)
        })
        .map(|f| f.key)
        .collect();
    assert!(
        violations.is_empty(),
        "narrow-component ECS module(s) take whole `Simulation`: {violations:#?}"
    );
}

#[test]
fn ecs_entity_subrecords_have_closed_owner_slots() {
    // `GameEntity.building` and `GameEntity.seldom` are pinned out-of-line
    // sub-records in `composition_root_slots_are_owner_types`; verify their
    // own non-private slots remain closed owner structs too.
    const SUBRECORDS: &[&str] = &["BuildingPart", "Seldom"];
    const PINNED: &[(&str, &str, &str)] = &[
        (
            "BuildingPart",
            "tesla_charge",
            "basename collides with superweapon::BuildingCharge DTO; sim/tesla_charging_state.rs::\
             BuildingCharge itself is verified closed in ecs_hot_component_columns_have_closed_ownership",
        ),
        (
            "Seldom",
            "ares",
            "Ares 3.0 extension sub-record stored out of line behind Sparse; its fields keep \
             their own owning modules",
        ),
    ];
    let src_root = super::src_root();
    let files = source_files(&src_root);
    let mut structs: BTreeMap<String, Vec<Vec<FieldDecl>>> = BTreeMap::new();
    for file in files.iter().filter(|file| file.production.is_some()) {
        for (name, fields) in struct_definitions(&file.blanked) {
            structs.entry(name).or_default().push(fields);
        }
    }
    let game_entity_file = files
        .iter()
        .find(|file| file.rel == "sim/game_entity_state.rs")
        .expect("sim/game_entity_state.rs exists");
    let defs = struct_definitions(&game_entity_file.blanked);
    let mut violations = Vec::new();
    let mut pins_used = BTreeSet::new();
    for &record in SUBRECORDS {
        let (_, fields) = defs
            .iter()
            .find(|(name, _)| name == record)
            .unwrap_or_else(|| panic!("struct {record} in sim/game_entity_state.rs"));
        for field in fields.iter().filter(|field| field.non_private) {
            if PINNED
                .iter()
                .any(|&(pinned_rec, slot, _)| pinned_rec == record && slot == field.name)
            {
                pins_used.insert((record, field.name.clone()));
                continue;
            }
            if let Err(why) = owner_type_verdict(&structs, &field.ty) {
                violations.push(format!("{record}.{}: `{}` {why}", field.name, field.ty));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "entity sub-record slots that are not closed owner types: {violations:#?}"
    );
    let stale: Vec<_> = PINNED
        .iter()
        .filter(|&&(rec, slot, _)| !pins_used.contains(&(rec, slot.to_string())))
        .collect();
    assert!(
        stale.is_empty(),
        "stale sub-record PINNED entr(ies): {stale:?}"
    );
}

#[test]
fn cold_frame_orchestrators_stay_disjoint_from_hot_ecs_modules() {
    let src_root = super::src_root();
    let files = source_files(&src_root);
    for &(rel, _) in COLD_FRAME_ORCHESTRATORS {
        assert!(
            files.iter().any(|file| file.rel == rel),
            "stale COLD_FRAME_ORCHESTRATORS entry: {rel}"
        );
        assert!(
            !HOT_PARALLEL_ECS_MODULES.contains(&rel),
            "cold exclusive orchestrator {rel} must not overlap HOT_PARALLEL_ECS_MODULES"
        );
    }
}
