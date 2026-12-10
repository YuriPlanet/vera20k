//! Unit tests for the minimap renderer.
//!
//! Tests coordinate mapping, owner color logic, pixel setting, and viewport math.
//! Explicit retail/GPU integration lives in the adjacent minimap_gpu_tests module.

use crate::map::houses::HouseAllianceMap;
use crate::map::houses::HouseColorMap;
use crate::map::playfield::PlayfieldBounds;
use crate::render::radar::helpers::MINIMAP_HEIGHT;
use crate::render::radar::helpers::MINIMAP_WIDTH;
use crate::render::radar::helpers::cell_visibility_color;
use crate::render::radar::helpers::test_radar_session;
use crate::render::radar::helpers::*;
use crate::render::radar::minimap::*;
use crate::render::radar::tracker::RadarTrackerEntry;
use crate::render::radar::tracker::radar_entity_owner_color;
use crate::render::radar::tracker::radar_pixel_candidate_eligible;
use crate::rules::color_scheme::ColorSchemeEntry;
use crate::rules::house_colors::{HouseColorIndex, HouseColorRamps};
use crate::rules::ruleset::RuleSet;
use crate::sim::components::Position;
use crate::sim::intern::test_intern;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::vision::FogState;
use crate::sim::world::ControlProjection;
use std::collections::BTreeSet;

fn expanded_playfield() -> PlayfieldBounds {
    PlayfieldBounds {
        base: 40,
        off_fc: 2,
        off_100: 2,
        off_104: 36,
        off_108: 30,
    }
}

fn make_pixel(rx: u16, ry: u16, color: [u8; 4]) -> TerrainPixel {
    TerrainPixel {
        rx,
        ry,
        px: 0,
        py: 0,
        color,
    }
}

#[test]
fn test_world_to_minimap_pixel_center() {
    // Position at center of world maps to center of minimap.
    let (px, py): (u32, u32) = world_to_minimap_pixel(
        500.0, 500.0, 0.0, 0.0, 1000.0, 1000.0, 0.0, 0.0, 200.0, 200.0,
    );
    assert_eq!(px, 100);
    assert_eq!(py, 100);
}

#[test]
fn test_world_to_minimap_pixel_clamps_overflow() {
    // Positions beyond world extent are clamped to the native aperture edge.
    let (px, py): (u32, u32) = world_to_minimap_pixel(
        2000.0, 2000.0, 0.0, 0.0, 1000.0, 1000.0, 0.0, 0.0, 200.0, 200.0,
    );
    assert_eq!(px, MINIMAP_WIDTH - 1);
    assert_eq!(py, MINIMAP_HEIGHT - 1);
}

/// Ramps where entry 0 = Gold, entry 1 = DarkBlue, entry 2 = DarkRed (HSV from
/// the retail `[Colors]` list) so dot colors carry the expected hue dominance.
fn test_ramps() -> HouseColorRamps {
    let mk = |name: &str, hsv: [u8; 3]| ColorSchemeEntry {
        name: name.into(),
        hsv,
    };
    HouseColorRamps::from_schemes(&[
        mk("Gold", [43, 239, 255]),
        mk("DarkBlue", [153, 214, 212]),
        mk("DarkRed", [0, 230, 255]),
    ])
}

#[test]
fn test_minimap_entity_visible_for_allied_owner() {
    let mut alliances = HouseAllianceMap::default();
    let allied_names = BTreeSet::from(["AMERICANS".to_string(), "BRITISH".to_string()]);
    alliances.insert("AMERICANS".to_string(), allied_names.clone());
    alliances.insert("BRITISH".to_string(), allied_names);

    let fog = FogState::new(64, 64);
    let pos = Position::new(
        10,
        12,
        0,
        None,
        crate::util::lepton::CELL_CENTER_LEPTON,
        crate::util::lepton::CELL_CENTER_LEPTON,
    );
    assert!(minimap_entity_visible(
        test_intern("Americans"),
        &fog,
        &alliances,
        &pos,
        test_intern("British"),
    ));
}

