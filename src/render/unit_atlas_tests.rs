use super::*;

fn needed_unit_keys(
    demand: &UnitAtlasDemand,
    assets: &AssetManager,
    rules: Option<&RuleSet>,
) -> (
    HashSet<UnitSpriteKey>,
    BTreeMap<(smol_str::SmolStr, VxlLayer, i32), u32>,
) {
    let mut sources = VoxelModels::new(assets, rules);
    let mut keys = HashSet::new();
    let mut counts = BTreeMap::new();
    for (name, ground) in frames::variants(demand, rules) {
        let frames = frames::ModelFrames::load(
            &name,
            ground,
            sources.resolve(&name).as_deref(),
            assets,
            rules,
        );
        keys.extend(frames.keys(&name));
        counts.extend(
            frames
                .counts()
                .map(|(layer, gun, count)| ((name.clone(), layer, gun), count)),
        );
    }
    (keys, counts)
}
use crate::rules::ini_parser::IniFile;
use crate::rules::voxel_frame_catalog::draws_turret_parts;

#[test]
fn nighthawk_raster_anchor_is_shared_by_atlas_live_depth_and_posed_draws() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().unwrap();
    let model = UnitModel::load(&assets, "SHAD", Some(&battle.rules)).unwrap();
    let mut key = UnitSpriteKey {
        type_id: "SHAD".into(),
        turret_index: 0,
        facing: 13 * vxl_raster::UNIT_FACING_STEP,
        layer: VxlLayer::Composite,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    assert_eq!(model.animation_anchor(&key), None);
    key.frame = 1;
    assert_eq!(model.animation_anchor(&key), Some(2));
    let (_, posed, _) = model
        .pose_draw(&key, PoseTilt::Jumpjet([0.1, 0.]), true)
        .unwrap();
    assert_eq!(posed.anchor_section, Some(2));

    let (cached, _) = model.buffered_body(&key, None).unwrap();
    let mut from_cache = [0; 65536];
    cached.apply(&mut from_cache, None);
    let mut live = [0; 65536];
    let (sprite, _) = model
        .render_depth_tested(&key, None, Some(&mut live), true)
        .unwrap();
    assert!(sprite.hd.is_some());
    assert!(from_cache == live && live.iter().any(|&z| z != 0));

    key.layer = VxlLayer::Shadow;
    assert_eq!(model.animation_anchor(&key), None);
    key.layer = VxlLayer::Composite;
    let mut other = UnitModel::load(&assets, "SCHP", Some(&battle.rules)).unwrap();
    other.type_id = "SHAD".into();
    assert_eq!(other.animation_anchor(&key), None);
}

#[test]
fn retail_jumpjet_unit_demand_includes_native_shadow_stencils() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("retail assets for the loaded rules");
    let object = battle.rules.object("ZEP").expect("retail Kirov");
    assert_eq!(
        object.locomotor,
        crate::rules::locomotor_type::LocomotorKind::Jumpjet
    );
    assert!(object.considered_aircraft);
    assert!(!object.no_shadow);
    assert_eq!(object.voxel_shadow_index(), 0);
    let demand = UnitAtlasDemand {
        air: BTreeSet::from(["ZEP".to_string()]),
        ..Default::default()
    };
    let (keys, _) = needed_unit_keys(&demand, &assets, Some(&battle.rules));
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/unit_shadow.json",
    ))
    .unwrap();
    let model = UnitModel::load(&assets, "ZEP", Some(&battle.rules)).unwrap();
    for case in fixture["retail"]["cases"].as_array().unwrap() {
        let caller = &fixture["callers"][case["caller"].as_u64().unwrap() as usize];
        assert!(caller["draw_admitted"].as_bool().unwrap());
        assert!(!caller["body_mask_present"].as_bool().unwrap());
        let key = UnitSpriteKey {
            type_id: "ZEP".into(),
            turret_index: 0,
            facing: vxl_raster::voxel_facing_step_u16(
                caller["input"]["primary"].as_u64().unwrap() as u16
            ) * 8,
            layer: VxlLayer::Shadow,
            frame: 0,
            slope_type: caller["input"]["slope"].as_u64().unwrap_or(0) as u8,
            barrel_pitch: 0,
        };
        assert!(keys.contains(&key), "Unit73C5C4 requires {key:?}");
        let mut grounded = key.clone();
        grounded.frame |= GROUNDED_SHADOW_FRAME_FLAG;
        assert!(
            keys.contains(&grounded),
            "ground mask must not occupy the flight stencil"
        );
        let (_, bounds) = model
            .render(&key, None, None, &mut None, false)
            .expect("native Kirov shadow");
        let rect = &case["rect"];
        assert_eq!(
            bounds,
            Some([0, 1, 4, 5].map(|i| rect[i].as_i64().unwrap() as i32))
        );
    }
}

