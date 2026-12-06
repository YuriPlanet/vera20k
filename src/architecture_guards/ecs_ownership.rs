//! Deterministic ECS ownership and narrow-component parallel-phase guards.
//!
//! Enforces two invariants as hot per-frame state moves out of `GameEntity`
//! into dense SoA component columns in `EntityStore`:
//! 1. Dense SoA stores (`HotComponents`, `HotRow`, `Columns`) keep every field
//!    private, and extracted hot columns never reappear as duplicate mirror
//!    fields on `GameEntity`.
//! 2. Narrow-component ECS modules and parallel phases listed in
//!    `HOT_PARALLEL_ECS_MODULES` never take `&Simulation` / `&mut Simulation`.

use super::{source_files, struct_definitions, world_fns};
use std::path::Path;

/// Hot per-frame component columns extracted from `GameEntity` into
/// `EntityStore`'s dense SoA storage (`HotComponents`). Each has one
/// authoritative owner; none may reappear on `GameEntity`.
const EXTRACTED_HOT_COLUMNS: &[&str] = &[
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
];

/// Narrow-component ECS modules and parallel pass phases that must never take
/// `&Simulation` or `&mut Simulation`.
const HOT_PARALLEL_ECS_MODULES: &[&str] = &[
    "sim/combat/parallel_fire.rs",
    "sim/entity_store/components.rs",
    "sim/movement/parallel_pass.rs",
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
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = source_files(&src_root);

    for (rel, struct_name) in [
        ("sim/entity_store/components.rs", "HotComponents"),
        ("sim/entity_store/components.rs", "HotRow"),
        ("sim/entity_store.rs", "Columns"),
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
        .find(|file| file.rel == "sim/game_entity.rs")
        .expect("sim/game_entity.rs exists");
    let defs = struct_definitions(&game_entity_file.blanked);
    for struct_name in ["GameEntity", "Seldom"] {
        let (_, fields) = defs
            .iter()
            .find(|(name, _)| name == struct_name)
            .unwrap_or_else(|| panic!("struct {struct_name} in sim/game_entity.rs"));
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
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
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
fn cold_frame_orchestrators_stay_disjoint_from_hot_ecs_modules() {
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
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
