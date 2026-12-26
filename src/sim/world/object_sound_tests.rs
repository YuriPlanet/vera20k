//! Trigger actions 99/116 and `ObjectClass::AI`'s sound block through the
//! production map reader, trigger poll and object visits. Control flow is
//! instruction-level reading (see the module doc); these are Rust
//! regressions, not native executions.

use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::sim_state_access::install_waypoints;
use crate::sim::world::sim_state_access::rng_state;

fn sounds() -> SoundRegistry {
    SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=TestAmbient\n1=CowAmbient\n\
         [TestAmbient]\nSounds=amb1\n[CowAmbient]\nSounds=cow1\n",
    ))
}

/// One Neutral trigger on a repeat-0 Tag whose only event is 8 ("any event")
/// and whose only action is `action`, plus waypoint 1 at cell (5, 6).
fn sim_with_trigger(action: &str) -> (Simulation, crate::map::map_file::MapFile) {
    sim_with_actions(1, action)
}

fn sim_with_actions(count: usize, action: &str) -> (Simulation, crate::map::map_file::MapFile) {
    let text = format!(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
         [Waypoints]\n1=6005\n\
         [Triggers]\nAMB=Neutral,<none>,Ambient,0,1,1,1,0\n\
         [Events]\nAMB=1,8,0,0\n\
         [Actions]\nAMB={count},{action}\n\
         [Tags]\nAMBTAG=0,Ambient tag,AMB\n"
    );
    let map = crate::map::map_file::MapFile::from_bytes(text.as_bytes()).unwrap();
    let mut sim = Simulation::new();
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(
        32,
        32,
        crate::map::resolved_terrain::test_clear_cell,
    ));
    sim.session.install_waypoints(&map.waypoints);
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        Some(&sounds()),
        None,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    (sim, map)
}

fn poll(sim: &mut Simulation) {
    sim.advance_triggers(
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut FrameEffects::default(),
    );
}

fn insert_structure(sim: &mut Simulation, id: u64, type_name: &str, cell: (u16, u16)) {
    let owner = sim.interner.intern("Neutral");
    let type_ref = sim.interner.intern(type_name);
    let entity = GameEntity::new_at_frame_zero_for_test(
        id,
        cell.0,
        cell.1,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id().max(id + 1));
    sim.substrate.entities.insert_pair(entity);
    sim.add_entity_occupancy(id);
}

/// The waypoint cell's centre (`trigger_waypoint_location` on flat level-0
/// ground).
const WAYPOINT_COORD: DriveCoord = DriveCoord {
    x: 5 * 256 + 128,
    y: 6 * 256 + 128,
    z: 0,
};

#[test]
fn event_8_springs_on_the_first_logic_poll_and_plays_action_99_at_the_waypoint() {
    let (mut sim, _) = sim_with_trigger("99,7,TestAmbient,0,0,0,0,B");
    poll(&mut sim);
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::VocAtCoord { sound_id, coordinate, flags: 1 }]
            if sound_id.resolve(None) == Some("TestAmbient") && *coordinate == WAYPOINT_COORD
    ));
    // Repeat 0: the Tag is gone, so later polls play nothing.
    sim.sound_events.clear_for_test();
    poll(&mut sim);
    assert!(sim.sound_events.is_empty());
}

#[test]
fn action_99_with_minus_one_clears_the_custom_sound_and_detaches_its_handle() {
    let (mut sim, _) = sim_with_trigger("99,7,NoSuchSound,0,0,0,0,B");
    insert_structure(&mut sim, 40, "CAWASH18", (5, 6));
    sim.object_custom_sounds
        .insert(40, "TestAmbient".to_owned().into());
    poll(&mut sim);
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::ObjectSoundDetached { owner }] if *owner == custom_sound_owner(40)
    ));
    assert!(sim.object_custom_sounds.is_empty());
}

