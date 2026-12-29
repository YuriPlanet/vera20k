//! Presentation-facing simulation state: water wakes for Drive, Ship, Hover,
//! Walk and Jumpjet movers, art-model (SHP or voxel) selection at spawn,
//! move-sound start and its RNG draw, and voxel anims with their attached
//! particle systems.

use super::*;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::world::sim_object_admission::admit_death_debris;

/// Only Drive (`0x004B07CA`), Ship (`0x0069FE92`) and Hover (`0x00514A65`)
/// read `Rules->Wake` for a moving locomotor. A Jumpjet cruising over water is
/// moving now (`0x0054D0D0`) and leaves no wake.
#[test]
fn a_jumpjet_cruising_over_water_leaves_no_wake() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n0=JJV\n[AircraftTypes]\n[BuildingTypes]\n\
         [JJV]\nStrength=200\nArmor=light\nSpeed=14\nSpeedType=Hover\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n",
    ))
    .expect("Jumpjet rules");
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object("JJV", "Americans", 0, 0, 64, &rules)
        .expect("spawn Jumpjet");
    let mut terrain = water_terrain(2, 1);
    for cell in terrain.cells_mut_for_test() {
        cell.land_type = crate::rules::terrain_rules::LandType::Water.as_index();
    }
    sim.map.resolved_terrain = Some(terrain);
    let runtime = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|e| e.locomotor.as_mut())
        .and_then(|loco| loco.jumpjet_runtime_mut())
        .expect("Jumpjet runtime");
    *runtime = runtime
        .clone()
        .with_phase_for_test(
            crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE,
        )
        .with_moving_for_test(true);
    let speed = crate::sim::movement::SpeedRules::new(&rules, &sim.interner, &sim.houses);
    let jumpjet_active_tube = sim.substrate.entities.active_tube(id);
    let jumpjet = sim.substrate.entities.get(id).expect("Jumpjet");
    let jumpjet_facing = sim.substrate.entities.body_facing(id).expect("Jumpjet facing");
    let object = rules.object("JJV").expect("Jumpjet type");
    assert!(crate::sim::movement::motion_query::is_moving_now(
        jumpjet,
        jumpjet_facing,
        speed,
        10
    ));
    assert_eq!(
        super::wake_anchor_for(
            jumpjet,
            jumpjet_active_tube,
            jumpjet_facing,
            sim.substrate.entities.on_bridge(id),
            object,
            &rules,
            speed,
            false,
            sim.map.resolved_terrain.as_ref(),
            10
        ),
        None
    );
}

fn moving_drive_boat() -> (Simulation, RuleSet, u64) {
    moving_drive_boat_with("", "")
}

/// A Drive boat whose fixture can add `[AudioVisual]` wake switches and
/// `[BOAT]` wake keys. The stock wake stays first so a test can prove the
/// type's `Wake=` replaced it rather than the producer vanishing.
fn moving_drive_boat_with(
    audio_visual_lines: &str,
    boat_lines: &str,
) -> (Simulation, RuleSet, u64) {
    // A drive-family boat: the native wake gate is the drive locomotor's
    // `Is_Moving_Now` slot, so the fixture names the Drive locomotor.
    let ini = IniFile::from_str(&format!(
        "[General]
Wake=WAKE1

         [AudioVisual]
{audio_visual_lines}

         [InfantryTypes]

         [VehicleTypes]
0=BOAT

         [AircraftTypes]

         [BuildingTypes]

         [BOAT]
Strength=300
Armor=heavy
Speed=6
MovementZone=Water
SpeedType=Float
Naval=yes
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}
{boat_lines}
"
    ));
    // Stock artmd.ini [WAKE1]: ground layer, sorted under the hull.
    let art = IniFile::from_str(
        "[WAKE1]
Layer=ground
YSortAdjust=-288
Translucent=yes
Rate=120

[MYWAKE]
Layer=ground
YSortAdjust=-288
Translucent=yes
Rate=120
",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art)
        .expect("drive boat rules should parse");
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules.bind_anim_frame_count_for_test("WAKE1", 15);
    rules.bind_anim_frame_count_for_test("MYWAKE", 15);
    let mut sim = Simulation::new();
    let boat_id = sim
        .spawn_object("BOAT", "Americans", 0, 0, 64, &rules)
        .expect("spawn boat");
    assert!(sim.interner.get("WAKE1").is_none());
    // The native gate reads CellClass+0xEC == 2 (Water); the fixture's water
    // grid carries land type 4 for movement, so stamp the binary's mirror.
    let mut terrain = water_terrain(2, 1);
    for cell in terrain.cells_mut_for_test() {
        cell.land_type = crate::rules::terrain_rules::LandType::Water.as_index();
    }
    sim.map.resolved_terrain = Some(terrain);
    {
        let boat = sim
            .substrate
            .entities
            .get_mut(boat_id)
            .expect("boat entity");
        // The native gate is the locomotor's `Is_Moving_Now` slot: a live
        // destination/head-to coordinate and a positive owner speed. BOAT's
        // drive runtime is created lazily by the first movement step, so seed it.
        let ahead = crate::sim::components::DriveCoord {
            x: 256 + 128,
            y: 128,
            z: 0,
        };
        let drive = boat.locomotor.as_mut().unwrap();
        assert!(drive.ensure_installed_track_state());
        assert!(drive.store_track_destination(
            crate::sim::movement::track_process::TrackFamily::Drive,
            Some(ahead)
        ));
        assert!(drive.store_track_head(
            crate::sim::movement::track_process::TrackFamily::Drive,
            Some(ahead)
        ));
        boat.foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
    }

    (sim, rules, boat_id)
}