/// A Magnetron's `IsLocomotor=` Jumpjet lifts any vehicle, whose shadow
/// Unit73C1D2's suffix then draws at the slope of the cell below (base
/// Shadow_Matrix 0x0055A7D0): unmasked high above it, and in the grounded
/// entry (73C468) on the ground. A Hover victim and a Drive victim over a
/// ramp both need a resident native stencil for each.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_lifted_vehicles_keep_native_shadow_stencils_on_their_cell_slope() {
    use crate::render::foot_depth::DepthCell;
    use crate::render::unit_shadow::{UnitShadowContext, pose};
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("retail assets for the loaded rules");
    let [x, y] = [10 * 256 + 128; 2];
    for (type_id, ramp) in [("ROBO", 0), ("HTNK", 1)] {
        let demand = UnitAtlasDemand {
            ground: BTreeSet::from([type_id.to_string()]),
            ..Default::default()
        };
        let (keys, _) = needed_unit_keys(&demand, &assets, Some(&battle.rules));
        let model = UnitModel::load(&assets, type_id, Some(&battle.rules)).unwrap();
        let floor = crate::util::lepton::ground_height_leptons(0, ramp, x, y).unwrap();
        for height in [0, 500] {
            let key = pose(
                UnitShadowContext {
                    xyz: [x, y, floor + height],
                    on_bridge: false,
                    marked: true,
                    primary_facing: 0x4000,
                },
                |coord| DepthCell {
                    coord,
                    ramp,
                    ..Default::default()
                },
            )
            .unwrap()
            .key(type_id);
            assert!(keys.contains(&key), "{key:?} resident");
            let (_, bounds) = model.render(&key, None, None, &mut None, false).unwrap();
            assert!(bounds.is_some(), "{key:?} native stencil");
        }
    }
}

/// Aircraft DrawIt4148A0 reaches the shared Foot shadow owner. An ordinary
/// retail Harrier therefore needs a shadow resident alongside its body.
#[test]
fn retail_fly_aircraft_demand_includes_ground_shadow() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("retail assets for the loaded rules");
    let object = battle.rules.object("ORCA").expect("retail Harrier");
    assert_eq!(
        object.locomotor,
        crate::rules::locomotor_type::LocomotorKind::Fly
    );
    assert!(!object.no_shadow);
    let demand = UnitAtlasDemand {
        air: BTreeSet::from(["ORCA".to_string()]),
        ..Default::default()
    };
    let (keys, _) = needed_unit_keys(&demand, &assets, Some(&battle.rules));
    assert!(
        keys.iter()
            .any(|key| key.type_id == "ORCA" && key.layer == VxlLayer::Shadow),
        "Aircraft DrawIt requires the resident ground-shadow stencil"
    );
    let model = UnitModel::load(&assets, "ORCA", Some(&battle.rules)).unwrap();
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/aircraft_shadow.json",
    ))
    .unwrap();
    let native = &fixture["retail"]["cases"][0];
    assert_eq!(
        voxel_image_id("ORCA", Some(&battle.rules)),
        fixture["retail"]["image"].as_str().unwrap()
    );
    let key = UnitSpriteKey {
        type_id: "ORCA".into(),
        turret_index: 0,
        facing: 0,
        layer: VxlLayer::Shadow,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let (sprite, bounds) = model.render(&key, None, None, &mut None, false).unwrap();
    let rect: Vec<i32> = native["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(bounds, Some([rect[0], rect[1], rect[4], rect[5]]));
    let mut expected = vec![0u8; 65536];
    for p in native["pixels"].as_array().unwrap() {
        expected[p[0].as_u64().unwrap() as usize] = p[1].as_u64().unwrap() as u8;
    }
    let cropped: Vec<u8> = (rect[3]..rect[3] + rect[5])
        .flat_map(|y| {
            let start = (y * 256 + rect[2]) as usize;
            expected[start..start + rect[4] as usize].iter().copied()
        })
        .collect();
    assert_eq!(
        sprite.palette_indices, cropped,
        "production UnitModel native ORCA stencil"
    );
    for name in ["V3ROCKET", "DMISL", "CMISL"] {
        if let Some(missile) = battle.rules.object(name) {
            eprintln!(
                "retail {name}: NoShadow={} ConsideredAircraft={} ShadowIndex={}",
                missile.no_shadow,
                missile.considered_aircraft,
                missile.voxel_shadow_index()
            );
        }
    }
}

/// The eight retail building guns exercise B8+C0, B8-only, and C0-only
/// loader arms. The Grand Cannon's long gun is GTGCANBARL, while SAM itself
/// occupies C0 and must not be synthesized as a vehicle hull or B8 turret.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_building_voxel_turrets_load_their_native_barrels() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    for (building, turret, barrel) in [
        ("GTGCAN", Some("GTGCANTUR"), Some("GTGCANBARL")),
        ("NAFLAK", Some("FLAKTUR"), None),
        ("YAREFN", Some("SMINTUR"), None),
        ("NASAM", None, Some("SAM")),
        ("NALASR", None, Some("LASER")),
        ("YAGGUN", None, Some("YAGGUN")),
        ("CAOUTP", None, Some("OUTP")),
        ("CAEAST02", None, Some("CAHEAD")),
    ] {
        let object = battle.rules.object(building).expect(building);
        assert!(object.turret_anim_is_voxel, "{building}");
        for image in turret.into_iter().chain(barrel) {
            for extension in ["VXL", "HVA"] {
                let file = format!("{image}.{extension}");
                assert!(assets.get_ref(&file).is_some(), "{file}");
            }
        }
        let model = UnitModel::load(&assets, building, Some(&battle.rules))
            .unwrap_or_else(|| panic!("{building} should load its TurretAnim model"));
        assert!(model.body.is_none(), "{building} has an SHP hull");
        assert_eq!(
            model.gun_parts(0).0.is_some(),
            turret.is_some(),
            "{building}"
        );
        assert_eq!(
            model.gun_parts(0).1.is_some(),
            barrel.is_some(),
            "{building}"
        );
        let layers = seed_layers_for(&assets, building, Some(&battle.rules));
        assert_eq!(layers.contains(&(VxlLayer::Turret, 0)), turret.is_some());
        assert_eq!(layers.contains(&(VxlLayer::Barrel, 0)), barrel.is_some());
        assert_eq!(
            layers.len(),
            usize::from(turret.is_some()) + usize::from(barrel.is_some())
        );
    }
}

