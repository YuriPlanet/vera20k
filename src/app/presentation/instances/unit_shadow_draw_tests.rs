use super::super::{RenderZPolicy, SLOPE_TRANSITION_FRAMES, ZGradient, pack_voxel_z_gradient};
use super::*;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
/// Phobos `HeightShadowScaling=`: a `Fly` aircraft divides by
/// `FlightLevel=`, a Rocket's shadow never scales, a `Jumpjet` unit divides
/// by `JumpjetHeight=`, and another Unit's shadow only scales above 208
/// leptons, by the global `CruiseHeight=`.
#[test]
fn height_shadow_scaling_picks_the_phobos_arm() {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    let art = IniFile::from_str(
        "[PLANE]\nVoxel=yes\n[PLANE_HI]\nImage=PLANE\nShadowSizeCharacteristicHeight=1000\n\
         [ROCKET]\nVoxel=yes\n[JJ]\nVoxel=yes\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[AudioVisual]\nAirShadowBaseScale=0.5\nHeightShadowScaling=true\n\
             [JumpjetControls]\nCruiseHeight=400\n\
             [AircraftTypes]\n0=PLANE\n1=PLANE_HI\n2=ROCKET\n\
             [PLANE]\nStrength=100\nFlightLevel=2000\n\
             [PLANE_HI]\nStrength=100\nFlightLevel=2000\n\
             [ROCKET]\nStrength=100\nFlightLevel=4000\n\
             [VehicleTypes]\n0=JJ\n\
             [JJ]\nStrength=100\nJumpjet=yes\nJumpjetHeight=1000\n",
        ),
        &art,
    )
    .unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    assert!(rules.phobos());
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let scale =
        |type_id: &str, height: i32, arm| shadow_height_scale(Some(&rules), type_id, height, arm);
    assert!((scale("PLANE", 2000, ShadowHeightArm::Fly) - 0.5).abs() < 1e-6);
    assert!(
        (scale("PLANE_HI", 2000, ShadowHeightArm::Fly) - 0.25).abs() < 1e-6,
        "the ART key replaces FlightLevel"
    );
    assert_eq!(scale("ROCKET", 4000, ShadowHeightArm::Unscaled), 1.0);
    assert!((scale("JJ", 1000, ShadowHeightArm::Jumpjet) - 0.5).abs() < 1e-6);
    assert_eq!(scale("JJ", 208, ShadowHeightArm::Lifted), 1.0);
    assert!((scale("JJ", 408, ShadowHeightArm::Lifted) - half).abs() < 1e-6);
}

#[test]
fn jumpjet_unit_shadow_admission_matches_original_gates_across_bands() {
    let fixture = crate::test_fixture::json("tools/voxel_oracle/unit_shadow.json");
    for row in fixture["callers"].as_array().unwrap() {
        let mut entity = GameEntity::test_default(1, "ZEP", "Russians", 10, 10);
        entity.set_category_for_test(EntityCategory::Unit);
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Jumpjet));
        let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
        cloak.set_state_for_test(row["input"]["cloak"].as_i64().unwrap_or(0) as i32);
        entity.set_cloak_for_test(Some(Box::new(cloak)));
        if row["input"]["sinking"].as_bool().unwrap_or(false) {
            continue;
        }
        for band in [
            EntityDrawBand::Ground,
            EntityDrawBand::Air,
            EntityDrawBand::Top,
        ] {
            assert_eq!(
                unit_shadow_admitted(
                    &ObjectRecord::of_test(&entity),
                    row["input"]["no_shadow"].as_bool().unwrap_or(false),
                    band
                ),
                row["draw_admitted"].as_bool().unwrap(),
                "{row}"
            );
        }
    }
}

