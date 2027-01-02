//! Original FireAt/AI instructions establish expectations; no Rust goldens.
//! Every case runs the column's own API on a row construction would install.
use super::*;
use crate::rules::ini_parser::IniSection;
use crate::rules::recoil::RecoilConfig;
use crate::sim::entity_store::HotRow;
use crate::sim::game_entity_state::GameEntity;
use serde_json::Value;

const ID: u64 = 1;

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

/// A store holding object [`ID`] with the recoil its type's `config` gives it.
fn store_for(config: RecoilConfig) -> EntityStore {
    store_with(VoxelRecoil::for_type(config))
}

fn store_with(recoil: Option<Box<VoxelRecoil>>) -> EntityStore {
    let mut store = EntityStore::new();
    store.insert_with_hot_and_voxel_recoil(
        GameEntity::test_default(ID, "T", "French", 10, 10),
        HotRow::constructed(0, 100),
        recoil,
        None,
        crate::sim::combat::parasite_state::FootParasite::UNLINKED,
    );
    store
}

fn row(store: &EntityStore) -> &Option<Box<VoxelRecoil>> {
    store.voxel_recoil_slot_at(store.slot_of(ID).unwrap())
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
    for history in native["histories"].as_array().unwrap() {
        let name = history["name"].as_str().unwrap();
        let mut store = store_for(config(native, name));
        store.fire_voxel_recoil(ID, true);
        for (frame, expected) in history["frames"].as_array().unwrap().iter().enumerate() {
            if frame > 0 {
                store.update_voxel_recoil_if_moving(ID);
                if history["refires"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v.as_u64() == Some(frame as u64))
                {
                    store.fire_voxel_recoil(ID, true);
                }
            }
            if let Some(recoil) = row(&store) {
                for (part, expected) in recoil.parts().iter().zip(expected.as_array().unwrap()) {
                    assert_part(part, expected, &format!("{name} update{frame}"));
                }
            } else {
                assert!(!history["config"]["enabled"].as_bool().unwrap());
                assert_eq!(store.voxel_recoil(ID), ([0.0; 2], false));
            }
        }
    }
}

#[test]
fn recoil_original_fireat_gates() {
    let native = corpus();
    for gate in native["gates"].as_array().unwrap() {
        let enabled = gate["enabled"].as_bool().unwrap();
        let mut section = IniSection::new("T".into());
        section.set("TurretRecoil", if enabled { "yes" } else { "no" });
        let mut config = RecoilConfig::default();
        config.apply_pass(&section);
        let mut store = store_for(config);
        assert_eq!(store.voxel_recoil_is_present(ID), enabled);
        store.fire_voxel_recoil(ID, gate["has_turret"].as_bool().unwrap());
        for phase in ["armed", "tick"] {
            if phase == "tick" {
                store.update_voxel_recoil_if_moving(ID);
            }
            if let Some(recoil) = row(&store) {
                for (part, expected) in recoil.parts().iter().zip(gate[phase].as_array().unwrap()) {
                    assert_part(part, expected, phase);
                }
            } else {
                assert_eq!(store.voxel_recoil(ID), ([0.0; 2], false));
            }
        }
    }
}

#[cfg(target_pointer_width = "64")]
#[test]
fn phobos_extra_recoil_selects_by_burst_and_stays_off_the_wire() {
    // Ext/Unit/Body.cpp:423-460 RecordRecoilData picks the turret component
    // by BurstPerTurret and the barrel component by burst modulo the slot
    // count; every non-primary pick arms the corresponding extra array entry.
    for (burst, expected) in [
        (0, (None, None)),
        (1, (None, Some(0))),
        (2, (Some(0), Some(1))),
        (3, (Some(0), Some(2))),
        (4, (None, None)),
        (5, (None, Some(0))),
        (6, (Some(0), Some(1))),
        (7, (Some(0), Some(2))),
    ] {
        assert_eq!(
            crate::sim::game_entity::voxel_recoil_state::phobos_extra_selection(burst, 2, 1, 1),
            expected,
            "burst {burst}"
        );
    }

    let mut section = IniSection::new("T".into());
    section.set("TurretRecoil", "yes");
    section.set("TurretTravel", "2");
    section.set("TurretCompressFrames", "3");
    section.set("TurretHoldFrames", "2");
    section.set("TurretRecoverFrames", "5");
    section.set("BarrelTravel", "8");
    let mut cfg = RecoilConfig::default();
    cfg.apply_pass(&section);
    let mut store = store_for(cfg);
    store.record_phobos_voxel_recoil_burst(ID, true, 2, 2, cfg, 1, 1);
    assert_eq!(store.voxel_recoil(ID).0, [0.0, 0.0]);
    assert!(store.voxel_recoil(ID).1);
    let state = store
        .voxel_recoil_extras_state(ID)
        .expect("extras materialised");
    assert_eq!(state.extra_turrets().len(), 1);
    assert_eq!(state.extra_barrels().len(), 3);
    assert!(state.extra_turrets()[0].is_moving());
    assert!(state.extra_barrels()[1].is_moving());
    assert_eq!(state.extra_barrels()[0].travel(), 0.0);

    // Extra components are presentation-only: the primary wire payload is
    // byte-identical while only extras are armed, and a reload starts them
    // at rest.
    let armed_wire = crate::util::save_codec::serialize(row(&store)).unwrap();
    let mut fresh = store_for(cfg);
    assert_eq!(
        armed_wire,
        crate::util::save_codec::serialize(row(&fresh)).unwrap()
    );
    let loaded: Option<Box<VoxelRecoil>> =
        crate::util::save_codec::deserialize(&armed_wire).unwrap();
    let loaded_store = store_with(loaded);
    assert!(loaded_store.voxel_recoil_extras_state(ID).is_none());

    let mut frames = 0;
    while store.update_voxel_recoil_if_moving(ID) {
        frames += 1;
        assert!(frames < 1000, "extra recoil never settled");
    }
    assert!(frames > 0);
    assert!(!store.voxel_recoil_moves(ID));
    assert!(!store.voxel_recoil(ID).1);
    fresh.record_phobos_voxel_recoil_burst(ID, true, 3, 2, cfg, 1, 1);
    assert!(fresh.voxel_recoil_extras_state(ID).is_some());
}

#[cfg(target_pointer_width = "64")]
#[test]
fn boxed_recoil_keeps_the_record_ceiling_and_old_wire_encoding() {
    assert_eq!(std::mem::size_of::<VoxelRecoil>(), 64);
    assert_eq!(std::mem::size_of::<Option<Box<VoxelRecoil>>>(), 8);
    let size = std::mem::size_of::<GameEntity>();
    assert!(size <= 848, "GameEntity is {size} bytes");

    let mut store = store_for(config(corpus(), "control-3"));
    store.fire_voxel_recoil(ID, true);
    store.update_voxel_recoil_if_moving(ID);
    let boxed = row(&store);
    let inline = boxed.as_deref().cloned();
    let bytes = crate::util::save_codec::serialize(&inline).unwrap();
    assert_eq!(bytes, crate::util::save_codec::serialize(boxed).unwrap());
    let loaded: Option<Box<VoxelRecoil>> = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(store_with(loaded).voxel_recoil(ID), store.voxel_recoil(ID));

    let disabled = store_for(RecoilConfig::default());
    assert_eq!(
        crate::util::save_codec::serialize(row(&disabled)).unwrap(),
        crate::util::save_codec::serialize(&Option::<VoxelRecoil>::None).unwrap()
    );
}