#[test]
fn building_voxel_filenames_match_original_loader_execution() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/building_barrel.json",
    ))
    .unwrap();
    for case in native["loader_cases"].as_array().unwrap() {
        if case["prior"] == true || case["barrel_anim_is_voxel"] == true {
            continue;
        }
        let name = case["name"].as_str().unwrap();
        let enabled = case["turret_anim_is_voxel"].as_bool().unwrap();
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[BuildingTypes]\n0=BUILDING\n[BUILDING]\nTurretAnim={name}\nTurretAnimIsVoxel={enabled}\n"
        ))).unwrap();
        let mut requested = Vec::new();
        if let Some((turret, barrel)) = building_voxel_names("BUILDING", Some(&rules)) {
            requested.extend(
                turret
                    .into_iter()
                    .chain([barrel])
                    .map(|base| format!("{base}.VXL")),
            );
        }
        let expected: Vec<_> = case["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["event"] == "available")
            .map(|event| event["name"].as_str().unwrap().to_uppercase())
            .collect();
        assert_eq!(requested, expected, "{case}");
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_building_gun_atlas_covers_frames_and_elevation_without_voxel_hulls() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    let buildings: BTreeSet<String> = battle
        .rules
        .building_ids
        .iter()
        .filter(|id| building_voxel_names(id, Some(&battle.rules)).is_some())
        .cloned()
        .collect();
    assert_eq!(buildings.len(), 8);
    let demand = UnitAtlasDemand {
        turrets: buildings,
        ..Default::default()
    };
    let (keys, frames) = needed_unit_keys(&demand, &assets, Some(&battle.rules));
    assert!(keys.iter().all(|key| key.slope_type == 0
        && key.turret_index == 0
        && matches!(key.layer, VxlLayer::Turret | VxlLayer::Barrel)));
    let cannon_barrels: Vec<_> = keys
        .iter()
        .filter(|key| key.type_id == "GTGCAN" && key.layer == VxlLayer::Barrel)
        .collect();
    assert_eq!(cannon_barrels.len(), 64);
    assert!(cannon_barrels.iter().all(|key| key.frame == 0));
    assert_eq!(
        cannon_barrels
            .iter()
            .map(|key| key.barrel_pitch)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([-1, 0])
    );
    let gattling_frames = frames[&("YAGGUN".into(), VxlLayer::Barrel, 0)];
    assert!(
        gattling_frames > 1,
        "retail Gattling Cannon has animated C0"
    );
    assert_eq!(
        keys.iter()
            .filter(|key| key.type_id == "YAGGUN")
            .map(|key| key.frame)
            .collect::<BTreeSet<_>>(),
        (0..gattling_frames).collect()
    );

    let model = UnitModel::load(&assets, "GTGCAN", Some(&battle.rules)).unwrap();
    let vpl = VplFile::from_bytes(assets.get_ref("VOXELS.VPL").unwrap()).unwrap();
    let mut pose = None;
    let key = UnitSpriteKey {
        type_id: "GTGCAN".into(),
        turret_index: 0,
        facing: 64,
        layer: VxlLayer::Barrel,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let (level, _) = model
        .render(&key, Some(&vpl), None, &mut pose, false)
        .unwrap();
    let (raised, _) = model
        .render(
            &UnitSpriteKey {
                barrel_pitch: -1,
                ..key
            },
            Some(&vpl),
            None,
            &mut pose,
            false,
        )
        .unwrap();
    assert_ne!(
        (level.width, level.height, level.palette_indices),
        (raised.width, raised.height, raised.palette_indices),
        "the barrel really pitches"
    );
}

/// The IFV's four retail gun assemblies must all be resident before its
/// passenger changes. Its hull and shadow are shared across those assemblies.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_ifv_atlas_covers_all_turrets_without_replicating_its_hull() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    let object = battle.rules.object("FV").expect("retail IFV");
    assert_eq!(object.turret_count, 4);
    assert!(!object.is_gattling);
    let demand = UnitAtlasDemand {
        ground: BTreeSet::from(["FV".to_string()]),
        ..UnitAtlasDemand::default()
    };
    let (keys, _) = needed_unit_keys(&demand, &assets, Some(&battle.rules));
    let mut source = VoxelModels::new(&assets, Some(&battle.rules));
    let catalog = frames::ModelFrames::load(
        "FV",
        true,
        source.resolve("FV").as_deref(),
        &assets,
        Some(&battle.rules),
    );
    let body = keys.iter().find(|k| k.layer == VxlLayer::Body).unwrap();
    assert!(catalog.admits(body));
    // The rows of the straight ramps with Phobos on.
    for slope_type in 21..=24 {
        assert!(catalog.admits(&UnitSpriteKey {
            slope_type,
            ..body.clone()
        }));
    }
    for absent in [
        UnitSpriteKey {
            slope_type: 25,
            ..body.clone()
        },
        UnitSpriteKey {
            facing: 1,
            ..body.clone()
        },
        UnitSpriteKey {
            slope_type: 17,
            ..body.clone()
        },
        UnitSpriteKey {
            barrel_pitch: 1,
            ..body.clone()
        },
        UnitSpriteKey {
            turret_index: 1,
            ..body.clone()
        },
        UnitSpriteKey {
            frame: 1,
            ..body.clone()
        },
    ] {
        assert!(!catalog.admits(&absent), "{absent:?}");
    }
    let count = |layer| keys.iter().filter(|key| key.layer == layer).count();
    assert_eq!(count(VxlLayer::Body), 32 * 17);
    // Flight and grounded stencils for the Magnetron's lift.
    assert_eq!(count(VxlLayer::Shadow), 2 * 32 * 17);
    assert_eq!(count(VxlLayer::Turret), 4 * 32 * 17);
    assert_eq!(
        keys.iter()
            .filter(|key| key.layer == VxlLayer::Turret)
            .map(|key| key.turret_index)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([0, 1, 2, 3])
    );
    assert!(
        keys.iter()
            .filter(|key| matches!(key.layer, VxlLayer::Body | VxlLayer::Shadow))
            .all(|key| key.turret_index == 0)
    );
}