/// A lifted (Hover / Jumpjet / falling) unit drawn with HD art pictures
/// pushes `ShpPage` sprites onto `pieces`, which `emit_lifted_unit_shadow`
/// ignores; keeping the substituted voxel parts in [`LiftedShadowParts`]
/// preserves the exact mask inputs that native voxel draws produce.
#[test]
fn lifted_shadow_mask_uses_substituted_voxel_parts_when_hd_pictures_replace_body() {
    let anchor = [200.0, 300.0];
    let body_entry = UnitSpriteEntry {
        uv_origin: [0.1, 0.2],
        uv_size: [0.25, 0.25],
        pixel_size: [34.0, 22.0],
        offset_x: -17.0,
        offset_y: -14.0,
        native_draw_bounds: None,
        page: 2,
    };
    let turret_entry = UnitSpriteEntry {
        uv_origin: [0.4, 0.5],
        uv_size: [0.2, 0.2],
        pixel_size: [31.0, 28.0],
        offset_x: -15.0,
        offset_y: -25.0,
        native_draw_bounds: None,
        page: 3,
    };
    let mut substituted = LiftedShadowParts::default();
    substituted.push(
        UnitTextureSource::Stable(body_entry.page),
        body_entry,
        [
            anchor[0] + body_entry.offset_x,
            anchor[1] + body_entry.offset_y,
        ],
        anchor,
    );
    substituted.push(
        UnitTextureSource::Stable(turret_entry.page),
        turret_entry,
        [
            anchor[0] + turret_entry.offset_x + 2.0,
            anchor[1] + turret_entry.offset_y - 3.0,
        ],
        anchor,
    );
    let hd_pieces = vec![ObjectPieceInstance {
        target: ObjectTexture::ShpPage(9),
        render_z: RenderZPolicy::ReadOnly,
        instance: SpriteInstance::default(),
    }];
    let native_pieces = vec![
        ObjectPieceInstance {
            target: ObjectTexture::UnitAtlasPage(body_entry.page),
            render_z: RenderZPolicy::ReadOnly,
            instance: SpriteInstance {
                position: [
                    anchor[0] + body_entry.offset_x,
                    anchor[1] + body_entry.offset_y,
                ],
                size: body_entry.pixel_size,
                uv_origin: body_entry.uv_origin,
                uv_size: body_entry.uv_size,
                ..Default::default()
            },
        },
        ObjectPieceInstance {
            target: ObjectTexture::UnitAtlasPage(turret_entry.page),
            render_z: RenderZPolicy::ReadOnly,
            instance: SpriteInstance {
                position: [
                    anchor[0] + turret_entry.offset_x + 2.0,
                    anchor[1] + turret_entry.offset_y - 3.0,
                ],
                size: turret_entry.pixel_size,
                uv_origin: turret_entry.uv_origin,
                uv_size: turret_entry.uv_size,
                ..Default::default()
            },
        },
    ];

    let from_hd: Vec<_> = lifted_shadow_mask_parts(&hd_pieces, substituted, anchor).collect();
    let from_native: Vec<_> =
        lifted_shadow_mask_parts(&native_pieces, LiftedShadowParts::default(), anchor).collect();
    assert_eq!(from_hd.len(), 2);
    assert_eq!(from_hd, from_native);
    // Without substituted parts, ShpPage pieces yield no voxel shadow parts.
    assert!(
        lifted_shadow_mask_parts(&hd_pieces, LiftedShadowParts::default(), anchor)
            .next()
            .is_none()
    );
}