#[test]
fn test_cell_visibility_color_shrouded_returns_none() {
    let fog = FogState::default();
    let pixel = make_pixel(9, 9, [40, 120, 40, 255]);
    assert_eq!(
        cell_visibility_color(test_intern("Americans"), &fog, &pixel),
        None
    );
}

#[test]
fn playfield_revision_rebuild_gate_observes_two_successive_writers() {
    let bounds = Some(expanded_playfield());
    let initial = PlayfieldAuthorityStamp {
        bounds,
        revision: 0,
    };
    assert!(!playfield_authority_needs_reconcile(
        Some(initial),
        bounds,
        0
    ));
    assert!(playfield_authority_needs_reconcile(
        Some(initial),
        bounds,
        1
    ));
    let second = PlayfieldAuthorityStamp {
        bounds,
        revision: 1,
    };
    assert!(playfield_authority_needs_reconcile(Some(second), bounds, 2));
    assert!(playfield_authority_needs_reconcile(None, bounds, 2));
}

/// The presentation frame of a world holding `entities`, ids resolving
/// through `interner`, as `observer` sees it at `binary_frame`.
fn radar_frame(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    observer: Option<crate::sim::intern::InternedId>,
    binary_frame: u32,
) -> crate::app::presentation::frame::PresentationFrame {
    let mut sim = crate::sim::world::Simulation::new();
    *sim.interner_mut_for_test() = interner.clone();
    *sim.entities_mut_for_test() = entities.clone();
    sim.session_mut_for_test()
        .set_current_house_for_test(observer);
    sim.session_mut_for_test()
        .set_binary_frame_for_test(binary_frame);
    crate::app::presentation::frame::PresentationFrame::of_test(
        &sim,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    )
}

/// [`radar_frame`]'s record of `entity` alone.
fn radar_record(
    entity: &crate::sim::game_entity::GameEntity,
    interner: &crate::sim::intern::StringInterner,
    observer: Option<crate::sim::intern::InternedId>,
    binary_frame: u32,
) -> crate::app::presentation::frame::ObjectRecord {
    let mut entities = crate::sim::entity_store::EntityStore::new();
    entities.insert(entity.clone());
    radar_frame(&entities, interner, observer, binary_frame)
        .object(entity.stable_id())
        .cloned()
        .expect("the inserted entity has a record")
}

fn radar_gate_rules(fields: &str) -> RuleSet {
    RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
        "[VehicleTypes]\n0=DOT\n[DOT]\nStrength=100\n{fields}\n"
    )))
    .expect("radar gate fixture rules")
}

fn radar_gate_fixture(
    owner: &str,
) -> (
    crate::sim::entity_store::EntityStore,
    crate::sim::intern::StringInterner,
    crate::sim::houses::Houses,
) {
    radar_gate_fixture_with(owner, false)
}

/// [`radar_gate_fixture`] with the owner's house `MultiplayPassive` set, the
/// `HouseClass::IsNeutral` fact Phobos' `CanTargetHouse` checks first.
fn radar_gate_fixture_with(
    owner: &str,
    multiplay_passive: bool,
) -> (
    crate::sim::entity_store::EntityStore,
    crate::sim::intern::StringInterner,
    crate::sim::houses::Houses,
) {
    let mut entity = crate::sim::game_entity::GameEntity::test_default(1, "DOT", owner, 0, 0);
    entity.set_in_playfield(true);
    entity.lifecycle.set_in_limbo_for_test(false);
    let mut entities = crate::sim::entity_store::EntityStore::new();
    entities.insert(entity);
    let interner = crate::sim::intern::test_interner();
    let owner_id = interner.get(owner).expect("fixture owner interned");
    let mut houses = crate::sim::houses::Houses::default();
    let mut house = crate::sim::house_state::HouseState::new(owner_id, 0, None, false, 0, 10);
    house.set_multiplay_passive_for_test(multiplay_passive);
    houses.register(house);
    (entities, interner, houses)
}

