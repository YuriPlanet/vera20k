use super::*;

/// A frame is captured for every object before each lent tick: its record
/// copies what drawing reads, not whole components. A new field that pushes
/// it past the ceiling copies more than drawing needs.
#[cfg(all(
    target_pointer_width = "64",
    not(any(feature = "phobos", feature = "debug-tools"))
))]
#[test]
fn the_draw_record_stays_under_its_ceiling() {
    let size = std::mem::size_of::<ObjectRecord>();
    assert!(size <= CEILING, "ObjectRecord is {size} bytes");
}

#[cfg(all(
    target_pointer_width = "64",
    not(any(feature = "phobos", feature = "debug-tools"))
))]
// 824 since an SHP Unit's draw reads three more of its fields: the body's
// current facing (`shp_body_facing`), the Foot occupation enable and
// IsOnCarryall. Four bytes of state, one alignment step of the record.
// 832 since the modules' looks and status amounts (`ModuleFacts`):
// one pointer, the facts themselves boxed for the few objects that have any.
// The Phobos shield (#5835) and AttachEffects (#5880) share one boxed record.
// Custom insignia's current weapon slot and transport cargo also live in
// `ModuleFacts`, so an object without them keeps the record's old size.
// 856 since the upgrade crate levels by kind (`upgrades`, seven u16, read
// for the symbols under every drawn unit): 14 bytes and the alignment.
const CEILING: usize = 856;

/// A record is found by its stable id and a missing id is not.
#[test]
fn a_frame_finds_records_by_id() {
    use crate::map::entities::EntityCategory;
    use crate::sim::{combat::Health, game_entity::GameEntity};

    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    let tank = sim.intern("MTNK");
    for id in [3, 7, 20] {
        sim.entities_mut_for_test()
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                id,
                10 + id as u16,
                10,
                0,
                0,
                owner,
                Health::new(100),
                tank,
                EntityCategory::Unit,
                0,
                5,
                false,
            ));
    }
    let frame = PresentationFrame::of_test(&sim, crate::rules::ruleset::RuleSet::empty_for_test());
    for id in [3, 7, 20] {
        let record = frame.object(id).expect("captured");
        assert_eq!(record.stable_id(), id);
        assert!(!record.has_deploy_anim());
        assert!(record.answers.phobos.is_none());
        assert!(record.phobos_attach_effects().is_empty());
        assert!(record.shield().is_none());
    }
    assert!(frame.object(8).is_none() && frame.object(21).is_none());
}

/// The slot index answers as a search of every id does: for ids in a dense
/// run and far apart, and for ids before, between and past them.
#[test]
fn the_slot_index_answers_as_a_search_of_every_id() {
    let ids = [5, 6, 7, 8, 300, 301, 4_000, 1_000_000];
    let index = SlotIndex::of(&ids);
    for id in [
        0, 4, 5, 8, 9, 300, 302, 4_000, 999_999, 1_000_000, 1_000_001,
    ] {
        assert_eq!(index.slot(&ids, id), ids.binary_search(&id).ok(), "id {id}");
    }
    assert_eq!(index.slot(&ids, u64::MAX), None);
    assert_eq!(SlotIndex::of(&[]).slot(&[], 5), None);
    assert_eq!(SlotIndex::of(&[9]).slot(&[9], 9), Some(0));
}

/// The building walk lists exactly the Structure records, in stable-id
/// order, between and after other objects.
#[test]
fn a_frame_lists_its_buildings_in_id_order() {
    use crate::map::entities::EntityCategory;
    use crate::sim::{combat::Health, game_entity::GameEntity};

    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    let tank = sim.intern("MTNK");
    let yard = sim.intern("GACNST");
    for (id, kind, category) in [
        (3, tank, EntityCategory::Unit),
        (7, yard, EntityCategory::Structure),
        (20, tank, EntityCategory::Unit),
        (25, yard, EntityCategory::Structure),
    ] {
        sim.entities_mut_for_test()
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                id,
                10 + id as u16,
                10,
                0,
                0,
                owner,
                Health::new(100),
                kind,
                category,
                0,
                5,
                false,
            ));
    }
    let frame = PresentationFrame::of_test(&sim, crate::rules::ruleset::RuleSet::empty_for_test());
    let buildings: Vec<u64> = frame
        .structures()
        .map(|record| record.stable_id())
        .collect();
    assert_eq!(buildings, [7, 25]);
}