#[test]
fn draw_voxel_shadow_distinguishes_cached_misses_from_uncached_draws() {
    let key = UnitSpriteKey {
        type_id: "MTNK".into(),
        turret_index: 0,
        facing: 0,
        layer: VxlLayer::Shadow,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let entry = UnitSpriteEntry {
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        pixel_size: [24.0, 18.0],
        offset_x: -12.0,
        offset_y: -9.0,
        native_draw_bounds: Some([-12, -9, 24, 18]),
        page: 0,
    };
    let atlas =
        crate::render::unit_atlas::UnitAtlas::from_test_entries(std::collections::HashMap::from([
            (key.clone(), entry),
        ]));
    let mut images = crate::render::voxel_image_cache::VoxelImageCache::default();
    let image = crate::render::voxel_image_cache::VoxelImageKey::new(
        crate::render::voxel_image_cache::VoxelCache::Shadow,
        key.clone(),
    );
    let cached_drawer = VoxelDrawer::default();
    let uncached_drawer = VoxelDrawer {
        disable_shadow_cache: true,
        ..Default::default()
    };

    // Cached miss stores and blits via the unclipped cached path; hit stays unclipped.
    assert!(!draw_voxel_shadow(
        &mut images,
        &atlas,
        cached_drawer,
        Some(image.clone()),
        &key
    ));
    assert!(!draw_voxel_shadow(
        &mut images,
        &atlas,
        cached_drawer,
        Some(image.clone()),
        &key
    ));
    // Uncached key or DisableShadowCache=yes blits via the view-clipped blitter.
    assert!(draw_voxel_shadow(
        &mut images,
        &atlas,
        cached_drawer,
        None,
        &key
    ));
    assert!(draw_voxel_shadow(
        &mut images,
        &atlas,
        uncached_drawer,
        Some(image),
        &key
    ));

    // emit_shadow_stencil propagates native bounds and the view-clip flag.
    let mut pieces = Vec::new();
    emit_shadow_stencil(
        entry,
        UnitTextureSource::Stable(0),
        [100.0, 200.0],
        0.5,
        -3.0,
        DrawState::default(),
        true,
        1.0,
        &mut pieces,
    );
    assert_eq!(pieces.len(), 1);
    assert_eq!(
        pieces[0].instance.z_gradient,
        pack_voxel_z_gradient(ZGradient::Vertical, false)
    );
    assert_eq!(pieces[0].instance.zshape_origin, [191.0, 18.0]);
}

#[test]
fn locomotor_shadow_uncached_matches_drive_ship_hover_and_tunnel() {
    let make = |kind| {
        let mut unit = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
        unit.locomotor = Some(LocomotorState::for_test_kind(kind));
        ObjectRecord::of_test(&unit)
    };
    let transition = UnitRenderSlopeState::Transition {
        from_slope: 0,
        to_slope: 2,
        phase_num: 1,
        phase_den: SLOPE_TRANSITION_FRAMES,
    };
    let stable = UnitRenderSlopeState::Stable(0);
    let level = [0.0, 0.0];
    let rocking = [0.02, 0.0];

    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let record = make(kind);
        assert!(!locomotor_shadow_uncached(&record, stable, level));
        assert!(locomotor_shadow_uncached(&record, transition, level));
        assert!(locomotor_shadow_uncached(&record, stable, rocking));
    }

    let hover = make(LocomotorKind::Hover);
    assert!(!locomotor_shadow_uncached(&hover, stable, level));
    assert!(!locomotor_shadow_uncached(&hover, transition, level));
    assert!(locomotor_shadow_uncached(&hover, stable, rocking));

    let tunnel = make(LocomotorKind::Tunnel);
    assert!(!locomotor_shadow_uncached(&tunnel, stable, level));
    assert!(!locomotor_shadow_uncached(&tunnel, transition, rocking));
}

