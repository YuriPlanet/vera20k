//! The radar's visibility over records the app captures (moved from
//! `render::radar::visibility`'s tests, which cannot reach the app).

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::render::radar::helpers::test_radar_session;
use crate::render::radar::tracker::RadarProjectionFacts;
use crate::render::radar::visibility::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::vision::FogState;
use crate::sim::world::ControlProjection;

fn flat_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
        base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
        ..crate::map::resolved_terrain::test_smudge_cell(rx, ry)
    }
}

fn flat_terrain(side: u16) -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(side, side, flat_cell)
}

fn visibility_projection() -> RadarProjectionFacts {
    RadarProjectionFacts {
        native_surface: None,
        world_origin_x: 0.0,
        world_origin_y: 0.0,
        world_width: 1.0,
        world_height: 1.0,
        map_offset_x: 0.0,
        map_offset_y: 0.0,
        map_pixel_w: 1.0,
        map_pixel_h: 1.0,
    }
}

#[test]
fn radar_visibility_fresh_mode_one_ignores_stale_stored_membership() {
    let bounds = crate::map::playfield::PlayfieldBounds {
        base: 16,
        off_fc: 2,
        off_100: 2,
        off_104: 12,
        off_108: 8,
    };
    let terrain = flat_terrain(32);
    let mut entity = crate::sim::game_entity::GameEntity::test_default(1, "DOT", "Enemy", 12, 10);
    let mut status = crate::sim::entity_store::HotStatus::default();
    status.set_in_playfield_for_test(false);
    assert!(radar_fresh_mode_one_membership(
        &crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
            &entity,
            crate::sim::movement::FacingClass::default(),
            status,
            None,
            RuleSet::empty_for_test(),
        ),
        Some(bounds),
        Some(&terrain),
    ));
    status.set_in_playfield_for_test(true);
    entity.position.set_rx_for_test(2);
    entity.position.set_ry_for_test(2);
    assert!(!radar_fresh_mode_one_membership(
        &crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
            &entity,
            crate::sim::movement::FacingClass::default(),
            status,
            None,
            RuleSet::empty_for_test(),
        ),
        Some(bounds),
        Some(&terrain),
    ));
    assert!(!radar_fresh_mode_one_membership(
        &crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
            &entity,
            crate::sim::movement::FacingClass::default(),
            status,
            None,
            RuleSet::empty_for_test(),
        ),
        Some(bounds),
        None,
    ));
}

/// `0x0070D30E..0x0070D34B` and `0x00457117..0x0045714B` ask
/// `MapClass::IsShrouded @ 0x00586360` at the Location, which raises the
/// point by its height. On level-4 ground an enemy at (10, 10) is tested
/// at (8, 8), and a 2x2 building's far corner (11, 11) at (9, 9).
#[test]
fn radar_shroud_is_tested_at_the_height_raised_location() {
    let local = crate::sim::intern::test_intern("Local");
    let terrain = crate::map::resolved_terrain::test_grid(32, 32, |rx, ry| ResolvedTerrainCell {
        level: 4,
        ..flat_cell(rx, ry)
    });
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
    let visible = |entity: &crate::sim::game_entity::GameEntity, revealed: &[(u16, u16)]| {
        let mut fog = FogState::default();
        for &(rx, ry) in revealed {
            fog.mark_visible_for_owner(local, rx, ry);
        }
        let mut status = crate::sim::entity_store::HotStatus::default();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        build_radar_object_update(
            &crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
                entity,
                crate::sim::movement::FacingClass::default(),
                status,
                Some(&terrain),
                crate::rules::ruleset::RuleSet::empty_for_test(),
            ),
            Some(local),
            &fog,
            &Default::default(),
            false,
            &ControlProjection::for_native_view(
                &test_radar_session(ScenarioGameMode::Skirmish),
                &crate::sim::houses::Houses::default(),
            ),
            None,
            None,
            visibility_projection(),
            None,
            Some(&cells),
            false,
        )
        .visibility
        .evaluate(false)
        .visible
    };

    let mut unit = crate::sim::game_entity::GameEntity::test_default(1, "DOT", "Enemy", 10, 10);
    // Standing on its ground: GetHeight (`vt+0x1C8`) is zero.
    unit.position.set_z_for_test(4);
    assert!(
        !visible(&unit, &[(10, 10)]),
        "mapping its own cell leaves a raised unit shrouded"
    );
    assert!(visible(&unit, &[(8, 8)]));

    let mut building =
        crate::sim::game_entity::GameEntity::test_default(2, "BLDG", "Enemy", 10, 10);
    building.set_category_for_test(EntityCategory::Structure);
    building
        .seldom
        .type_facts
        .set_foundation_for_test("2x2".to_string().into());
    assert!(!visible(&building, &[(10, 10), (11, 11)]));
    assert!(visible(&building, &[(9, 9)]), "the raised far corner");
}