fn insert_tree(sim: &mut Simulation, id: u64, cell: (u16, u16)) {
    let type_ref = sim.interner.intern("TREE01");
    sim.terrain_objects.objects_mut_for_test().insert(
        id,
        TerrainObjectState::for_test(id, type_ref, cell.0, cell.1),
    );
    sim.terrain_objects
        .cell_index_mut_for_test()
        .insert(cell, id);
}

#[test]
fn action_99_takes_the_cell_terrain_without_a_building_and_its_uninit_detaches() {
    let (mut sim, _) = sim_with_trigger("99,7,TestAmbient,0,0,0,0,B");
    insert_tree(&mut sim, 41, (5, 6));
    poll(&mut sim);
    assert!(sim.sound_events.is_empty());
    assert_eq!(
        sim.object_custom_sounds
            .get(&41)
            .and_then(crate::rules::sound_ini::SoundReference::name),
        Some("TestAmbient")
    );

    // TerrainClass::AI calls ObjectClass::AI first.
    object_ai_sounds(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &sim.object_custom_sounds,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.super_weapons,
        41,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut FrameEffects::default(),
    );
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::AnimationStarted { anim_id, sound_id, world }]
            if *anim_id == custom_sound_owner(41)
                && sound_id.resolve(None) == Some("TestAmbient")
                && (world.x, world.y, world.z) == (WAYPOINT_COORD.x, WAYPOINT_COORD.y, 0)
    ));

    // The tree's UnInit Limbo detaches its handle.
    sim.sound_events.clear_for_test();
    assert!(sim.retire_non_entity_object(41, crate::sim::world::UninitContext::default()));
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::ObjectSoundDetached { owner }] if *owner == custom_sound_owner(41)
    ));
}