/// The local player's build-area providers survive the presentation copy's
/// deliberately detached entity store. The placement outline reads this
/// retained set while a simulation tick is lent.
#[test]
fn build_area_providers_survive_the_presentation_copy() {
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::runtime::{SimResources, SimRuntime};
    use std::sync::Arc;

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[Countries]\n0=Americans\n[BuildingTypes]\n0=GACNST\n\
             [GACNST]\nOwner=Americans\nBaseNormal=yes\n",
        ),
        &IniFile::from_str("[GACNST]\nFoundation=2x2\n"),
    )
    .unwrap();
    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    let other = sim.intern("Russians");
    let kind = sim.intern("GACNST");
    sim.session_mut_for_test().set_current_house_for_test(Some(owner));
    let (mut yard, hot) = GameEntity::new_at_frame_zero_for_test(
        1,
        10,
        10,
        0,
        0,
        owner,
        Health::new(1000),
        kind,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    yard.seldom
        .type_facts
        .set_foundation_for_test("2x2".to_owned().into());
    sim.entities_mut_for_test().insert_with_hot_for_test(yard, hot);
    sim.add_entity_occupancy(1);

    let expected = sim.build_area_provider_cells(&rules, owner);
    assert_eq!(expected, [(10, 10), (10, 11), (11, 10), (11, 11)]);
    let mut host = crate::app::match_runtime::sim_host::SimHost::without_drivers_for_test();
    host.install(Some(SimRuntime {
        simulation: sim,
        resources: Arc::new(SimResources::new(rules)),
    }));
    let mut cache = crate::app::presentation::frame_cache::PresentationFrameCache::default();
    let inactive = cache.frame(&host).unwrap();
    assert!(inactive.build_area_provider_cells(owner).is_empty());

    cache.capture_build_area(&host, true);
    let frame = cache.frame(&host).unwrap();
    assert_eq!(frame.build_area_provider_cells(owner), expected);
    assert!(frame.build_area_provider_cells(other).is_empty());
    let prep = cache.prepare_lend(&mut host);
    assert!(host.lend_prepared(Box::new(|_| Box::new(())), prep));
    assert_eq!(cache.frame(&host).unwrap().build_area_provider_cells(owner), expected);
    assert!(host.take_job_result().is_some());

    cache.capture_build_area(&host, false);
    host.write_sim(crate::app::match_runtime::sim_host::SimWrite::Command);
    assert!(cache.frame(&host).unwrap().build_area_provider_cells(owner).is_empty());
}

/// The line walks visit exactly the records that can draw a tactical line
/// (`TacticalClass_Draw`'s Techno walk), in stable-id order: a selected
/// object, a mind-control manager and its captive, but not the idle objects
/// between them. An airstrike designation or psychic detection lists a
/// record too.
#[test]
fn a_frame_lists_the_objects_that_can_draw_a_line() {
    use crate::map::entities::EntityCategory;
    use crate::sim::capture_manager::{CaptureManagerState, MindControlLink};
    use crate::sim::{combat::Health, game_entity::GameEntity};

    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    let tank = sim.intern("MTNK");
    for id in [3, 7, 12, 20, 25] {
        let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
            id,
            10 + id as u16,
            10,
            0,
            0,
            owner,
            Health::new(100),
            tank,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        match id {
            7 => entity.seldom.selection.set_selected_for_test(true),
            12 => entity.set_capture_manager_for_test(Box::new(
                CaptureManagerState::with_victims_for_test(1, false, &[25]),
            )),
            25 => entity.seldom.mind_control = MindControlLink::controlled_by_for_test(12),
            _ => {}
        }
        sim.entities_mut_for_test().insert_pair((entity, hot));
    }
    let frame = PresentationFrame::of_test(&sim, crate::rules::ruleset::RuleSet::empty_for_test());
    let sources: Vec<u64> = frame
        .line_sources()
        .map(|record| record.stable_id())
        .collect();
    assert_eq!(sources, [7, 12, 25]);

    let mut detected = frame.object(3).expect("captured").clone();
    assert!(!detected.may_draw_a_line());
    detected.place.psychically_detected = true;
    assert!(detected.may_draw_a_line());
    let mut designating = frame.object(20).expect("captured").clone();
    let origin = crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 };
    designating.place.airstrike_designation = Some(AirstrikeDesignation {
        coords: [origin; 2],
        color: [0; 3],
    });
    assert!(designating.may_draw_a_line());
}