/// Retail keeps an enemy dot on explored ground out of sight; VERA's
/// translucent fog under FogOfWar drops it until sight returns.
#[test]
fn translucent_fog_drops_enemy_dots_out_of_current_sight() {
    let local = crate::sim::intern::test_intern("Local");
    let terrain = flat_terrain(32);
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
    let unit = crate::sim::game_entity::GameEntity::test_default(1, "DOT", "Enemy", 10, 10);
    let mut status = crate::sim::entity_store::HotStatus::default();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    let record = crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
        &unit,
        crate::sim::movement::FacingClass::default(),
        status,
        Some(&terrain),
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    let visible = |fog: &FogState, conceal_unseen| {
        build_radar_object_update(
            &record,
            Some(local),
            fog,
            &Default::default(),
            false,
            &ControlProjection::for_native_view(
                &test_radar_session(ScenarioGameMode::Skirmish),
                &crate::sim::houses::Houses::default(),
            ),
            None,
            None,
            visibility_projection(),
            None,
            Some(&cells),
            conceal_unseen,
        )
        .visibility
        .evaluate(false)
        .visible
    };
    let mut explored = FogState::new(32, 32);
    explored.set_ground_bits_for_test(local, 10, 10, 0x08);
    assert_eq!(
        [visible(&explored, false), visible(&explored, true)],
        [true, false]
    );

    let mut in_sight = FogState::new(32, 32);
    in_sight.mark_visible_for_owner(local, 10, 10);
    assert!(visible(&in_sight, true));
}