#[test]
fn indexed_turret_names_and_draw_admission_match_native_controls() {
    use crate::rules::voxel_frame_catalog::voxel_turret_index;
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/ifv_turret_switching.json",
    ))
    .expect("native IFV corpus");
    for row in native["draw"]["filenames"].as_array().unwrap() {
        let layer = match row["part"].as_str().unwrap() {
            "turret" => VxlLayer::Turret,
            "barrel" => VxlLayer::Barrel,
            other => panic!("unknown gun part {other}"),
        };
        assert_eq!(
            voxel_gun_basename("FV", layer, row["index"].as_i64().unwrap() as i32),
            row["native_basename"].as_str().unwrap(),
            "{row}"
        );
    }
    for row in native["draw"]["rows"].as_array().unwrap() {
        let count = row["turret_count"].as_i64().unwrap();
        let gattling = row["is_gattling"].as_bool().unwrap();
        let turret = row["turret"].as_bool().unwrap();
        let current = row["selected_index"].as_i64().unwrap() as i32;
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=FV\n[FV]\nTurretCount={count}\nIsGattling={gattling}\nTurret={turret}\n"
        )))
        .unwrap();
        assert_eq!(
            draws_turret_parts("FV", Some(&rules), current),
            row["gun_branch"].as_bool().unwrap(),
            "{row}"
        );
        if !row["result"].is_null() {
            assert_eq!(
                voxel_turret_index("FV", Some(&rules), current),
                row["result"]["selected"].as_i64().unwrap() as i32,
                "{row}"
            );
        }
    }
}