#[test]
fn a_drive_wake_default_produces_the_stock_anim() {
    let (mut sim, rules, _) = moving_drive_boat_with("", "");
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.session.set_binary_frame_for_test(10);
    sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 33);
    assert!(
        sim.anims()
            .any(|(_, anim)| sim.interner.resolve(anim.type_id()) == "WAKE1"),
        "the stock drive wake must still appear when no switch turns it off"
    );
}

#[test]
fn a_drive_wake_switch_off_omits_the_stock_wake() {
    let (mut sim, rules, _) = moving_drive_boat_with("DriveLocomotorMakesWake=no", "");
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.session.set_binary_frame_for_test(10);
    sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 33);
    assert!(
        sim.anims()
            .all(|(_, anim)| sim.interner.resolve(anim.type_id()) != "WAKE1"),
        "DriveLocomotorMakesWake=no must suppress the stock drive wake"
    );
}

#[test]
fn a_drive_type_makes_wake_override_replaces_the_stock_anim() {
    let (mut sim, rules, _) =
        moving_drive_boat_with("DriveLocomotorMakesWake=no", "MakesWake=yes\nWake=MYWAKE");
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.session.set_binary_frame_for_test(10);
    sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 33);
    assert!(
        sim.anims()
            .any(|(_, anim)| sim.interner.resolve(anim.type_id()) == "MYWAKE"),
        "MakesWake=yes must override the global switch and Wake= must replace the anim"
    );
    assert!(
        sim.anims()
            .all(|(_, anim)| sim.interner.resolve(anim.type_id()) != "WAKE1"),
        "the type Wake= must replace, not accompany, the stock wake"
    );
}

/// A recording's wake appears in its boat's own turn, so the object walk
/// still reaches it in the same frame. Elsewhere it waits for the next one, as
/// it does when units move in a pass of their own.
#[test]
fn a_recordings_wake_belongs_to_its_boats_turn() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    let clients = [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)];
    for (client, separate) in clients.into_iter().flat_map(|c| [(c, false), (c, true)]) {
        let (mut sim, mut rules, _) = moving_drive_boat();
        rules.set_recording_for_test(client.map(RecordingRules::new));
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        sim.separate_turn_streams(separate);
        sim.session.set_binary_frame_for_test(10);
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 33);
        let waiting: Vec<_> = sim
            .anims()
            .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "WAKE1")
            .map(|(_, anim)| anim.runtime().first_ai_guard)
            .collect();
        assert_eq!(
            waiting,
            [client.is_none() || separate],
            "{client:?}, {separate}"
        );
    }
}

#[test]
fn walk_wake_uses_the_global_switch_and_the_type_wake() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]
Wake=WAKE1

[AudioVisual]
WalkLocomotorMakesWake=yes

[InfantryTypes]
0=WALKER

[VehicleTypes]

[AircraftTypes]

[BuildingTypes]