/// Under translucent fog, an explored enemy building stays on the radar
/// until FogCell stamps its whole foundation, while an allied building
/// stays visible even when its cells carry FogCell stamps.
#[test]
fn translucent_fog_hides_enemy_building_on_radar_only_when_all_cells_fogged() {
    let local = crate::sim::intern::test_intern("Local");
    let terrain = flat_terrain(32);
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
    let mut status = crate::sim::entity_store::HotStatus::default();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    let mut enemy_bldg =
        crate::sim::game_entity::GameEntity::test_default(1, "BLDG", "Enemy", 10, 10);
    enemy_bldg.set_category_for_test(EntityCategory::Structure);
    enemy_bldg
        .seldom
        .type_facts
        .set_foundation_for_test("2x2".to_string().into());
    let enemy_record = crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
        &enemy_bldg,
        crate::sim::movement::FacingClass::default(),
        status,
        Some(&terrain),
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );

    let mut own_bldg =
        crate::sim::game_entity::GameEntity::test_default(2, "BLDG", "Local", 10, 10);
    own_bldg.set_category_for_test(EntityCategory::Structure);
    own_bldg
        .seldom
        .type_facts
        .set_foundation_for_test("2x2".to_string().into());
    let own_record = crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
        &own_bldg,
        crate::sim::movement::FacingClass::default(),
        status,
        Some(&terrain),
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );

    let visible =
        |record: &crate::app::presentation::frame::ObjectRecord, fog: &FogState, conceal_unseen| {
            build_radar_object_update(
                record,
                Some(local),
                fog,
                &Default::default(),
                false,
                &ControlProjection::for_native_view(
                    &test_radar_session(ScenarioGameMode::Skirmish),
                    &crate::sim::houses::Houses::default(),
                ),
                None,
                None,
                visibility_projection(),
                None,
                Some(&cells),
                conceal_unseen,
            )
            .visibility
            .evaluate(true)
            .visible
        };

    let mut fog = FogState::new(32, 32);
    for &(x, y) in &[(10, 10), (11, 10), (10, 11), (11, 11)] {
        fog.set_ground_bits_for_test(local, x, y, 0x08);
    }
    // Explored but out of sight and unfogged: still visible under translucent fog.
    assert!(visible(&enemy_record, &fog, true));

    // Only 3 of 4 foundation cells stamped as fogged: still visible.
    for &(x, y) in &[(10, 10), (11, 10), (10, 11)] {
        fog.set_cell_object_fogged_for_test(local, (x, y), true);
    }
    assert!(visible(&enemy_record, &fog, true));

    // All 4 foundation cells stamped: hidden under translucent fog, kept in retail.
    fog.set_cell_object_fogged_for_test(local, (11, 11), true);
    assert_eq!(
        [
            visible(&enemy_record, &fog, false),
            visible(&enemy_record, &fog, true),
        ],
        [true, false]
    );
    // Own building stays visible even with all cells stamped.
    assert!(visible(&own_record, &fog, true));
}