/// Byte identity is retail evidence; distinct raster outputs and unchanged
/// hull/shadow pixels are Rust regression checks, not native raster parity.
#[test]
fn retail_ifv_models_draw_four_distinct_guns_and_share_body_and_shadow() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    use crate::util::sha256::sha256_hex;
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/ifv_turret_switching.json",
    ))
    .unwrap();
    for row in native["physical"]["assets"].as_array().unwrap() {
        if row["present_in_extract"] == true {
            let file = row["file"].as_str().unwrap();
            let bytes = assets
                .get_ref(file)
                .unwrap_or_else(|| panic!("retail {file}"));
            assert_eq!(sha256_hex(bytes), row["sha256"].as_str().unwrap(), "{file}");
        }
    }
    let model = UnitModel::load(&assets, "FV", Some(&battle.rules)).expect("retail IFV");
    assert_eq!(model.guns.len(), 4);
    let vpl = VplFile::from_bytes(assets.get_ref("VOXELS.VPL").unwrap()).unwrap();
    let mut pose = None;
    let mut key = UnitSpriteKey {
        type_id: "FV".into(),
        turret_index: 0,
        facing: 64,
        layer: VxlLayer::Body,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let (body, body_bounds) = model
        .render(&key, Some(&vpl), None, &mut pose, false)
        .unwrap();
    let mut guns = BTreeSet::new();
    for index in 0..4 {
        key.layer = VxlLayer::Turret;
        key.turret_index = index;
        let (sprite, bounds) = model
            .render(&key, Some(&vpl), None, &mut pose, false)
            .unwrap();
        assert!(bounds.is_some(), "FV turret {index}");
        guns.insert((sprite.width, sprite.height, sprite.palette_indices));
    }
    assert_eq!(guns.len(), 4, "all four retail IFV turrets must differ");
    for index in [-1, 4, i32::MAX] {
        key.turret_index = index;
        assert!(
            model
                .render(&key, Some(&vpl), None, &mut pose, false)
                .is_none()
        );
    }
    key.turret_index = 0;
    key.layer = VxlLayer::Body;
    let (body_after, bounds_after) = model
        .render(&key, Some(&vpl), None, &mut pose, false)
        .unwrap();
    assert_eq!(body.palette_indices, body_after.palette_indices);
    assert_eq!(body_bounds, bounds_after);
    key.layer = VxlLayer::Shadow;
    let (shadow, shadow_bounds) = model
        .render(&key, Some(&vpl), None, &mut pose, false)
        .unwrap();
    for index in 1..4 {
        // Production keys canonicalize Shadow to zero. The raster itself
        // also remains independent of the selected turret's geometry.
        key.turret_index = index;
        let (other, bounds) = model
            .render(&key, Some(&vpl), None, &mut pose, false)
            .unwrap();
        assert_eq!(shadow.palette_indices, other.palette_indices);
        assert_eq!(shadow_bounds, bounds);
    }
}