/// An SHP Unit's body reads PrimaryFacing at the committed frame through
/// gamemd's Current (called at `0x0073C636`), or under Ares through its own
/// copy (`0x10048064..0x10048102`): on the first frame of a ROT 5 turn from
/// 0x4000 to 0 they answer 0x3FFC and 0x4000
/// (`tools/spatial_oracle/facing_class_ares.json`).
#[test]
fn an_shp_body_reads_primary_facing_through_the_games_current() {
    use crate::map::entities::EntityCategory;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::{game_entity::GameEntity, movement::FacingClass};

    let ares = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nImmuneToAbduction=yes\n",
    ))
    .unwrap();
    assert!(ares.ares());
    let entity =
        GameEntity::test_default_of_category(1, "TANK", "Americans", 0, 0, EntityCategory::Unit);
    let mut body_facing = FacingClass::new(0, 5);
    body_facing.snap(0x4000, 0);
    body_facing.set(0, 0);
    assert_eq!(
        [RuleSet::empty_for_test(), &ares].map(|rules| {
            ObjectRecord::of_test_in_with_body_facing(&entity, body_facing, None, rules)
                .shp_body_facing
        }),
        [0x3FFC, 0x4000]
    );
}

/// Capturing a presentation frame resolves Ares alpha-image glows against live
/// objects so rendering beside a presentation copy preserves cloak-transition,
/// disguise and invisibility hiding as well as directional facing frames.
#[test]
fn ares_alpha_shapes_capture_visibility_and_facing_frame_for_presentation_copy() {
    use crate::app::match_runtime::sim_host::SimHost;
    use crate::app::presentation::frame_cache::PresentationFrameCache;
    use crate::rules::alpha_image_assets::AlphaImage;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::cloak_disguise::{CloakRuntime, DisguiseRuntime};
    use crate::sim::runtime::{SimResources, SimRuntime};
    use std::sync::Arc;

    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nCloakingStages=9\nCloakDelay=0\n\
         [VehicleTypes]\n0=LAMPUNIT\n1=CLOAKLAMP\n\
         [BuildingTypes]\n0=INVISLAMP\n\
         [LAMPUNIT]\nAlphaImage=GLOW\nStrength=100\nSpeed=6\nImmuneToAbduction=yes\n\
         [CLOAKLAMP]\nAlphaImage=GLOW\nStrength=100\nSpeed=6\nCloakable=yes\nCloakingSpeed=1\n\
         [INVISLAMP]\nAlphaImage=GLOW\nStrength=100\nFoundation=1x1\nInvisibleInGame=yes\n",
    ))
    .unwrap();
    assert!(rules.ares());
    rules.supply_alpha_image_for_test(
        "GLOW",
        AlphaImage::frames_for_test(
            [60, 30],
            vec![
                ([0, 0, 1, 1], vec![254]),
                ([0, 0, 1, 1], vec![254]),
                ([0, 0, 1, 1], vec![254]),
                ([0, 0, 1, 1], vec![254]),
            ],
        ),
    );

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let visible = sim
        .spawn_object("LAMPUNIT", "Americans", 10, 10, 0, &rules)
        .expect("visible vehicle");
    let cloaking = sim
        .spawn_object("CLOAKLAMP", "Americans", 12, 10, 0, &rules)
        .expect("cloaking vehicle");
    let disguised = sim
        .spawn_object("LAMPUNIT", "Americans", 14, 10, 0, &rules)
        .expect("disguised vehicle");
    let invisible = sim
        .spawn_object("INVISLAMP", "Russians", 16, 10, 0, &rules)
        .expect("invisible enemy building");

    // Start the cloakable vehicle uncloaked, then tick into a real mid-cloak
    // transition (state 1, depth > 0) where its alpha shape remains alive and
    // relies on Ares's draw-time visibility check to stay hidden.
    let initial_frame = sim.session().binary_frame();
    sim.entities_mut_for_test()
        .get_mut_for_test(cloaking)
        .unwrap()
        .set_cloak_for_test(Some(Box::new(CloakRuntime::new(initial_frame as i32))));
    for _ in 0..3 {
        sim.advance_tick(&[], Some(&rules), None, None, 22);
    }
    let cloak = sim
        .entities()
        .get(cloaking)
        .unwrap()
        .cloak()
        .expect("cloak state");
    assert_eq!(cloak.state(), 1, "vehicle is actively cloaking");
    assert!(cloak.depth() > 0, "cloak progress has left normal visibility");

    let binary_frame = sim.session().binary_frame();
    sim.entities_mut_for_test()
        .body_facing_mut_for_test(visible)
        .unwrap()
        .snap(0x8000, binary_frame);
    {
        let mut disguise = DisguiseRuntime::new(binary_frame);
        disguise.acquire(binary_frame, None, None);
        sim.entities_mut_for_test()
            .get_mut_for_test(disguised)
            .unwrap()
            .seldom
            .disguise = Some(disguise);
    }
    assert!(
        !sim.entities()
            .get(invisible)
            .unwrap()
            .seldom
            .discovery
            .owned_by_current_house(),
        "enemy InvisibleInGame building is not owned by the current house"
    );

    let mut host = SimHost::without_drivers_for_test();
    let mut cache = PresentationFrameCache::default();
    host.install(Some(SimRuntime {
        simulation: sim,
        resources: Arc::new(SimResources::new(rules.clone())),
    }));
    cache.ensure_frame(&mut host);
    host.ensure_presentation_copy();
    assert!(host.presentation().is_some());

    let frame = cache.frame(&host).expect("cached presentation frame");
    let expected_image = rules.alpha_image("GLOW").expect("supplied alpha image");
    assert_eq!(frame.scene.alpha_shapes.len(), 1);
    let draw = &frame.scene.alpha_shapes[0];
    assert!(Arc::ptr_eq(&draw.image, expected_image));
    assert_eq!(
        draw.frame,
        expected_image.facing_frame(0x8000),
        "captured glow preserves the visible vehicle's directional facing frame"
    );
    assert_ne!(draw.frame, 0);
}