#[test]
fn action_116_without_an_object_preserves_full_waypoint_and_request_flags() {
    let (mut sim, _) = sim_with_trigger("116,0,0,0,0,0,0,B");
    let before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    poll(&mut sim);
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::VocStopAtCoord { coordinate, flags: 1 }]
            if *coordinate == WAYPOINT_COORD
    ));
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        before
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_terrain_ambient_reaches_logic_saved_load_and_lethal_cleanup() {
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    use crate::rules::retail_ini_fixture::retail_ini;

    let (Some(root), Some(art), Some(sound), Some(mode)) = (
        retail_ini("rulesmd.ini"),
        retail_ini("artmd.ini"),
        retail_ini("soundmd.ini"),
        retail_ini("mpbattlemd.ini"),
    ) else {
        return;
    };
    let catalog = std::sync::Arc::new(SoundRegistry::from_ini(&sound));
    assert!(catalog.get("OreMineExtract").is_some());
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        art,
        catalog,
        Default::default(),
    )
    .unwrap();
    // Authored activation: retain the real drill/weapon data, permitting damage.
    let rules = owner
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(Some(&mode)),
            &IniFile::from_str("[TIBTRE01]\nAmbientSound=OreMineExtract\nImmune=no\n"),
        )
        .unwrap()
        .into_parts()
        .0;
    let mut sim = Simulation::new();
    sim.playfield_bounds =
        Some(crate::map::playfield::PlayfieldBounds::from_normalized_local_size(8, 0, 0, 8, 8));
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(
        32,
        32,
        crate::map::resolved_terrain::test_clear_cell,
    ));
    crate::sim::terrain_spawn::construct_terrain_objects(
        &mut sim,
        &[crate::map::overlay::TerrainObject {
            name: "TIBTRE01".into(),
            rx: 5,
            ry: 6,
        }],
        &rules,
        false,
    );
    let id = *sim.terrain_objects.objects().keys().next().unwrap();
    crate::sim::terrain_object::mark_terrain_occupation(
        sim.terrain_objects.get(id).unwrap(),
        sim.map.resolved_terrain.as_mut(),
    );
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    assert_eq!(sim.live_object_order_snapshot(), [id]);
    set_custom_sound(
        &mut sim.substrate.entities,
        &mut sim.sound_events,
        &mut sim.object_custom_sounds,
        id,
        Some(&crate::rules::sound_ini::SoundReference::Name(
            "CowAmbient".into(),
        )),
    );
    sim.advance_live_object_pass(&rules, None, &mut FrameEffects::default())
        .unwrap();
    let starts = |events: &[SimSoundEvent]| {
        assert!(matches!(events, [
            SimSoundEvent::AnimationStarted { anim_id: ambient, sound_id, world },
            SimSoundEvent::AnimationStarted { anim_id: custom, sound_id: custom_sound, .. },
        ] if *ambient == ambient_sound_owner(id) && sound_id.name_in(&rules) == "OreMineExtract"
            && *custom == custom_sound_owner(id) && custom_sound.name_in(&rules) == "CowAmbient"
            && (world.x, world.y, world.z) == (WAYPOINT_COORD.x, WAYPOINT_COORD.y, 0)));
    };
    starts(sim.sound_events.as_slice());
    sim.sound_events.clear_for_test();

    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "terrain-ambient", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    let saved = crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
    let processed = crate::util::save_codec::deserialize(&saved).unwrap();
    let loaded_rules = owner.project_saved_scenario_rules(&processed).unwrap();
    // The app restores the resolved map separately from retained save state.
    restored.map.resolved_terrain = sim.map.resolved_terrain.clone();
    assert!(rebuild_dynamic_navigation(
        restored.playfield_bounds(),
        &restored.substrate.entities,
        &restored.interner,
        &mut restored.map.zone_grid,
        &mut restored.map.path_grid,
        &mut restored.map.structure_navigation_cells,
        restored.map.resolved_terrain.as_ref(),
        restored.map.bridge_state.as_ref(),
        restored.map.overlay_grid.as_ref(),
        &loaded_rules
    ));
    let zone_slots = |world: &Simulation| {
        let graph = world
            .zone_grid()
            .unwrap()
            .hierarchy_for(crate::rules::locomotor_type::MovementZone::Normal)
            .unwrap();
        std::array::from_fn::<_, 3, _>(|level| graph.level(level).unwrap().record_slot_count())
    };
    let initial_slots = zone_slots(&sim);
    assert_eq!(zone_slots(&restored), initial_slots);
    restored
        .advance_live_object_pass(&loaded_rules, None, &mut FrameEffects::default())
        .unwrap();
    starts(restored.sound_events.as_slice());
    restored.sound_events.clear_for_test();

    // Direct UnInit and a lethal receiver must stop +3C before detaching +50.
    let stops = |events: &[SimSoundEvent]| {
        assert!(matches!(events, [
            SimSoundEvent::AnimationStopped { anim_id, stop_sound_id: None, .. },
            SimSoundEvent::ObjectSoundDetached { owner },
        ] if *anim_id == ambient_sound_owner(id) && *owner == custom_sound_owner(id)));
    };
    struct StopBoundary {
        id: u64,
        delivered: std::cell::Cell<usize>,
        stopped: std::cell::Cell<bool>,
    }
    impl crate::sim::world::SoundBoundary for StopBoundary {
        fn consume(
            &mut self,
            sim: crate::sim::world::ClientWorld<'_>,
            _: &RuleSet,
            events: &[SimSoundEvent],
        ) {
            for event in events.iter().skip(self.delivered.get()) {
                if matches!(event, SimSoundEvent::AnimationStopped { anim_id, .. }
                    if *anim_id == ambient_sound_owner(self.id))
                {
                    // ObjectLimbo5F4D79..5F4DD3: the cell is gone when the
                    // synchronous audio consumer hears the stop (Live/Logic
                    // and Display are not in the client's view).
                    assert_eq!(
                        sim.resolved_terrain()
                            .and_then(|terrain| terrain.cell(5, 6))
                            .map(|cell| cell.terrain_object_occupation),
                        Some(None),
                        "the cell is removed before the stop"
                    );
                    self.stopped.set(true);
                }
            }
            self.delivered.set(events.len());
        }
        fn delivered(&self) -> usize {
            self.delivered.get()
        }
    }
    let boundary = || StopBoundary {
        id,
        delivered: Default::default(),
        stopped: Default::default(),
    };
    let holds_tree = |world: &Simulation| {
        world
            .map
            .resolved_terrain
            .as_ref()
            .and_then(|terrain| terrain.cell(5, 6))
            .is_some_and(|cell| cell.terrain_object_occupation.is_some())
    };
    assert!(holds_tree(&sim));
    let mut direct = boundary();
    assert!(
        sim.retire_non_entity_object(
            id,
            crate::sim::world::UninitContext::new(&rules)
                .with_effects(&mut FrameEffects::for_sound(&mut direct))
        )
    );
    assert!(direct.stopped.get());
    stops(sim.sound_events.as_slice());
    let direct_slots = zone_slots(&sim);
    assert_ne!(
        direct_slots, initial_slots,
        "installed hierarchy must exercise local repair"
    );
    let warhead_ref = restored.intern("AP");
    assert!(holds_tree(&restored));
    let mut lethal = boundary();
    restored.commit_noncombat_aoe_receivers(
        &loaded_rules,
        None,
        &[crate::sim::combat::combat_aoe::AreaDamageReceiver::Terrain(
            crate::sim::combat::TerrainDamageEvent {
                damage_writeback: None,
                stable_id: id,
                rx: 5,
                ry: 6,
                damage: 1000,
                distance_leptons: 0,
                warhead_ref,
                near_center_ic_isolation_eligible: false,
                ignore_defenses: false,
            },
        )],
        &mut FrameEffects::for_sound(&mut lethal),
    );
    assert!(lethal.stopped.get());
    stops(restored.sound_events.as_slice());
    assert_eq!(
        zone_slots(&restored),
        direct_slots,
        "native TerrainLimbo71CA2A..71CA51 publishes once for direct and lethal UnInit; receiver delivery must not replay it"
    );
    assert!(!restored.terrain_objects.get(id).unwrap().object_alive());
    assert!(restored.live_object_order_snapshot().is_empty());
    restored.sound_events.clear_for_test();
    restored
        .advance_live_object_pass(&loaded_rules, None, &mut FrameEffects::default())
        .unwrap();
    assert!(restored.sound_events.is_empty());
}

