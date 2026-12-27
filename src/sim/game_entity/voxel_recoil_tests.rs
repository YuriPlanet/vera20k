//! Original FireAt/AI instructions establish expectations; no Rust goldens.
//!
//! Re-homed from the deleted `GameEntity` recoil methods (E02): the pure
//! `VoxelRecoil` state corpus is exercised directly on the state type, and
//! the store-API tests exercise the closed `EntityStore` column API
//! (`fire_voxel_recoil`, `record_phobos_voxel_recoil`,
//! `update_voxel_recoil_if_moving`, `voxel_recoil(_at)`,
//! `voxel_recoil_moves(_at)`, `voxel_recoil_is_present`). Presence is
//! construction-only here: tests install rows through
//! `insert_with_hot_and_voxel_recoil`, never through a setter.

use crate::rules::ini_parser::IniSection;
use crate::rules::recoil::{RecoilConfig, RecoilControl};
use crate::sim::entity_store::{EntityStore, HotRow};
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::voxel_recoil_state::{Recoil, VoxelRecoil};
use serde_json::Value;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/voxel_oracle/recoil.json")
}

fn config(native: &Value, name: &str) -> RecoilConfig {
    let row = if name.starts_with("control-") || name == "refire" {
        native["readers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == if name == "refire" { "control-3" } else { name })
            .unwrap()
    } else {
        &native["physical"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap()["layers"][0]
    };
    let keys = row["sections"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    let mut section = IniSection::new(name.into());
    for (key, value) in keys.as_object().unwrap() {
        section.set(key, value.as_str().unwrap());
    }
    let mut config = RecoilConfig::default();
    config.apply_pass(&section);
    config
}

/// Construction staging, as `install_techno_components` does it: `Some`
/// only when the type enables `TurretRecoil`, zeroed from its controls.
fn recoil_from_config(config: RecoilConfig) -> Option<Box<VoxelRecoil>> {
    config
        .enabled()
        .then(|| Box::new(VoxelRecoil::new(config.controls().map(Recoil::new))))
}

fn assert_part(part: &Recoil, native: &Value, context: &str) {
    assert_eq!(
        part.state(),
        native["state"].as_i64().unwrap() as i32,
        "state {context}"
    );
    assert_eq!(
        part.left(),
        native["left"].as_i64().unwrap() as i32,
        "countdown {context}"
    );
    let expected: Vec<_> = native["config"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(part.control().parameters().as_slice(), expected);
    // Rendering only. Original0E7F chops stock8/3 at each f32 store; Rust
    // rounds to nearest. Pin the observed bound without emulating x87.
    for (actual, key) in [(part.step(), "step_bits"), (part.travel(), "travel_bits")] {
        let expected = f32::from_bits(native[key].as_u64().unwrap() as u32);
        // Deliberate rapid refires accumulate another invisible float delta.
        let tolerance = if context.starts_with("refire ") {
            0.0001
        } else {
            0.00002
        };
        assert!(
            (actual - expected).abs() <= tolerance,
            "{context} {key}: {actual} != {expected}"
        );
    }
}

#[test]
fn recoil_original_histories_cover_fire_hold_recovery_and_refire() {
    let native = corpus();
    for row in native["histories"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        let mut recoil = recoil_from_config(config(native, name));
        if let Some(recoil) = &mut recoil {
            recoil.fire();
        }
        for (frame, expected) in row["frames"].as_array().unwrap().iter().enumerate() {
            if frame > 0 {
                if let Some(recoil) = &mut recoil {
                    recoil.update();
                }
                if row["refires"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v.as_u64() == Some(frame as u64))
                {
                    if let Some(recoil) = &mut recoil {
                        recoil.fire();
                    }
                }
            }
            if let Some(recoil) = &recoil {
                for (part, expected) in recoil.parts().iter().zip(expected.as_array().unwrap()) {
                    assert_part(part, expected, &format!("{name} update{frame}"));
                }
            } else {
                assert!(!row["config"]["enabled"].as_bool().unwrap());
                assert!(recoil.is_none());
            }
        }
    }
}

#[test]
fn recoil_original_fireat_gates() {
    let native = corpus();
    for row in native["gates"].as_array().unwrap() {
        let mut section = IniSection::new("T".into());
        section.set(
            "TurretRecoil",
            if row["enabled"].as_bool().unwrap() {
                "yes"
            } else {
                "no"
            },
        );
        let mut config = RecoilConfig::default();
        config.apply_pass(&section);
        let mut recoil = recoil_from_config(config);
        // The store's fire arm gates on `has_turret` before firing.
        if row["has_turret"].as_bool().unwrap()
            && let Some(recoil) = &mut recoil
        {
            recoil.fire();
        }
        for phase in ["armed", "tick"] {
            if phase == "tick" {
                if let Some(recoil) = &mut recoil {
                    recoil.update();
                }
            }
            if let Some(recoil) = &recoil {
                for (part, expected) in recoil.parts().iter().zip(row[phase].as_array().unwrap())
                {
                    assert_part(part, expected, phase);
                }
            } else {
                assert!(recoil.is_none(), "{phase}: disabled keeps no row");
            }
        }
    }
}

#[cfg(target_pointer_width = "64")]
#[test]
fn boxed_recoil_keeps_the_record_ceiling_and_old_wire_encoding() {
    assert_eq!(std::mem::size_of::<VoxelRecoil>(), 64);
    assert_eq!(std::mem::size_of::<Option<Box<VoxelRecoil>>>(), 8);
    let size = std::mem::size_of::<GameEntity>();
    assert!(size <= 848, "GameEntity is {size} bytes");

    let native = corpus();
    let mut recoil = recoil_from_config(config(native, "control-3")).expect("enabled");
    recoil.fire();
    recoil.update();
    let boxed = Some(Box::new(recoil));
    let inline = boxed.as_deref().cloned();
    assert_eq!(
        crate::util::save_codec::serialize(&inline).unwrap(),
        crate::util::save_codec::serialize(&boxed).unwrap()
    );
    let bytes = crate::util::save_codec::serialize(&inline).unwrap();
    let loaded: Option<Box<VoxelRecoil>> =
        crate::util::save_codec::deserialize(&bytes).unwrap();
    let loaded = loaded.expect("recoil round-trips");
    assert_eq!(
        loaded.parts().iter().map(Recoil::travel).collect::<Vec<_>>(),
        boxed.as_deref().unwrap().parts().iter().map(Recoil::travel).collect::<Vec<_>>()
    );
    assert_eq!(
        loaded.parts().iter().any(Recoil::is_moving),
        boxed.as_deref().unwrap().parts().iter().any(Recoil::is_moving)
    );
    // A disabled type serializes as `None`, not a zeroed row.
    let none_bytes =
        crate::util::save_codec::serialize(&Option::<VoxelRecoil>::None).unwrap();
    let loaded_none: Option<Box<VoxelRecoil>> =
        crate::util::save_codec::deserialize(&none_bytes).unwrap();
    assert!(loaded_none.is_none());
}

// --- Store-API tests -------------------------------------------------------

fn recoil_for_test() -> Option<Box<VoxelRecoil>> {
    Some(Box::new(VoxelRecoil::new([
        Recoil::new(RecoilControl::default()),
        Recoil::new(RecoilControl::default()),
    ])))
}

fn insert_with_recoil(store: &mut EntityStore, id: u64, recoil: Option<Box<VoxelRecoil>>) {
    store.insert_with_hot_and_voxel_recoil(
        GameEntity::test_default(id, "HTNK", "Americans", 10, 10),
        HotRow::constructed(0, 100),
        recoil,
    );
}

#[test]
fn store_recoil_some_zeroed_vs_none_and_slot_reads() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 1, recoil_for_test());
    insert_with_recoil(&mut store, 2, None);
    assert!(store.voxel_recoil_is_present(1));
    assert!(!store.voxel_recoil_is_present(2));
    assert!(!store.voxel_recoil_is_present(42));
    // `Some(zeroed)` and `None` both read as the zero fact; presence
    // distinguishes them.
    assert_eq!(store.voxel_recoil(1), ([0.0; 2], false));
    assert_eq!(store.voxel_recoil(2), ([0.0; 2], false));
    assert_eq!(store.voxel_recoil(42), ([0.0; 2], false));
    assert!(!store.voxel_recoil_moves(1));
    let slot = store.slot_of(1).unwrap();
    assert_eq!(store.voxel_recoil_at(slot), ([0.0; 2], false));
    assert!(!store.voxel_recoil_moves_at(slot));
}

#[test]
fn store_recoil_update_only_when_moving_and_fire_gates_has_turret() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 1, recoil_for_test());
    insert_with_recoil(&mut store, 2, None);
    // At rest, `None` and absent rows never update.
    assert!(!store.update_voxel_recoil_if_moving(1), "at rest");
    assert!(!store.update_voxel_recoil_if_moving(2), "None row");
    assert!(!store.update_voxel_recoil_if_moving(42), "absent");
    // `has_turret == false` arms nothing.
    store.fire_voxel_recoil(1, false);
    assert_eq!(store.voxel_recoil(1), ([0.0; 2], false));
    assert!(!store.voxel_recoil_moves(1));
    // A real arm advances exactly one frame and reports it.
    store.fire_voxel_recoil(1, true);
    assert!(store.voxel_recoil_moves(1));
    assert!(store.update_voxel_recoil_if_moving(1));
    assert_eq!(store.voxel_recoil(1), ([2.0; 2], true));
    let slot = store.slot_of(1).unwrap();
    assert!(store.voxel_recoil_moves_at(slot));
}

#[test]
fn store_recoil_phobos_zeroes_then_arms_and_stock_refire_preserves_travel() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 1, recoil_for_test());
    insert_with_recoil(&mut store, 2, recoil_for_test());
    store.fire_voxel_recoil(1, true);
    assert!(store.update_voxel_recoil_if_moving(1));
    assert_eq!(store.voxel_recoil(1), ([2.0; 2], true));
    // Stock refire preserves travel.
    store.fire_voxel_recoil(1, true);
    assert_eq!(store.voxel_recoil(1), ([2.0; 2], true));
    // Phobos zeroes travel, then arms.
    store.fire_voxel_recoil(2, true);
    assert!(store.update_voxel_recoil_if_moving(2));
    assert_eq!(store.voxel_recoil(2), ([2.0; 2], true));
    store.record_phobos_voxel_recoil(2, true);
    assert_eq!(store.voxel_recoil(2), ([0.0; 2], true));
    assert!(store.update_voxel_recoil_if_moving(2));
    assert_eq!(store.voxel_recoil(2), ([2.0; 2], true));
    // Phobos arm is gated on `has_turret` too.
    store.record_phobos_voxel_recoil(2, false);
    assert_eq!(store.voxel_recoil(2), ([2.0; 2], true));
}