/// Capturing a presentation frame resolves translucent-fog concealment against
/// live multi-cell building foundations so rendering beside a presentation
/// copy never reads detached entities and preserves Fog-of-War edge behavior.
#[test]
fn translucent_fog_concealment_captures_multi_cell_building_fog_for_presentation_copy() {
    use crate::app::match_runtime::sim_host::SimHost;
    use crate::app::presentation::frame_cache::PresentationFrameCache;
    use crate::map::entities::EntityCategory;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::runtime::{SimResources, SimRuntime};
    use crate::sim::vision::FogState;
    use std::sync::Arc;

    let rules = RuleSet::empty_for_test().clone();
    let mut sim = Simulation::new();
    let viewer = sim.intern("Americans");
    let enemy = sim.intern("Russians");
    let ally = sim.intern("French");
    sim.session_mut_for_test().set_current_house_for_test(Some(viewer));
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = true;
    sim.house_alliances_mut_for_test().insert(
        "AMERICANS".to_string(),
        std::collections::BTreeSet::from(["FRENCH".to_string()]),
    );

    let insert = |sim: &mut Simulation, id: u64, rx: u16, ry: u16, owner, kind: &str, cat| {
        let type_id = sim.intern(kind);
        sim.entities_mut_for_test()
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                id,
                rx,
                ry,
                0,
                0,
                owner,
                Health::new(100),
                type_id,
                cat,
                0,
                0,
                false,
            ))
    };
    let enemy_unit = insert(&mut sim, 1, 3, 3, enemy, "HTNK", EntityCategory::Unit);
    let enemy_bldg = insert(&mut sim, 5, 3, 3, enemy, "NAPOWR", EntityCategory::Structure);
    let own_bldg = insert(&mut sim, 2, 3, 3, viewer, "GAPOWR", EntityCategory::Structure);
    let ally_bldg = insert(&mut sim, 3, 3, 3, ally, "GAPOWR", EntityCategory::Structure);
    let big_enemy = insert(&mut sim, 4, 6, 6, enemy, "NACNST", EntityCategory::Structure);
    sim.entities_mut_for_test()
        .get_mut_for_test(big_enemy)
        .unwrap()
        .seldom
        .type_facts
        .set_foundation_for_test("2x2".to_string().into());

    let mut fog = FogState::new(16, 16);
    // Cell (3, 3) explored once, out of current sight, and stamped fogged.
    fog.set_ground_bits_for_test(viewer, 3, 3, 0x08);
    fog.set_cell_object_fogged_for_test(viewer, (3, 3), true);
    // 2x2 enemy building at (6..=7, 6..=7): anchor (6, 6) stays shrouded, only
    // SE corner (7, 7) is explored and unfogged.
    for &(x, y) in &[(6, 6), (7, 6), (6, 7), (7, 7)] {
        fog.set_cell_object_fogged_for_test(viewer, (x, y), true);
    }
    fog.set_ground_bits_for_test(viewer, 7, 7, 0x08);
    fog.set_cell_object_fogged_for_test(viewer, (7, 7), false);
    *sim.fog_mut_for_test() = fog;

    let mut host = SimHost::without_drivers_for_test();
    let mut cache = PresentationFrameCache::default();
    host.install(Some(SimRuntime {
        simulation: sim,
        resources: Arc::new(SimResources::new(rules)),
    }));
    cache.ensure_frame(&mut host);
    host.ensure_presentation_copy();
    assert!(host.presentation().is_some());

    let frame = cache.frame(&host).expect("captured frame");
    assert!(
        frame.object(enemy_unit).unwrap().seen.translucent_fog_concealed,
        "enemy unit outside current sight is concealed"
    );
    assert!(
        frame.object(enemy_bldg).unwrap().seen.translucent_fog_concealed,
        "fogged enemy building at explored cell is concealed"
    );
    assert!(
        !frame.object(own_bldg).unwrap().seen.translucent_fog_concealed
            && !frame.object(ally_bldg).unwrap().seen.translucent_fog_concealed,
        "own and allied buildings are never concealed"
    );
    assert!(
        !frame.object(big_enemy).unwrap().seen.translucent_fog_concealed,
        "2x2 enemy building stays visible while any footprint cell is explored and unfogged"
    );

    // Stamping the last unfogged footprint cell conceals the building.
    host.write_sim(crate::app::match_runtime::sim_host::SimWrite::Command)
        .unwrap()
        .simulation
        .fog_mut_for_test()
        .set_cell_object_fogged_for_test(viewer, (7, 7), true);
    cache.ensure_frame(&mut host);
    host.ensure_presentation_copy();
    let frame = cache.frame(&host).expect("recaptured frame");
    assert!(
        frame.object(big_enemy).unwrap().seen.translucent_fog_concealed,
        "2x2 enemy building conceals once every footprint cell is fogged"
    );

    // Defeating the local house drops FogOfWar concealment while keeping ground shroud.
    {
        let rt = host
            .write_sim(crate::app::match_runtime::sim_host::SimWrite::Command)
            .unwrap();
        let mut defeated = HouseState::new(viewer, 0, None, true, 0, 0);
        defeated.set_is_defeated_for_test(true);
        rt.simulation.houses_mut_for_test().register(defeated);
    }
    cache.ensure_frame(&mut host);
    host.ensure_presentation_copy();
    let frame = cache.frame(&host).expect("recaptured frame after defeat");
    assert!(!frame.object(enemy_unit).unwrap().seen.translucent_fog_concealed);
    assert!(!frame.object(enemy_bldg).unwrap().seen.translucent_fog_concealed);
    assert!(
        frame.object(big_enemy).unwrap().seen.translucent_fog_concealed,
        "ground shroud at shrouded anchor cell still conceals after FogOfWar drops"
    );
}