#[test]
fn sloped_and_naval_ground_units_produce_pose_masked_shadows() {
    use crate::render::unit_atlas::UnitAtlas;
    let key = |layer, slope_type, frame| UnitSpriteKey {
        type_id: "MTNK".into(),
        turret_index: 0,
        facing: 0,
        layer,
        frame,
        slope_type,
        barrel_pitch: 0,
    };
    let body_key = key(VxlLayer::Body, 0, 0);
    let native_shadow_key = shadow_lookup_key(key(VxlLayer::Shadow, 0, 0), true);
    let atlas = UnitAtlas::from_test_pixel_sprites(vec![
        (body_key.clone(), vec![33; 16], 4, 4),
        (key(VxlLayer::Shadow, 0, 0), vec![1; 36], 6, 6),
        (native_shadow_key, vec![1; 36], 6, 6),
        (key(VxlLayer::Shadow, 2, 0), vec![1; 36], 6, 6),
    ]);
    let body_entry = atlas.get(&body_key).unwrap();
    let mut pose_cache = VxlPoseFrameCache::default();

    let make_unit = |kind| {
        let mut unit = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
        unit.set_category_for_test(EntityCategory::Unit);
        unit.locomotor = Some(LocomotorState::for_test_kind(kind));
        ObjectRecord::of_test(&unit)
    };

    let flat_drive = make_unit(LocomotorKind::Drive);
    assert!(matches!(
        prepare_ground_unit_shadow(
            &mut pose_cache,
            0,
            &atlas,
            &flat_drive,
            "MTNK",
            0,
            0,
            false,
            UnitRenderSlopeState::Stable(0),
            EntityDrawBand::Ground,
            [(
                body_entry,
                UnitTextureSource::Stable(body_entry.page),
                [0.0, 0.0]
            )],
        ),
        Some((GroundUnitShadow::Retained, _))
    ));

    // Sloped Drive and Ship units receive pose-cached body-masked shadows
    // (drawn after body) with the 4x4 body silhouette punched out of the 6x6 shadow.
    let Some((GroundUnitShadow::PoseMasked(sloped_entry), _)) = prepare_ground_unit_shadow(
        &mut pose_cache,
        0,
        &atlas,
        &flat_drive,
        "MTNK",
        0,
        2,
        false,
        UnitRenderSlopeState::Stable(2),
        EntityDrawBand::Ground,
        [(
            body_entry,
            UnitTextureSource::Stable(body_entry.page),
            [0.0, 0.0],
        )],
    ) else {
        panic!("expected PoseMasked shadow for sloped Drive unit");
    };
    let sloped_texels = pose_cache.texels(sloped_entry);
    assert_eq!(sloped_texels.iter().filter(|&&b| b == 0).count(), 16);
    assert_eq!(sloped_texels.iter().filter(|&&b| b != 0).count(), 20);

    let ship = make_unit(LocomotorKind::Ship);
    let Some((GroundUnitShadow::PoseMasked(ship_entry), _)) = prepare_ground_unit_shadow(
        &mut pose_cache,
        0,
        &atlas,
        &ship,
        "MTNK",
        0,
        0,
        false,
        UnitRenderSlopeState::Stable(0),
        EntityDrawBand::Ground,
        [(
            body_entry,
            UnitTextureSource::Stable(body_entry.page),
            [0.0, 0.0],
        )],
    ) else {
        panic!("expected PoseMasked shadow for Ship unit");
    };
    let ship_texels = pose_cache.texels(ship_entry);
    assert_eq!(ship_texels.iter().filter(|&&b| b == 0).count(), 16);
    assert_eq!(ship_texels.iter().filter(|&&b| b != 0).count(), 20);

    // When locomotor slope is still flat Stable(0) while the live cell
    // shadow_slope is already sloped (e.g., smoothed ramp entry or cliff
    // collapse), do not fall into Retained (which only masks slope 0).
    assert!(matches!(
        prepare_ground_unit_shadow(
            &mut pose_cache,
            0,
            &atlas,
            &flat_drive,
            "MTNK",
            0,
            2,
            false,
            UnitRenderSlopeState::Stable(0),
            EntityDrawBand::Ground,
            [(
                body_entry,
                UnitTextureSource::Stable(body_entry.page),
                [0.0, 0.0]
            )],
        ),
        Some((GroundUnitShadow::PoseMasked(_), _))
    ));

    let tunnel = make_unit(LocomotorKind::Tunnel);
    assert!(matches!(
        prepare_ground_unit_shadow(
            &mut pose_cache,
            0,
            &atlas,
            &tunnel,
            "MTNK",
            0,
            0,
            false,
            UnitRenderSlopeState::Stable(0),
            EntityDrawBand::Ground,
            [(
                body_entry,
                UnitTextureSource::Stable(body_entry.page),
                [0.0, 0.0]
            )],
        ),
        Some((GroundUnitShadow::PoseMasked(_), _))
    ));
}

#[test]
fn phobos_shadow_characteristic_height_resolves_via_object_image() {
    let rules_ini = crate::rules::ini_parser::IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [AudioVisual]\nAirShadowBaseScale=0.5\nHeightShadowScaling=yes\nHeightShadowScaling.MinScale=0.25\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nImage=GTNK\nStrength=300\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let art_ini = crate::rules::ini_parser::IniFile::from_str(
        "[GTNK]\nVoxel=yes\nShadowSizeCharacteristicHeight=1200\n",
    );
    let mut rules =
        crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
            .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    assert!(rules.phobos());
    let expected = rules.phobos_visuals.lifted_height_shadow_scale(600, 1200);
    let fallback_default = rules
        .phobos_visuals
        .lifted_height_shadow_scale(600, rules.general.display_cruise_height);
    assert_ne!(
        expected, fallback_default,
        "fixture must distinguish [GTNK] characteristic height 1200 from default cruise height"
    );
    assert_eq!(
        shadow_height_scale(Some(&rules), "MTNK", 600, ShadowHeightArm::Lifted),
        expected,
        "shadow_height_scale must read ShadowSizeCharacteristicHeight from [GTNK] via Image=GTNK"
    );
}