#[test]
fn radar_pixel_radar_invisible_precedes_radar_visible_but_alliance_restores() {
    let local = test_intern("Local");
    let enemy = test_intern("Enemy");
    let (entities, interner, houses) = radar_gate_fixture("Enemy");
    let entry = RadarTrackerEntry {
        stable_id: 1,
        x: 0,
        y: 0,
    };
    let rules = radar_gate_rules("RadarInvisible=yes\nRadarVisible=yes");
    let fog = FogState::default();
    let mut alliances = HouseAllianceMap::default();
    assert!(!radar_pixel_candidate_eligible(
        entry,
        &radar_frame(&entities, &interner, None, 0),
        &houses,
        Some(local),
        &fog,
        &test_alliances(alliances.clone()),
        true,
        &ControlProjection::for_native_view(
            &test_radar_session(ScenarioGameMode::Skirmish),
            &houses
        ),
        Some(&rules),
        Some(&interner),
        Some((0, 0)),
        None,
    ));

    // RenderCellPixel asks from the current player's house (`0x00655E09`):
    // the enemy's alliance with the player alone does not restore the dot.
    alliances.insert("ENEMY".to_string(), BTreeSet::from(["LOCAL".to_string()]));
    assert!(!radar_pixel_candidate_eligible(
        entry,
        &radar_frame(&entities, &interner, None, 0),
        &houses,
        Some(local),
        &fog,
        &test_alliances(alliances.clone()),
        true,
        &ControlProjection::for_native_view(
            &test_radar_session(ScenarioGameMode::Skirmish),
            &houses
        ),
        Some(&rules),
        Some(&interner),
        Some((0, 0)),
        None,
    ));
    // The player's alliance with the enemy alone restores it.
    alliances.clear();
    alliances.insert("LOCAL".to_string(), BTreeSet::from(["ENEMY".to_string()]));
    assert!(crate::map::houses::is_allied_with(
        &alliances,
        interner.resolve(local),
        interner.resolve(enemy),
    ));
    assert!(radar_pixel_candidate_eligible(
        entry,
        &radar_frame(&entities, &interner, None, 0),
        &houses,
        Some(local),
        &fog,
        &test_alliances(alliances.clone()),
        true,
        &ControlProjection::for_native_view(
            &test_radar_session(ScenarioGameMode::Skirmish),
            &houses
        ),
        Some(&rules),
        Some(&interner),
        Some((0, 0)),
        None,
    ));
}

#[test]
fn radar_invisible_to_house_defaults_to_enemies_for_an_enemy() {
    let local = test_intern("Local");
    let (entities, interner, houses) = radar_gate_fixture("Enemy");
    let entry = RadarTrackerEntry {
        stable_id: 1,
        x: 0,
        y: 0,
    };
    let frame = radar_frame(&entities, &interner, None, 0);
    let fog = FogState::default();
    let eligible = |fields: &str| {
        let rules = radar_gate_rules(fields);
        radar_pixel_candidate_eligible(
            entry,
            &frame,
            &houses,
            Some(local),
            &fog,
            &test_alliances(HouseAllianceMap::default()),
            true,
            &ControlProjection::for_native_view(
                &test_radar_session(ScenarioGameMode::Skirmish),
                &houses,
            ),
            Some(&rules),
            Some(&interner),
            Some((0, 0)),
            None,
        )
    };

    // The absent key and an unknown token keep Phobos' enemy default; an
    // explicit all bucket also hides this enemy.
    for fields in [
        "RadarInvisible=yes",
        "RadarInvisible=yes\nRadarInvisibleToHouse=enemies",
        "RadarInvisible=yes\nRadarInvisibleToHouse=all",
        "RadarInvisible=yes\nRadarInvisibleToHouse=bogus",
        "RadarInvisible=yes\nRadarInvisibleToHouse=<default>",
    ] {
        assert!(!eligible(fields), "{fields}");
    }
    // Owner/allies/none leave the enemy's dot visible to Local.
    for fields in [
        "RadarInvisible=yes\nRadarInvisibleToHouse=owner",
        "RadarInvisible=yes\nRadarInvisibleToHouse=allies",
        "RadarInvisible=yes\nRadarInvisibleToHouse=none",
    ] {
        assert!(eligible(fields), "{fields}");
    }
}

