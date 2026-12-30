//! The radar's visibility over records the app captures (moved from
//! `render::radar::visibility`'s tests, which cannot reach the app).

use super::test_radar_session;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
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
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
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
        Some(&cells),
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
        Some(&cells),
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
        let (mut b, mut hot) = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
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
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        crate::app::presentation::frame::ObjectRecord::of_test_in_with_row(
            &b,
            hot,
            Some(&terrain),
            &rules,
        )
    };
    let make_unit = |id, owner, rx, ry| {
        let (u, mut hot) = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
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
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        crate::app::presentation::frame::ObjectRecord::of_test_in_with_row(
            &u,
            hot,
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
    let (mut edge_bldg, mut edge_hot) =
        crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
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
    edge_hot
        .status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    let edge_refinery = crate::app::presentation::frame::ObjectRecord::of_test_in_with_row(
        &edge_bldg,
        edge_hot,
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

/// The same occupied map house has a neutral exterior outside sight and
/// exposes its real owner only while the player can see its footprint.
#[test]
fn translucent_fog_keeps_civilian_exteriors_and_hides_enemy_contacts() {
    use crate::app::input::entity_pick::{PickSource, PresentedWorld};
    use crate::app::presentation::frame::PresentationFrame;
    use crate::render::snapshot::SnapshotObject;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[Clear]\nBuildable=yes\n[Sides]\nGDI=Americans,French\nNod=Russians\nCivilian=Neutral\n\
             [Countries]\n0=Americans\n1=Russians\n2=French\n3=Neutral\n\
             [Neutral]\nSide=Civilian\nMultiplayPassive=yes\n\
             [VehicleTypes]\n0=CAR\n[CAR]\nStrength=100\nSpeed=4\n\
             [BuildingTypes]\n0=HOUSE\n1=TECH\n2=BUNKER\n\
             [HOUSE]\nStrength=600\nTechLevel=-1\nCanBeOccupied=yes\nMaxNumberOccupants=5\n\
             [TECH]\nStrength=800\nTechLevel=-1\nCapturable=yes\n\
             [BUNKER]\nStrength=500\nTechLevel=2\nCanBeOccupied=yes\n",
        ),
        &IniFile::from_str("[HOUSE]\nFoundation=2x2\n[TECH]\nFoundation=1x1\n[BUNKER]\nFoundation=1x1\n"),
    ).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 42, 64);
    let viewer = sim.intern("Americans");
    let enemy = sim.intern("Russians");
    let ally = sim.intern("French");
    let neutral = sim.intern("Neutral");
    let mut civilian = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    civilian.make_multiplay_passive();
    sim.houses_mut_for_test().register(civilian);
    sim.houses_mut_for_test()
        .register(HouseState::new(ally, 0, None, false, 0, 10));
    sim.house_alliances_mut_for_test().insert(
        "AMERICANS".into(),
        std::collections::BTreeSet::from(["FRENCH".into()]),
    );
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Wol);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(viewer));
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = true;
    let mut spawn = |ty, owner, x| sim.spawn_object(ty, owner, x, 20, 0, &rules).unwrap();
    let house = spawn("HOUSE", "Neutral", 16);
    let tech = spawn("TECH", "Neutral", 20);
    let bunker = spawn("BUNKER", "Russians", 22);
    let truck = spawn("CAR", "Neutral", 24);
    let friend = spawn("CAR", "French", 26);
    let tank = spawn("CAR", "Russians", 28);
    let mut fog = FogState::new(64, 64);
    for x in 16..=28 {
        for y in [20, 21] {
            fog.set_ground_bits_for_test(viewer, x, y, 0x08);
            fog.set_cell_object_fogged_for_test(viewer, (x, y), true);
        }
    }
    for id in [house, tech, bunker] {
        fog.set_object_fogged_for_test(viewer, id, true);
    }
    *sim.fog_mut_for_test() = fog;
    let capture = |sim: &mut Simulation| {
        sim.prepare_match_fog_view("Americans", &rules);
        PresentationFrame::of_test(sim, &rules)
    };
    let hidden = |sim: &Simulation, id| {
        PresentedWorld {
            sim,
            rules: Some(&rules),
            painted_anchors: None,
            translucent_viewer: Some(viewer),
            high_terrain: crate::render::locomotor_visual::HighTerrainLift::Native,
        }
        .conceals(sim.entities().get(id).unwrap())
    };
    let update = |sim: &Simulation, frame: &PresentationFrame, id| {
        let cells = sim
            .resolved_terrain()
            .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        build_radar_object_update(
            frame.object(id).unwrap(),
            Some(viewer),
            sim.fog(),
            sim.house_alliances(),
            false,
            &ControlProjection::for_native_view(sim.session(), sim.houses()),
            Some(&rules),
            Some(sim.interner()),
            visibility_projection(),
            None,
            cells.as_ref(),
            true,
        )
    };
    let contact = |sim: &Simulation, frame: &PresentationFrame, id| {
        update(sim, frame, id).visibility.evaluate(false).visible
    };
    let house_target = |sim: &Simulation, frame: &PresentationFrame| {
        use crate::render::radar::geometry::NativeRadarSurfaceGeometry;
        use crate::render::radar::interaction::{RadarPick, native_input_target_at_pixel};
        use crate::render::radar::tracker::RetainedRadarTracker;

        let surface = NativeRadarSurfaceGeometry::from_raw_rect(30, 20, 100, 100).unwrap();
        let mut tracker = RetainedRadarTracker::default();
        let mut marker = update(sim, frame, house);
        marker.origin = (40, 60);
        marker.radar_scale = 1.0;
        tracker.update_object(marker, false);
        let pixel = tracker
            .clickable_pixel(house, |_| true)
            .expect("house is on the minimap");
        let pick = RadarPick::native(surface, pixel);
        let target = native_input_target_at_pixel(pick, &tracker, frame);
        if target.tracker_hit.is_none() {
            let ground =
                native_input_target_at_pixel(pick, &RetainedRadarTracker::default(), frame);
            assert_eq!(target.cell, ground.cell);
        }
        target.tracker_hit
    };
    sim.fog_mut_for_test().increment_sensor_at(viewer, 28, 20);
    let initial = capture(&mut sim);
    assert!(
        hidden(&sim, house),
        "an empty exterior cannot give a live cursor"
    );
    assert!(contact(&sim, &initial, house));
    assert_eq!(house_target(&sim, &initial), None);
    for id in [tech, truck, friend] {
        assert!(!hidden(&sim, id), "map object {id}");
        assert!(contact(&sim, &initial, id), "map contact {id}");
    }
    for id in [tank, bunker] {
        assert!(hidden(&sim, id));
        assert!(!contact(&sim, &initial, id));
    }
    assert_eq!(
        initial
            .object(house)
            .unwrap()
            .structure_art()
            .unwrap()
            .civilian_exterior,
        Some(neutral)
    );
    assert!(sim.fog().simulation_sight(viewer).is_object_fogged(tech));
    assert!(!sim.fog().is_object_fogged(viewer, tech));

    sim.change_owner(house, enemy);
    sim.change_owner(tech, enemy);
    let occupied = capture(&mut sim);
    let shell = occupied.object(house).unwrap();
    assert_eq!(
        shell.structure_art().unwrap().civilian_exterior,
        Some(neutral)
    );
    assert!(shell.seen.translucent_fog_concealed && hidden(&sim, house));
    assert_eq!(SnapshotObject::owner(shell), neutral);
    assert_eq!(house_target(&sim, &occupied), None);
    assert_eq!(
        contact(&sim, &occupied, house),
        contact(&sim, &initial, house)
    );
    assert_eq!(sim.entities().get(house).unwrap().owner(), enemy);
    assert!(!crate::app::presentation::ui_overlays::health_bar_drawable(
        &sim,
        shell,
        Some(house),
        Some("Americans"),
        false,
    ));
    assert!(hidden(&sim, tech) && !contact(&sim, &occupied, tech));
    assert!(
        occupied
            .object(tech)
            .unwrap()
            .structure_art()
            .unwrap()
            .civilian_exterior
            .is_none()
    );
    assert!(
        occupied
            .object(bunker)
            .unwrap()
            .structure_art()
            .unwrap()
            .civilian_exterior
            .is_none()
    );

    // Only the far corner of the house is scouted.
    sim.fog_mut_for_test()
        .mark_visible_for_owner(viewer, 17, 21);
    let scouted = capture(&mut sim);
    let seen = scouted.object(house).unwrap();
    assert!(!hidden(&sim, house) && !seen.seen.translucent_fog_concealed);
    assert!(seen.structure_art().unwrap().civilian_exterior.is_none());
    assert_eq!(SnapshotObject::owner(seen), enemy);
    assert!(contact(&sim, &scouted, house));
    assert_eq!(house_target(&sim, &scouted), Some(house));
    sim.fog_mut_for_test()
        .by_owner_mut_for_test()
        .get_mut(&viewer)
        .unwrap()
        .clear_all_visible();
    let lost = capture(&mut sim);
    assert!(hidden(&sim, house));
    assert_eq!(house_target(&sim, &lost), None);
    assert_eq!(
        lost.object(house)
            .unwrap()
            .structure_art()
            .unwrap()
            .civilian_exterior,
        Some(neutral)
    );

    sim.change_owner(house, ally);
    let friendly = capture(&mut sim);
    assert!(!hidden(&sim, house));
    assert!(
        friendly
            .object(house)
            .unwrap()
            .structure_art()
            .unwrap()
            .civilian_exterior
            .is_none()
    );
    assert_eq!(SnapshotObject::owner(friendly.object(house).unwrap()), ally);
    sim.house_alliances_mut_for_test().clear();
    let former_ally = capture(&mut sim);
    assert!(hidden(&sim, friend) && !contact(&sim, &former_ally, friend));
    assert_eq!(
        SnapshotObject::owner(former_ally.object(house).unwrap()),
        neutral
    );

    // A real shroud still hides all unrevealed map art.
    *sim.fog_mut_for_test() = FogState::new(64, 64);
    sim.fog_mut_for_test()
        .set_ground_bits_for_test(viewer, 2, 2, 0x08);
    let shrouded = capture(&mut sim);
    assert!(hidden(&sim, truck) && hidden(&sim, house));
    assert!(
        shrouded
            .object(house)
            .unwrap()
            .structure_art()
            .unwrap()
            .civilian_exterior
            .is_none()
    );
}