#[test]
fn indexed_model_loader_requires_turret_pairs_but_allows_absent_barrels() {
    use crate::map::source::test_support::TestDirectory;
    use crate::rules::retail_ini_fixture::retail_assets;
    let Some((_, assets)) = retail_assets() else {
        return;
    };
    for (name, turret, gattling, missing, bad_barrel, expected_guns) in [
        ("valid", true, false, None, false, Some(2)),
        // ObjectType5F827E/5F8287 branches before the indexed loop: a
        // Turret=no Unit never loads FVTUR1, regardless of TurretCount.
        ("no-turret-flag", false, false, None, true, Some(0)),
        (
            "missing-turret",
            true,
            false,
            Some("FVTUR1.VXL"),
            false,
            None,
        ),
        ("missing-hva", true, false, Some("FVTUR1.HVA"), false, None),
        ("bad-barrel", true, false, None, true, None),
        ("gattling", true, true, Some("FVTUR1.VXL"), false, Some(1)),
    ] {
        let directory = TestDirectory::new(&format!("indexed-voxel-{name}"));
        for file in [
            "FV.VXL",
            "FV.HVA",
            "FVTUR.VXL",
            "FVTUR.HVA",
            "FVTUR1.VXL",
            "FVTUR1.HVA",
        ] {
            if Some(file) != missing {
                std::fs::write(directory.path().join(file), assets.get_ref(file).unwrap()).unwrap();
            }
        }
        if bad_barrel {
            // A valid voxel with no companion HVA: the required-pair failure
            // is independent of which retail geometry supplies the VXL bytes.
            std::fs::write(
                directory.path().join("FVBARL1.VXL"),
                assets.get_ref("FVTUR1.VXL").unwrap(),
            )
            .unwrap();
        }
        let fixture = AssetManager::from_loose_root_for_test(directory.path());
        let art = IniFile::from_str("[FV]\nVoxel=yes\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=FV\n[FV]\nTurretCount=2\nTurret={turret}\nIsGattling={gattling}\n"
        )), &art)
        .unwrap();
        rules.install_art_fixture(crate::rules::art_data::ArtRegistry::from_ini(&art));
        assert_eq!(
            UnitModel::load(&fixture, "FV", Some(&rules)).map(|model| model.guns.len()),
            expected_guns,
            "{name}"
        );
    }
}