#[test]
fn radar_invisible_to_house_hides_self_and_team_from_the_owner() {
    let (entities, interner, houses) = radar_gate_fixture("Local");
    let local = test_intern("Local");
    let entry = RadarTrackerEntry {
        stable_id: 1,
        x: 0,
        y: 0,
    };
    let frame = radar_frame(&entities, &interner, None, 0);
    let fog = FogState::default();
    let eligible = |fields: &str| {
        let rules = radar_gate_rules(fields);
        radar_pixel_candidate_eligible(
            entry,
            &frame,
            &houses,
            Some(local),
            &fog,
            &test_alliances(HouseAllianceMap::default()),
            true,
            &ControlProjection::for_native_view(
                &test_radar_session(ScenarioGameMode::Skirmish),
                &houses,
            ),
            Some(&rules),
            Some(&interner),
            Some((0, 0)),
            None,
        )
    };

    // The owner asking from its own house is the `Owner` bucket, not the
    // stock two-way ally test.
    for fields in [
        "RadarInvisible=yes\nRadarInvisibleToHouse=owner",
        "RadarInvisible=yes\nRadarInvisibleToHouse=all",
        "RadarInvisible=yes\nRadarInvisibleToHouse=team",
    ] {
        assert!(!eligible(fields), "{fields}");
    }
    for fields in [
        "RadarInvisible=yes\nRadarInvisibleToHouse=enemies",
        "RadarInvisible=yes\nRadarInvisibleToHouse=none",
    ] {
        assert!(eligible(fields), "{fields}");
    }
}

#[test]
fn radar_invisible_to_house_asks_alliance_from_the_object_owner() {
    let local = test_intern("Local");
    let enemy = test_intern("Enemy");
    let (entities, interner, houses) = radar_gate_fixture("Enemy");
    let entry = RadarTrackerEntry {
        stable_id: 1,
        x: 0,
        y: 0,
    };
    let frame = radar_frame(&entities, &interner, None, 0);
    let fog = FogState::default();
    let eligible = |fields: &str, graph: HouseAllianceMap| {
        let rules = radar_gate_rules(fields);
        radar_pixel_candidate_eligible(
            entry,
            &frame,
            &houses,
            Some(local),
            &fog,
            &test_alliances(graph),
            true,
            &ControlProjection::for_native_view(
                &test_radar_session(ScenarioGameMode::Skirmish),
                &houses,
            ),
            Some(&rules),
            Some(&interner),
            Some((0, 0)),
            None,
        )
    };

    // Owner -> Local: Enemy lists Local as its ally, so `allies` hides.
    let mut graph = HouseAllianceMap::default();
    graph.insert("ENEMY".to_string(), BTreeSet::from(["LOCAL".to_string()]));
    assert!(!eligible(
        "RadarInvisible=yes\nRadarInvisibleToHouse=allies",
        graph.clone()
    ));
    // Local -> Enemy: Local lists Enemy, but the object owner does not list
    // Local, so the object is still hostile to Local and `allies` shows it.
    graph.clear();
    graph.insert("LOCAL".to_string(), BTreeSet::from(["ENEMY".to_string()]));
    assert!(eligible(
        "RadarInvisible=yes\nRadarInvisibleToHouse=allies",
        graph.clone()
    ));
    // That same one-way graph is the enemy bucket's answer.
    assert!(!eligible(
        "RadarInvisible=yes\nRadarInvisibleToHouse=enemies",
        graph.clone()
    ));
    // `team` adds the owner bucket; Local is not the object owner.
    assert!(eligible(
        "RadarInvisible=yes\nRadarInvisibleToHouse=team",
        graph.clone()
    ));
    assert!(eligible(
        "RadarInvisible=yes\nRadarInvisibleToHouse=team,owner",
        graph.clone()
    ));
    // The empty graph leaves the enemy hostile to Local: `all` hides.
    assert!(!eligible(
        "RadarInvisible=yes\nRadarInvisibleToHouse=all",
        HouseAllianceMap::default()
    ));
    // Confirm the fixture names the two houses it means to.
    assert!(interner.resolve(local).eq_ignore_ascii_case("LOCAL"));
    assert!(interner.resolve(enemy).eq_ignore_ascii_case("ENEMY"));
}