[WALKER]
Strength=125
Speed=4
Image=GI
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
MovementZone=Infantry
Wake=MYWAKE
",
    ))
    .expect("walker rules");
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object("WALKER", "Americans", 0, 0, 64, &rules)
        .expect("spawn walker");
    let mut terrain = water_terrain(2, 1);
    for cell in terrain.cells_mut_for_test() {
        cell.land_type = crate::rules::terrain_rules::LandType::Water.as_index();
    }
    sim.map.resolved_terrain = Some(terrain);
    sim.substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .expect("walk locomotor")
        .set_step_head_for_test(Some(crate::sim::components::DriveCoord::cell(1, 0, 0)));
    sim.substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .expect("walk locomotor")
        .begin_walk_motion();
    let speed = crate::sim::movement::SpeedRules::new(&rules, &sim.interner, &sim.houses);
    let object = rules.object("WALKER").expect("walker type");
    let walker_active_tube = sim.substrate.entities.active_tube(id);
    let walker = sim.substrate.entities.get(id).expect("walker entity");
    let walker_facing = sim.substrate.entities.body_facing(id).expect("walker facing");
    let (_, name) = super::wake_anchor_for(
        walker,
        walker_active_tube,
        walker_facing,
        sim.substrate.entities.on_bridge(id),
        object,
        &rules,
        speed,
        false,
        sim.map.resolved_terrain.as_ref(),
        10,
    )
    .expect("WalkLocomotorMakesWake=yes should admit the wake");
    assert_eq!(name, "MYWAKE");
}

#[test]
fn a_drive_tube_turn_omits_the_wake_even_when_it_finishes_on_water() {
    use crate::map::tube_facts::{TubeFact, TubeId};
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;

    let (mut sim, rules, id) = moving_drive_boat();
    let cells = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cells()
        .iter()
        .cloned()
        .collect();
    let tube = TubeFact::explicit((0, 0), (1, 0), 2, vec![2]);
    sim.map.resolved_terrain = Some(ResolvedTerrainGrid::from_cells_with_tubes(
        2,
        1,
        cells,
        vec![tube],
    ));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.remove_entity_occupancy(id);
    {
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        actor.position.put_location(DriveCoord::cell(1, 0, 0));
    }
    sim.substrate
        .entities
        .set_low_bridge_tube_state(
            id,
            Some(LowBridgeTubeMovementState::for_test(
                TubeId(0),
                1,
                DriveCoord::cell(1, 0, 0),
            )),
        );
    sim.session.set_binary_frame_for_test(10);
    sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 33);
    assert!(
        sim.entities().active_tube(id).is_none(),
        "the unit completed its exit"
    );
    assert!(
        sim.anims()
            .all(|(_, a)| sim.interner.resolve(a.type_id()) != "WAKE1"),
        "the Unit tube turn replaced Drive Process on a wake frame"
    );
}

fn move_sound_test_rules(configured: bool) -> RuleSet {
    let move_sound = if configured {
        "MoveSound=TestMove\n"
    } else {
        ""
    };
    RuleSet::from_ini_with_sounds_for_test(
        &IniFile::from_str(&format!(
            "[InfantryTypes]\n\
             [VehicleTypes]\n0=TESTUNIT\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [TESTUNIT]\nStrength=100\nArmor=light\nSpeed=6\n{move_sound}"
        )),
        &["TestMove"],
    )
    .expect("MoveSound rules")
}

fn move_sound_test_sim() -> Simulation {
    let mut sim = Simulation::with_seed(0x1020_3040);
    let mut entity = GameEntity::test_default(1, "TESTUNIT", "Americans", 4, 4);
    entity.set_type_ref_for_test(sim.interner.intern("TESTUNIT"));
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    sim.substrate.entities.insert(entity);
    sim
}

fn trigger_move_sound_tail(sim: &mut Simulation, rules: &RuleSet) {
    let before = sim
        .substrate
        .entities
        .body_frame_counter(1)
        .expect("test Foot exists")
        .get();
    sim.substrate
        .entities
        .body_frame_counter_mut_for_test(1)
        .expect("test Foot exists")
        .set_for_test(before.wrapping_add(1));
    Simulation::tick_after_motion(
        &sim.interner,
        &sim.session,
        &mut sim.main_rng,
        &mut sim.substrate,
        &mut sim.sound_events,
        &sim.houses,
        1,
        before,
        false,
        None,
        rules,
    );
}