/// VoxelAnim749CCF/749DCE submit one physical section to the existing
/// shadow/body owners, without HVA; 749D9F still selects section0's lighting.
#[test]
fn tumble_selects_one_physical_section_for_body_and_shadow() {
    let fixture = crate::test_fixture::json("tools/voxel_oracle/aircraft_shadow.json");
    let decode = |key| {
        fixture["generated"][key]
            .as_str()
            .unwrap()
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect::<Vec<_>>()
    };
    let mut bytes = decode("vxl");
    let tailers = bytes.len() - 4 * 92;
    // Authored input: give the selected limb its own bounds so using section0
    // for either crop or shadow is observable. No numeric golden is invented.
    for offset in [64, 76] {
        let at = tailers + 2 * 92 + offset;
        let value = f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) + 12.0;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let directory = crate::map::source::test_support::TestDirectory::new("tumble-section");
    std::fs::write(directory.path().join("MULTI.VXL"), &bytes).unwrap();
    std::fs::write(directory.path().join("MULTI.HVA"), decode("hva")).unwrap();
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let model = UnitModel::load(&assets, "MULTI", None).unwrap();
    let vpl = VplFile::from_bytes(&decode("vpl")).unwrap();
    let matrix = vxl_raster::projectile_voxel_matrix(
        crate::sim::projectile::ProjectileVelocity::new(3, -2, 1).native(),
    )
    .unwrap();
    let (body, shadow) = UnitModel::render_tumble(
        model.body.as_ref().unwrap(),
        2,
        matrix,
        Some(&vpl),
        false,
        None,
        false,
    )
    .unwrap();
    let shadow = shadow.unwrap();
    let (other, other_shadow) = UnitModel::render_tumble(
        model.body.as_ref().unwrap(),
        0,
        matrix,
        Some(&vpl),
        false,
        None,
        false,
    )
    .unwrap();
    let other_shadow = other_shadow.unwrap();
    assert_ne!(body.palette_indices, other.palette_indices);
    assert_ne!(
        (shadow.offset_x, shadow.offset_y),
        (other_shadow.offset_x, other_shadow.offset_y)
    );

    let (paint, stencil) = UnitModel::tumble_images(
        model.body.as_ref().unwrap(),
        2,
        matrix,
        Some(&vpl),
        false,
        false,
    )
    .unwrap();
    let vxl_raster::VoxelImage::Paint {
        raster: paint_raster,
        hva,
        ..
    } = paint
    else {
        panic!("selected encoded section must reach the ordinary GPU preparation");
    };
    assert!(hva.is_none());
    assert_eq!(
        paint_raster
            .sections
            .iter()
            .map(|(index, _)| *index)
            .collect::<Vec<_>>(),
        [2]
    );
    assert_eq!(
        paint_raster.pages,
        crate::render::vxl_normals::diffuse_pages(
            4,
            glam::Mat3::from_mat4(matrix),
            crate::render::vxl_normals::VxlLight::default(),
        )
    );
    let Some(vxl_raster::VoxelImage::Stencil {
        raster: shadow_raster,
        ..
    }) = stencil
    else {
        panic!("selected section must reach the existing stencil preparation");
    };
    assert_eq!(shadow_raster.limb, 2);
    assert!(
        UnitModel::render_tumble(
            model.body.as_ref().unwrap(),
            -1,
            matrix,
            Some(&vpl),
            false,
            None,
            false
        )
        .is_none()
    );
    assert!(
        UnitModel::tumble_images(
            model.body.as_ref().unwrap(),
            4,
            matrix,
            Some(&vpl),
            false,
            false
        )
        .is_none()
    );

    // Unselected geometry cannot enlarge the crop. The selected tailer's
    // transform and normals mode are ignored by this no-HVA/diffuse caller.
    for offset in [64, 76] {
        let at = tailers + offset;
        let value = f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) + 100.0;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[tailers + 2 * 92 + 28..tailers + 2 * 92 + 32].copy_from_slice(&80f32.to_le_bytes());
    bytes[tailers + 2 * 92 + 91] = 2;
    std::fs::write(directory.path().join("OTHER.VXL"), &bytes).unwrap();
    let changed = UnitModel::load(
        &AssetManager::from_loose_root_for_test(directory.path()),
        "OTHER",
        None,
    )
    .unwrap();
    let (changed_body, changed_shadow) = UnitModel::render_tumble(
        changed.body.as_ref().unwrap(),
        2,
        matrix,
        Some(&vpl),
        false,
        None,
        false,
    )
    .unwrap();
    let (changed_image, _) = UnitModel::tumble_images(
        changed.body.as_ref().unwrap(),
        2,
        matrix,
        Some(&vpl),
        false,
        false,
    )
    .unwrap();
    let vxl_raster::VoxelImage::Paint {
        raster: changed_raster,
        ..
    } = changed_image
    else {
        panic!("changed unselected section must not reject native paint");
    };
    assert_eq!(
        paint_raster.pages, changed_raster.pages,
        "diffuse lighting still uses section0"
    );
    assert_eq!(body.palette_indices, changed_body.palette_indices);
    assert_eq!(
        (body.offset_x, body.offset_y, body.width, body.height),
        (
            changed_body.offset_x,
            changed_body.offset_y,
            changed_body.width,
            changed_body.height
        )
    );
    let changed_shadow = changed_shadow.unwrap();
    assert_eq!(shadow.palette_indices, changed_shadow.palette_indices);
    assert_eq!(
        (shadow.offset_x, shadow.offset_y),
        (changed_shadow.offset_x, changed_shadow.offset_y)
    );

    // A preview fallback retains the same physical selection.
    let mut legacy = VxlFile::from_bytes(&bytes).unwrap();
    legacy.limbs[2].native_spans = None;
    let params = VxlRenderParams {
        section: Some(2),
        ..Default::default()
    };
    assert_eq!(
        vxl_raster::prepare_limb_data(&legacy, None, &params)
            .0
            .len(),
        1
    );
}

/// Phobos `[General] ArtImageSwap=true`: a vehicle's own ART `Image=` names
/// its VXL, while `Voxel=` and the other flags stay on that own section.
/// Retail assets prove the renamed `SAPC` files actually load; the naming
/// assertions run even without a game directory.
#[test]
fn phobos_art_image_swap_names_vehicle_voxel_from_art() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nArtImageSwap=true\n\
             [VehicleTypes]\n0=SAPCX\n\
             [SAPCX]\nName=Subterranean APC\nStrength=500\nSpeed=6\nTurret=no\n",
        ),
        &IniFile::from_str("[SAPCX]\nImage=SAPC\nVoxel=yes\nRemapable=yes\nCameo=sapicon\n"),
    )
    .unwrap();
    assert_eq!(rules.object("SAPCX").unwrap().image, "SAPCX");
    assert_eq!(
        rules.object("SAPCX").unwrap().voxel_image_load(),
        Some("SAPC")
    );
    assert_eq!(voxel_image_id("SAPCX", Some(&rules)), "SAPC");

    use crate::rules::retail_ini_fixture::retail_assets;
    let Some((_, assets)) = retail_assets() else {
        return;
    };
    let model = UnitModel::load(&assets, "SAPCX", Some(&rules)).expect("SAPC.VXL loads");
    assert_eq!(model.body.unwrap().identity().0, "SAPC");
}