#[test]
fn unmasked_turret_and_barrel_shadows_emit_independently_before_body_sprites() {
    use crate::render::unit_atlas::UnitAtlas;
    let key = |layer| UnitSpriteKey {
        type_id: "MTNK".into(),
        turret_index: 0,
        facing: 0,
        layer,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let turret_key = key(VxlLayer::Turret);
    let barrel_key = key(VxlLayer::Barrel);
    let atlas = UnitAtlas::from_test_pixel_sprites(vec![
        (key(VxlLayer::Body), vec![33; 16], 4, 4),
        (key(VxlLayer::Shadow), vec![1; 36], 6, 6),
        (key(VxlLayer::TurretShadow), vec![1; 16], 4, 4),
        (key(VxlLayer::BarrelShadow), vec![1; 16], 4, 4),
    ]);
    let mut unit = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
    unit.set_category_for_test(EntityCategory::Unit);
    unit.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let record = ObjectRecord::of_test(&unit);
    let rules_ini = crate::rules::ini_parser::IniFile::from_str(
        "[General]\nPhobos=yes\n[AudioVisual]\nDrawTurretShadow=yes\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nTurret=yes\n",
    );
    let rules = crate::rules::ruleset::RuleSet::from_ini(&rules_ini).unwrap();
    let turret_shadow =
        TurretShadowKeys::for_type(Some(&rules), "MTNK", &turret_key, &barrel_key, || {
            [2.0, -3.0]
        })
        .expect("turret shadow keys");
    let mut images = VoxelImageCache::default();
    let drawer = VoxelDrawer::default();
    let mut pieces = Vec::new();
    // Pre-body emission emits both TurretShadow and BarrelShadow stencils.
    assert!(unit_shadow_admitted(&record, false, EntityDrawBand::Ground));
    let shadow = GroundShadowDraw {
        shadow: Some((GroundUnitShadow::Retained, key(VxlLayer::Shadow))),
        atlas: &atlas,
        drawer,
        posed: false,
        shadow_uncached: false,
        anchor: [100., 100.],
        depth: 0.5,
        voxel_adjust: 0.,
        draw_state: DrawState::default(),
    };
    shadow.before_body(&mut images, Some(&turret_shadow), &mut pieces);
    assert_eq!(
        pieces.len(),
        2,
        "pre-body turret shadow emitter must emit both turret and barrel shadows"
    );
    // Post-body masked shadow emitter emits ONLY the body shadow (1 piece),
    // never re-emitting unmasked turret/barrel shadows over the unit body.
    let body_shadow_start = pieces.len();
    shadow.after_body(&mut images, &mut pieces);
    assert_eq!(
        pieces.len() - body_shadow_start,
        1,
        "only the body shadow belongs after the sprites"
    );
}

#[test]
fn carried_cargo_shadow_admits_in_air_and_applies_carryall_and_bridge_offsets() {
    use crate::app::presentation::instances::CARRIED_DROP_PIXELS;
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::render::unit_atlas::UnitAtlas;

    let mut unit = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
    unit.set_category_for_test(EntityCategory::Unit);
    unit.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let mut record = ObjectRecord::of_test(&unit);

    // Uncarried Drive unit in Air band is not admitted; once on_carryall is set,
    // DrawVoxelBody admits its shadow unless NoShadow=yes or cloaked.
    assert!(!unit_shadow_admitted(&record, false, EntityDrawBand::Air));
    record.on_carryall = true;
    assert!(unit_shadow_admitted(&record, false, EntityDrawBand::Air));
    assert!(!unit_shadow_admitted(&record, true, EntityDrawBand::Air));

    // A carried Hover unit routes through the carried ground-shadow offset path
    // rather than the lifted-unit path so its 14 px offset and body mask align.
    let mut hover = GameEntity::test_default(2, "SAPC", "Americans", 10, 10);
    hover.set_category_for_test(EntityCategory::Unit);
    hover.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Hover));
    let mut hover_record = ObjectRecord::of_test(&hover);
    assert!(has_lifted_unit_shadow(&hover_record));
    hover_record.on_carryall = true;
    assert!(!has_lifted_unit_shadow(&hover_record));

    // Build a 16x16 flat terrain grid:
    // - (10, 10) + west neighbor (9, 10) form a structural bridge span.
    // - (12, 12) is an isolated bridge cell without a west/north neighbor.
    let grid = crate::map::resolved_terrain::test_grid(16, 16, |rx, ry| {
        let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
        if matches!((rx, ry), (9, 10) | (10, 10) | (12, 12)) {
            cell.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        }
        cell
    });

    let deck_lift = 4 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
    let expected_bridge_drop =
        crate::util::native_x87::adjust_for_z_standard(deck_lift) as f32;

    // Over normal ground (8, 8): shadow sits 14 px above the lowered body point (0x0073C36C).
    let ground_xyz = [8 * 256 + 128, 8 * 256 + 128, deck_lift];
    assert_eq!(
        carried_shadow_offset_y(&record, Some(&grid), ground_xyz),
        -CARRIED_DROP_PIXELS
    );

    // Over a structural bridge span (10, 10) at deck height or above when not on_bridge:
    // lowered by AdjustForZ(deck_lift) (0x0073C3B9..0x0073C41B).
    let bridge_high_xyz = [10 * 256 + 128, 10 * 256 + 128, deck_lift];
    assert_eq!(
        carried_shadow_offset_y(&record, Some(&grid), bridge_high_xyz),
        -CARRIED_DROP_PIXELS + expected_bridge_drop
    );

    // Below bridge deck height (z = 0 < deck_lift): no bridge drop.
    let bridge_low_xyz = [10 * 256 + 128, 10 * 256 + 128, 0];
    assert_eq!(
        carried_shadow_offset_y(&record, Some(&grid), bridge_low_xyz),
        -CARRIED_DROP_PIXELS
    );

    // Isolated bridge cell (12, 12) without structural neighbor: no bridge drop.
    let isolated_bridge_xyz = [12 * 256 + 128, 12 * 256 + 128, deck_lift];
    assert_eq!(
        carried_shadow_offset_y(&record, Some(&grid), isolated_bridge_xyz),
        -CARRIED_DROP_PIXELS
    );

    // When on_bridge is set, the bridge drop does not apply.
    let mut on_bridge_record = record.clone();
    on_bridge_record.set_on_bridge_for_test(true);
    assert_eq!(
        carried_shadow_offset_y(&on_bridge_record, Some(&grid), bridge_high_xyz),
        -CARRIED_DROP_PIXELS
    );

    // Carried Drive unit with non-zero shadow_offset_y uses PoseMasked (not Retained).
    let body_key = UnitSpriteKey {
        type_id: "MTNK".into(),
        turret_index: 0,
        facing: 0,
        layer: VxlLayer::Body,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let shadow_key = UnitSpriteKey {
        layer: VxlLayer::Shadow,
        ..body_key.clone()
    };
    let atlas = UnitAtlas::from_test_pixel_sprites(vec![
        (body_key.clone(), vec![33; 16], 4, 4),
        (shadow_key, vec![1; 36], 6, 6),
    ]);
    let body_entry = atlas.get(&body_key).unwrap();
    let mut pose_cache = VxlPoseFrameCache::from_test_textures(Vec::new());
    let prepared = prepare_ground_unit_shadow_with_offset(
        &mut pose_cache,
        0,
        &atlas,
        &record,
        "MTNK",
        0,
        0,
        false,
        UnitRenderSlopeState::Stable(0),
        EntityDrawBand::Air,
        -CARRIED_DROP_PIXELS,
        [(body_entry, UnitTextureSource::Stable(body_entry.page), [0.0, 0.0])],
    );
    assert!(
        matches!(prepared, Some((GroundUnitShadow::PoseMasked(_), _))),
        "carried cargo shadow must use PoseMasked rather than Retained"
    );
}