#[test]
fn move_sound_start_consumes_exactly_one_main_draw() {
    let configured_rules = move_sound_test_rules(true);
    let mut sim = move_sound_test_sim();
    let scenario_before = sim.scenario_rng.state();
    let mapgen_before = sim.mapgen_rng.state();
    let mut expected_main = sim.main_rng.clone();

    // Retail calls Random::Next even before modulo-by-one. Full native
    // vector, timer and paid-visit controls live in foot_move_sound.json.
    expected_main.next_u32();
    trigger_move_sound_tail(&mut sim, &configured_rules);
    assert_eq!(sim.main_rng.state(), expected_main.state());
    assert_eq!(sim.scenario_rng.state(), scenario_before);
    assert_eq!(sim.mapgen_rng.state(), mapgen_before);
    assert!(sim.substrate.entities.move_sound(1).unwrap().is_active());
    assert_eq!(sim.substrate.entities.move_sound(1).unwrap().countdown(), 3);
    assert!(matches!(
        sim.sound_events.last(),
        Some(SimSoundEvent::AnimationStarted { anim_id: 1, .. })
    ));

    // Qualifying again while the handle is active only reloads the grace
    // counter; it does not choose another sample.
    trigger_move_sound_tail(&mut sim, &configured_rules);
    assert_eq!(sim.main_rng.state(), expected_main.state());

    // A fresh start after stop chooses again and therefore draws once again.
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.set_falling_down_for_test(true);
    let before = sim.substrate.entities.body_frame_counter(1).unwrap().get();
    Simulation::tick_after_motion(
        &sim.interner,
        &sim.session,
        &mut sim.main_rng,
        &mut sim.substrate,
        &mut sim.sound_events,
        &sim.houses,
        1,
        before,
        false,
        None,
        &configured_rules,
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_falling_down_for_test(false);
    expected_main.next_u32();
    trigger_move_sound_tail(&mut sim, &configured_rules);
    assert_eq!(sim.main_rng.state(), expected_main.state());
    assert_eq!(sim.scenario_rng.state(), scenario_before);
    assert_eq!(sim.mapgen_rng.state(), mapgen_before);

    // No configured MoveSound never enters the native vector-pick branch.
    let no_sound_rules = move_sound_test_rules(false);
    let mut silent = move_sound_test_sim();
    let silent_scenario = silent.scenario_rng.state();
    let silent_main = silent.main_rng.state();
    let silent_mapgen = silent.mapgen_rng.state();
    trigger_move_sound_tail(&mut silent, &no_sound_rules);
    assert_eq!(silent.scenario_rng.state(), silent_scenario);
    assert_eq!(silent.main_rng.state(), silent_main);
    assert_eq!(silent.mapgen_rng.state(), silent_mapgen);
    assert!(!silent.substrate.entities.move_sound(1).unwrap().is_active());
}

/// VoxelAnim ctor `0x00749864..0x007498BD` builds the type's AttachedSystem
/// at the input location, owned by the anim; Smoke `0x0062ED49..0x0062EDB5`
/// then follows that non-Building Object owner plus the constructor's offset.
#[test]
fn voxel_anim_builds_its_attached_system_and_smoke_follows_the_anim() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Particles]\n0=Smk\n[ParticleSystems]\n0=Sys\n[Smk]\nBehavesLike=Smoke\nMaxEC=10\n\
         [Sys]\nBehavesLike=Smoke\nHoldsWhat=Smk\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(17);
    let mut kind = crate::rules::voxel_anim_type::VoxelAnimType::with_defaults("DEBRIS");
    kind.attached_system = Some("Sys".to_owned());
    let origin = IVec3::new(1280, 2560, 0);
    emit_debris_voxel(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &sim.map.resolved_terrain,
        &mut sim.alpha_shapes,
        crate::rules::voxel_anim_type::VoxelAnimTypeId(0),
        &kind,
        None,
        origin,
        true,
        &mut Vec::new(),
        &rules,
    )
    .unwrap();
    let id = sim.voxel_anims().ids()[0];
    let system = sim.voxel_anims().get(id).unwrap().attached_system();
    let system = system.expect("the constructor's tail builds AttachedSystem");
    let sys = sim.particle_systems().get(system).unwrap();
    assert_eq!(sys.owner_entity(), Some(id));
    assert_eq!(sys.coords(), origin);
    let offset = sys.offset();

    let moved = origin + IVec3::new(512, -256, 300);
    sim.substrate
        .voxel_anims
        .get_mut(id)
        .unwrap()
        .set_location_for_test(moved);
    crate::sim::particles::system_ai::tick_particle_system(
        &mut sim,
        &rules,
        system,
        crate::sim::world::UninitContext::new(&rules),
    );
    assert_eq!(
        sim.particle_systems().get(system).unwrap().coords(),
        moved + offset
    );
}