/// Phobos `TurretShadow=`: a gun vehicle asks the atlas for the turret's and
/// the barrel's stencils, and each bakes. The ART key alone overrides the
/// global `DrawTurretShadow=no`, and a type without it gets neither.
#[test]
fn phobos_turret_shadow_bakes_the_gun_stencils_beside_the_body() {
    use crate::rules::retail_ini_fixture::retail_assets;
    let Some((_, assets)) = retail_assets() else {
        return;
    };
    let vehicle = "[VehicleTypes]\n0=MTNKX\n\
                    [MTNKX]\nStrength=100\nTurret=yes\n\
                    Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n";
    let art = IniFile::from_str("[MTNKX]\nImage=GTNK\nVoxel=yes\nTurretShadow=yes\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&format!(
            "[General]\nArtImageSwap=true\n[AudioVisual]\nDrawTurretShadow=no\n{vehicle}"
        )),
        &art,
    )
    .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    assert!(
        rules.phobos(),
        "the [AudioVisual] key alone selects the extension"
    );
    assert!(rules.phobos_turret_shadow("MTNKX"));

    let demand = UnitAtlasDemand {
        ground: BTreeSet::from(["MTNKX".to_string()]),
        ..Default::default()
    };
    let (keys, _) = needed_unit_keys(&demand, &assets, Some(&rules));
    let model = UnitModel::load(&assets, "MTNKX", Some(&rules)).expect("GTNK.VXL and its turret");
    for layer in [VxlLayer::TurretShadow, VxlLayer::BarrelShadow] {
        let key = UnitSpriteKey {
            type_id: "MTNKX".into(),
            turret_index: 0,
            facing: 0,
            layer,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        assert!(keys.contains(&key), "{layer:?} is demand");
        let (_, bounds) = model
            .render(&key, None, None, &mut None, false)
            .unwrap_or_else(|| panic!("{layer:?} bakes"));
        let [_, _, width, height] = bounds.expect("a stencil crop");
        assert!(width > 0 && height > 0, "{layer:?} marks pixels");
    }

    // Without the ART override the global `no` keeps stock: no gun stencils.
    let mut stock = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&format!(
            "[General]\nArtImageSwap=true\n[AudioVisual]\nDrawTurretShadow=no\n{vehicle}"
        )),
        &IniFile::from_str("[MTNKX]\nImage=GTNK\nVoxel=yes\n"),
    )
    .unwrap();
    stock.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str("[MTNKX]\nImage=GTNK\nVoxel=yes\n"),
    ));
    assert!(!stock.phobos_turret_shadow("MTNKX"));
    let (keys, _) = needed_unit_keys(&demand, &assets, Some(&stock));
    assert!(
        !keys
            .iter()
            .any(|key| matches!(key.layer, VxlLayer::TurretShadow | VxlLayer::BarrelShadow)),
        "stock and a global no bake no gun stencils"
    );
}

#[test]
fn ground_vehicles_get_shadow_models_without_jumpjet_locomotor_warheads() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TNK\n1=SHP\n2=TUN\n\
         [TNK]\nStrength=100\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [SHP]\nStrength=100\nLocomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n\
         [TUN]\nStrength=100\nLocomotor={4A582743-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    for id in ["TNK", "SHP", "TUN"] {
        let shadow = ShadowModel::for_type(&rules, id)
            .unwrap_or_else(|| panic!("{id} must admit native shadow templates without Magnetron"));
        assert!(shadow.ground, "{id} should mark ground shadow support");
    }
}

#[test]
fn phobos_vxl_shadow_art_keys_resolve_via_object_image() {
    let rules_ini = IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [AudioVisual]\nDrawTurretShadow=no\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nImage=GTNK\nStrength=300\nTurret=yes\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let art_ini = IniFile::from_str(
        "[GTNK]\nVoxel=yes\nTurretShadow=yes\nShadowIndices=1,2\nShadowIndices.Frame=3,4\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    assert!(rules.phobos());
    assert!(
        rules.phobos_turret_shadow("MTNK"),
        "phobos_turret_shadow must look up [GTNK] via MTNK's Image=GTNK"
    );
    let shadow = ShadowModel::for_type(&rules, "MTNK").expect("MTNK shadow model");
    assert_eq!(shadow.section_count, 2);
    assert_eq!(shadow.sections[0].index, 1);
    assert_eq!(shadow.sections[0].frame, Some(3));
    assert_eq!(shadow.sections[1].index, 2);
    assert_eq!(shadow.sections[1].frame, Some(4));
}