/// Rules-backed `3x3Refinery` omits `(2, 1)` from its occupy list: stamping
/// the 8 occupied cells hides it under translucent fog even when `(2, 1)`
/// stays unfogged. A sensor reveals both unseen mobiles and all-fogged
/// buildings with `out_code == 0`, allied objects stay visible, and
/// `radar_object_update_is_dummy_free` drops back to serial when a raw
/// footprint cell falls off the allocated terrain grid.
#[test]
fn translucent_fog_radar_handles_refinery_sensor_allies_and_dummy_guard() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::rules::ini_parser::IniFile::from_str(
            "[BuildingTypes]\n0=NAREFN\n[NAREFN]\nStrength=1000\n",
        ),
        &crate::rules::ini_parser::IniFile::from_str("[NAREFN]\nFoundation=3x3Refinery\n"),
    )
    .expect("refinery rules");
    let mut interner = crate::sim::intern::StringInterner::new();
    let local = interner.intern("Local");
    let ally = interner.intern("Ally");
    let enemy = interner.intern("Enemy");
    let narefn_type = interner.intern("NAREFN");
    let dot_type = interner.intern("DOT");
    let terrain = flat_terrain(32);
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
    let alliances = crate::render::radar::helpers::test_alliances(
        crate::map::houses::HouseAllianceMap::from([(
            "LOCAL".to_string(),
            std::collections::BTreeSet::from(["ALLY".to_string()]),
        )]),
    );

    let make_building = |id, owner, rx, ry| {
        let mut b = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
            id,
            rx,
            ry,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(1000),
            narefn_type,
            EntityCategory::Structure,
            0,
            0,
            false,
        );
        b.seldom
            .type_facts
            .set_foundation_for_test("3x3Refinery".to_string().into());
        let mut status = crate::sim::entity_store::HotStatus::default();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
            &b,
            crate::sim::movement::FacingClass::default(),
            status,
            Some(&terrain),
            &rules,
        )
    };
    let make_unit = |id, owner, rx, ry| {
        let u = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
            id,
            rx,
            ry,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(100),
            dot_type,
            EntityCategory::Unit,
            0,
            0,
            false,
        );
        let mut status = crate::sim::entity_store::HotStatus::default();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
            &u,
            crate::sim::movement::FacingClass::default(),
            status,
            Some(&terrain),
            &rules,
        )
    };

    let enemy_refinery = make_building(1, enemy, 10, 10);
    let ally_refinery = make_building(2, ally, 10, 10);
    let enemy_unit = make_unit(3, enemy, 10, 10);
    let ally_unit = make_unit(4, ally, 10, 10);

    let eval = |record: &crate::app::presentation::frame::ObjectRecord, fog: &FogState| {
        build_radar_object_update(
            record,
            Some(local),
            fog,
            &alliances,
            false,
            &ControlProjection::for_native_view(
                &test_radar_session(ScenarioGameMode::Skirmish),
                &crate::sim::houses::Houses::default(),
            ),
            Some(&rules),
            Some(&interner),
            visibility_projection(),
            None,
            Some(&cells),
            true,
        )
        .visibility
        .evaluate(true)
    };

    let mut fog = FogState::new(32, 32);
    for dy in 0..3 {
        for dx in 0..3 {
            fog.set_ground_bits_for_test(local, 10 + dx, 10 + dy, 0x08);
            if (dx, dy) != (2, 1) {
                fog.set_cell_object_fogged_for_test(local, (10 + dx, 10 + dy), true);
            }
        }
    }
    // `(12, 11)` (offset `(2, 1)`) is NOT in `3x3Refinery`'s occupy list,
    // so all 8 occupied cells being stamped conceals the enemy refinery.
    assert!(!eval(&enemy_refinery, &fog).visible);
    assert!(!eval(&enemy_unit, &fog).visible);
    // Allied refinery and allied unit stay visible on radar.
    assert!(eval(&ally_refinery, &fog).visible);
    assert!(eval(&ally_unit, &fog).visible);

    // A Sensor Array covering the centre reveals both with out_code == 0.
    fog.increment_sensor_at(local, 10, 10);
    fog.increment_sensor_at(local, 11, 11);
    assert_eq!(eval(&enemy_unit, &fog), RadarVisibilityResult::VISIBLE);
    assert_eq!(eval(&enemy_refinery, &fog), RadarVisibilityResult::VISIBLE);

    // On elevated terrain (level 4, shift 2), a 3x3 building at (30, 30)
    // has both raised corners inside the 32x32 grid ((28, 28) and (30, 30)),
    // while its raw footprint cell (32, 30) falls off the grid: retail stays
    // dummy-free, while `conceal_unseen` must fall back to the serial query.
    let raised = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
        32,
        32,
        (0..32)
            .flat_map(|y| {
                (0..32).map(move |x| {
                    let mut cell =
                        crate::map::resolved_terrain::ResolvedTerrainCell::clear_for_test(x, y);
                    cell.level = 4;
                    cell
                })
            })
            .collect(),
    );
    let mut edge_bldg = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        5,
        30,
        30,
        4,
        0,
        enemy,
        crate::sim::combat::Health::new(1000),
        narefn_type,
        EntityCategory::Structure,
        0,
        0,
        false,
    );
    edge_bldg
        .seldom
        .type_facts
        .set_foundation_for_test("3x3Refinery".to_string().into());
    let mut edge_status = crate::sim::entity_store::HotStatus::default();
    edge_status
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    let edge_refinery = crate::app::presentation::frame::ObjectRecord::of_test_in_with_hot(
        &edge_bldg,
        crate::sim::movement::FacingClass::default(),
        edge_status,
        Some(&raised),
        &rules,
    );
    assert!(radar_object_update_is_dummy_free(
        &edge_refinery,
        Some(local),
        false,
        Some(&rules),
        Some(&interner),
        visibility_projection(),
        None,
        Some(&raised),
        false,
    ));
    assert!(!radar_object_update_is_dummy_free(
        &edge_refinery,
        Some(local),
        false,
        Some(&rules),
        Some(&interner),
        visibility_projection(),
        None,
        Some(&raised),
        true,
    ));
}