/// A live DEBRIS VoxelAnim whose type names a Smoke `AttachedSystem=`, built
/// through the constructor: the world, its rules, the anim and its system.
fn voxel_anim_with_attached_smoke() -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Particles]\n0=Smk\n[ParticleSystems]\n0=Sys\n[VoxelAnims]\n0=DEBRIS\n\
         [Smk]\nBehavesLike=Smoke\nMaxEC=10\n[Sys]\nBehavesLike=Smoke\nHoldsWhat=Smk\n\
         [DEBRIS]\nAttachedSystem=Sys\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(17);
    let kind = rules.voxel_anim_type_id_by_name("DEBRIS").unwrap();
    emit_debris_voxel(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &sim.map.resolved_terrain,
        &mut sim.alpha_shapes,
        kind,
        rules.voxel_anim_type(kind),
        None,
        IVec3::new(1280, 2560, 0),
        true,
        &mut Vec::new(),
        &rules,
    )
    .unwrap();
    let id = sim.voxel_anims().ids()[0];
    let system = sim
        .voxel_anims()
        .get(id)
        .unwrap()
        .attached_system()
        .unwrap();
    (sim, rules, id, system)
}

/// The anim's expiry (`0x00749A11`) takes the generic arm of
/// `DispatchPointerExpiredCleanup @ 0x007258D0` (`0x00725925`), so its
/// system's PointerExpired (`0x0062FE90`) drops the owner and stops spawning.
#[test]
fn a_dying_voxel_anim_ends_its_attached_system() {
    let (mut sim, rules, id, system) = voxel_anim_with_attached_smoke();
    sim.uninit_with_rules(id, &rules);
    let sys = sim.particle_systems().get(system).unwrap();
    assert_eq!(sys.owner_entity(), None);
    assert!(sys.done_spawning());
}

/// A save holding a live anim's AttachedSystem loads: the system's owner is
/// in the VoxelAnim store, which Smoke's owner lookup resolves.
#[test]
fn a_voxel_anims_attached_system_survives_a_save() {
    let (sim, _rules, id, system) = voxel_anim_with_attached_smoke();
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&sim, 17, 23, "attached system", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load_validated(&bytes, 17, 23, "")
        .expect("the anim owner resolves")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("restore the anim and its system");
    assert_eq!(
        restored
            .particle_systems()
            .get(system)
            .unwrap()
            .owner_entity(),
        Some(id)
    );
}

/// Callback-disabled damage fixtures may deliver after another constructor;
/// they retain the original constructor IDs and spend no second RNG/ID draws.
#[test]
fn deferred_voxel_delivery_keeps_constructor_identity_without_spending_again() {
    let mut sim = Simulation::with_seed(17);
    let kind = crate::rules::voxel_anim_type::VoxelAnimType::with_defaults("DEBRIS");
    let type_id = crate::rules::voxel_anim_type::VoxelAnimTypeId(0);
    let mut packets = Vec::new();
    emit_debris_voxel(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &sim.map.resolved_terrain,
        &mut sim.alpha_shapes,
        type_id,
        &kind,
        None,
        glam::IVec3::ZERO,
        false,
        &mut packets,
        &RuleSet::empty_for_test(),
    )
    .unwrap();
    assert_eq!(packets.len(), 1);
    let id = packets[0].object.stable_id();
    let native_id = packets[0].object.native_unique_id();
    assert_eq!(
        native_identity_cursor(sim.native_unique_ids.as_ref()),
        Some(native_id as u32)
    );
    assert!(sim.voxel_anims().is_empty());
    assert!(sim.live_object_order_snapshot().is_empty());
    let adjacent = next_native_runtime_id(&mut sim.native_unique_ids);
    assert_ne!(adjacent, native_id);
    let cursor = native_identity_cursor(sim.native_unique_ids.as_ref());
    let rng = sim.scenario_rng.logical_state();
    let stable_cursor = sim.next_stable_object_id();
    admit_death_debris(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &sim.map.resolved_terrain,
        &mut sim.alpha_shapes,
        packets,
        &RuleSet::empty_for_test(),
    );
    assert_eq!(
        sim.voxel_anims().get(id).unwrap().native_unique_id(),
        native_id
    );
    assert_eq!(
        native_identity_cursor(sim.native_unique_ids.as_ref()),
        cursor
    );
    assert_eq!(sim.scenario_rng.logical_state(), rng);
    assert_eq!(sim.next_stable_object_id(), stable_cursor);
    assert_eq!(sim.live_object_order_snapshot(), [id]);
    sim.object_stores_for_test().debug_assert_membership();
}