#[test]
fn radar_invisible_to_house_checks_a_neutral_viewer_before_alliance() {
    let local = test_intern("Local");
    let (entities, interner, mut houses) = radar_gate_fixture_with("Enemy", false);
    let mut viewer = crate::sim::house_state::HouseState::new(local, 0, None, false, 0, 10);
    viewer.set_multiplay_passive_for_test(true);
    houses.register(viewer);
    let entry = RadarTrackerEntry {
        stable_id: 1,
        x: 0,
        y: 0,
    };
    let frame = radar_frame(&entities, &interner, None, 0);
    let fog = FogState::default();
    let eligible = |fields: &str, graph: HouseAllianceMap| {
        let rules = radar_gate_rules(fields);
        radar_pixel_candidate_eligible(
            entry,
            &frame,
            &houses,
            Some(local),
            &fog,
            &test_alliances(graph),
            true,
            &ControlProjection::for_native_view(
                &test_radar_session(ScenarioGameMode::Skirmish),
                &houses,
            ),
            Some(&rules),
            Some(&interner),
            Some((0, 0)),
            None,
        )
    };

    let mut allied = HouseAllianceMap::default();
    allied.insert("ENEMY".to_string(), BTreeSet::from(["LOCAL".to_string()]));
    // `HouseClass::IsNeutral` is `MultiplayPassive`, asked before `IsAlliedWith`.
    for fields in [
        "RadarInvisible=yes\nRadarInvisibleToHouse=neutral",
        "RadarInvisible=yes\nRadarInvisibleToHouse=all",
    ] {
        assert!(!eligible(fields, allied.clone()), "{fields}");
        assert!(
            !eligible(fields, HouseAllianceMap::default()),
            "{fields} without an alliance"
        );
    }
    // A neutral viewer never falls through to the hostile bucket.
    assert!(eligible(
        "RadarInvisible=yes\nRadarInvisibleToHouse=enemies",
        allied.clone()
    ));
    assert!(eligible(
        "RadarInvisible=yes\nRadarInvisibleToHouse=none",
        allied
    ));
}

#[test]
fn radar_invisible_to_house_needs_radar_invisible() {
    let local = test_intern("Local");
    let (entities, interner, houses) = radar_gate_fixture("Enemy");
    let entry = RadarTrackerEntry {
        stable_id: 1,
        x: 0,
        y: 0,
    };
    let frame = radar_frame(&entities, &interner, None, 0);
    let fog = FogState::default();
    let eligible = |fields: &str| {
        let rules = radar_gate_rules(fields);
        radar_pixel_candidate_eligible(
            entry,
            &frame,
            &houses,
            Some(local),
            &fog,
            &test_alliances(HouseAllianceMap::default()),
            true,
            &ControlProjection::for_native_view(
                &test_radar_session(ScenarioGameMode::Skirmish),
                &houses,
            ),
            Some(&rules),
            Some(&interner),
            Some((0, 0)),
            None,
        )
    };
    assert!(eligible("RadarInvisible=no\nRadarInvisibleToHouse=all"));
    assert!(!eligible("RadarInvisible=yes\nRadarInvisibleToHouse=all"));
}

