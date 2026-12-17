//! Original FireAt/AI instructions establish expectations; no Rust goldens.
use super::*;
use crate::rules::ini_parser::IniSection;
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
        let mut entity = GameEntity::test_default(1, name, "French", 10, 10);
        entity.initialize_voxel_recoil(config(&native, name));
        entity.fire_voxel_recoil(true);
        for (frame, expected) in row["frames"].as_array().unwrap().iter().enumerate() {
            if frame > 0 {
                entity.update_voxel_recoil();
                if row["refires"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v.as_u64() == Some(frame as u64))
                {
                    entity.fire_voxel_recoil(true);
                }
            }
            if let Some(recoil) = &entity.attachments().voxel_recoil {
                for (part, expected) in recoil.parts().iter().zip(expected.as_array().unwrap()) {
                    assert_part(part, expected, &format!("{name} update{frame}"));
                }
            } else {
                assert!(!row["config"]["enabled"].as_bool().unwrap());
                assert_eq!(entity.voxel_recoil(), ([0.0; 2], false));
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
        let mut entity = GameEntity::test_default(1, "T", "French", 10, 10);
        let mut config = RecoilConfig::default();
        config.apply_pass(&section);
        entity.initialize_voxel_recoil(config);
        entity.fire_voxel_recoil(row["has_turret"].as_bool().unwrap());
        for phase in ["armed", "tick"] {
            if phase == "tick" {
                entity.update_voxel_recoil();
            }
            if let Some(recoil) = &entity.attachments().voxel_recoil {
                for (part, expected) in recoil.parts().iter().zip(row[phase].as_array().unwrap()) {
                    assert_part(part, expected, phase);
                }
            } else {
                assert_eq!(entity.voxel_recoil(), ([0.0; 2], false));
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
    let mut entity = GameEntity::test_default(1, "control-3", "French", 10, 10);
    entity.initialize_voxel_recoil(config(&native, "control-3"));
    entity.fire_voxel_recoil(true);
    entity.update_voxel_recoil();
    let boxed = entity.attachments().voxel_recoil.clone();
    let inline = boxed.as_deref().cloned();
    assert_eq!(
        crate::util::save_codec::serialize(&inline).unwrap(),
        crate::util::save_codec::serialize(&boxed).unwrap()
    );
    let bytes = crate::util::save_codec::serialize(&inline).unwrap();
    let loaded: Option<Box<VoxelRecoil>> = crate::util::save_codec::deserialize(&bytes).unwrap();
    let mut restored = GameEntity::test_default(2, "control-3", "French", 10, 10);
    restored.attachments_mut().voxel_recoil = loaded;
    assert_eq!(restored.voxel_recoil(), entity.voxel_recoil());

    let disabled = GameEntity::test_default(3, "T", "French", 10, 10);
    assert_eq!(
        crate::util::save_codec::serialize(&disabled.attachments().voxel_recoil).unwrap(),
        crate::util::save_codec::serialize(&Option::<VoxelRecoil>::None).unwrap()
    );
}