#[test]
fn a_custom_sound_reaches_the_hash_and_a_snapshot_restore_rejects_its_missing_object() {
    let mut sim = Simulation::new();
    let empty = sim.state_hash();
    sim.object_custom_sounds
        .insert(77, "TestAmbient".to_owned().into());
    assert_ne!(sim.state_hash(), empty, "+0x64 reaches the state hash");

    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "custom_sound", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    assert_eq!(
        restored
            .object_custom_sounds
            .get(&77)
            .and_then(crate::rules::sound_ini::SoundReference::name),
        Some("TestAmbient")
    );
    // No Building or Terrain 77 exists, so the sound has no owner.
    let error = restored.restore_after_snapshot_load().unwrap_err();
    assert!(
        matches!(
            error,
            crate::sim::snapshot::SnapshotRestoreError::UnresolvedObjectReference {
                source_registry: "ObjectCustomSounds",
                source_id: 77,
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn random_waypoint_sound_can_select_the_last_extended_slot() {
    let mut sim = Simulation::with_seed(0);
    let ini = IniFile::from_str("[Waypoints]\n18277=17012\n");
    install_waypoints(
        &mut sim.session,
        &crate::map::waypoints::parse_waypoints(&ini),
    );
    let sound = crate::rules::sound_ini::SoundReference::Name("TestAmbient".into());
    assert!(trigger_play_sound_at_random_waypoint(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.super_weapons,
        Some(&sound),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut FrameEffects::default(),
    ));
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::VocAtCoord { coordinate, .. }]
            if (coordinate.x, coordinate.y, coordinate.z) == (3200, 4480, 0)
    ));
}