#[test]
fn radar_disguise_house_preserves_owner_alliance_and_spy_null_fallback() {
    let mut entity =
        crate::sim::game_entity::GameEntity::test_default(1, "MGTK", "Americans", 0, 0);
    let observer = test_intern("Soviet");
    // Snapshot the fixture interner after every identity the draw can resolve.
    let interner = crate::sim::intern::test_interner();
    let colors = HouseColorMap::from([
        ("Americans".to_owned(), HouseColorIndex(1)),
        ("Soviet".to_owned(), HouseColorIndex(2)),
    ]);
    let ramps = test_ramps();
    entity
        .seldom
        .disguise
        .as_mut()
        .unwrap()
        .acquire(0, None, None);
    assert_eq!(
        radar_entity_owner_color(
            &radar_record(&entity, &interner, Some(observer), 0),
            Some(&interner),
            &colors,
            &ramps,
            true
        ),
        owner_dot_color("Americans", &colors, &ramps),
        "owner considers viewer allied: actual house, independent of shimmer/sensors",
    );
    entity.set_category_for_test(crate::map::entities::EntityCategory::Infantry);
    assert_eq!(
        radar_entity_owner_color(
            &radar_record(&entity, &interner, Some(observer), 0),
            Some(&interner),
            &colors,
            &ramps,
            false
        ),
        owner_dot_color("Soviet", &colors, &ramps),
        "Infantry5226C0 NULL disguise house falls back to CurrentHouse",
    );
}

#[test]
fn mirage_radar_house_and_null_pixel_match_original_executable() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/mirage_disguise.json",
    ))
    .unwrap();
    let null_row = corpus["radar"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "enemy_null_house")
        .unwrap();
    let pixel = null_row["pixel"].as_u64().unwrap() as u16;
    let rgb = crate::render::native_surface_format::RGB565.unpack_rgb8(pixel);
    let null_color = crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
        .quantize_rgba8([rgb[0], rgb[1], rgb[2], 255]);
    assert_eq!(null_row["rng_before"], null_row["rng_after"]);
    let mut entity =
        crate::sim::game_entity::GameEntity::test_default(1, "MGTK", "Americans", 0, 0);
    // The capture resolves the viewer's name, so intern it before the copy.
    let observer = test_intern("Soviet");
    let interner = crate::sim::intern::test_interner();
    let colors = HouseColorMap::from([("Americans".to_owned(), HouseColorIndex(1))]);
    let ramps = test_ramps();
    for row in corpus["observer"].as_array().unwrap() {
        let input = &row["input"];
        let disguised = input["raw_disguised"].as_bool().unwrap();
        let disguise = entity.seldom.disguise.as_mut().unwrap();
        if disguised {
            disguise.acquire(0, None, None);
        } else {
            disguise.clear_unit();
        }
        let native_owner = u64::from_str_radix(
            row["actual_house"]
                .as_str()
                .unwrap()
                .strip_prefix("0x")
                .unwrap(),
            16,
        )
        .unwrap();
        let getter_owner = row["outputs"]["house_arg0"].as_u64().unwrap();
        assert!(
            getter_owner == 0 || getter_owner == native_owner,
            "declared NULL Mirage house"
        );
        let expected = if !disguised || getter_owner == native_owner {
            owner_dot_color("Americans", &colors, &ramps)
        } else {
            null_color
        };
        assert_eq!(
            radar_entity_owner_color(
                &radar_record(&entity, &interner, Some(observer), 0),
                Some(&interner),
                &colors,
                &ramps,
                input["owner_allied"].as_bool().unwrap()
            ),
            expected,
            "{}: native +D0(0) identity; existing packed presentation transport",
            row["name"]
        );
    }
}
