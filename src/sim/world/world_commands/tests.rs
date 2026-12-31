use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;

use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::world::command_schedule::issue_local_command;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::command_schedule::take_frame_commands_for_test;
use crate::sim::world::network_commands::network_command_queues;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::planning::has_planning_path_for_test;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::planning::start_empty_planning_path_for_test;
use crate::sim::world::world_commands::admission::network_command_actor_foreign;
use crate::sim::world::world_commands::records::encode_scatter_record;
use crate::sim::world::world_commands::selection::object_is_selectable;

pub(super) fn amcv_move_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n\
         0=AMCV\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [AMCV]\n\
         Strength=1000\n\
         Speed=4\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         MovementZone=Normal\n\
         Crusher=yes\n\
         DeploysInto=GACNST\n",
    );
    RuleSet::from_ini(&ini).expect("amcv rules")
}

pub(super) fn spawn_rule_backed_unit(
    entities: &mut EntityStore,
    interner: &mut StringInterner,
    binary_frame: u32,
    sid: u64,
    type_id: &str,
    rules: &RuleSet,
) {
    let owner = interner.intern("Americans");
    let type_ref = interner.intern(type_id);
    let obj = rules.object(type_id).expect("object type");
    let health = obj.strength;
    let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
        sid,
        20,
        20,
        0,
        0,
        owner,
        Health::new(health),
        type_ref,
        EntityCategory::Unit,
        0,
        obj.sight.max(0) as u16,
        true,
    );
    entity.locomotor = Some(LocomotorState::from_object_type(obj, binary_frame));
    // A directly-inserted GameEntity keeps the constructed `in_limbo`
    // byte; production spawns clear it through Reveal. Order admission
    // reads that byte, so the fixture must model a revealed object.
    let id = entity.stable_id();
    entities.insert_pair((entity, hot));
    entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    let facts = entities.mover_facts_mut_for_test(id).unwrap();
    facts.set_regular_crusher_for_test(obj.crusher);
    facts.set_drive_accelerates_for_test(obj.accelerates);
    facts.set_omni_crusher_for_test(obj.omni_crusher);
}

/// VERA improvement (`[General] UnselectableSpawnedAircraft=`, default true)
/// and NPExt item 15: ext173 (`0x5F6C5C -> 0xC2D1DB`, `WhatAmI==2`,
/// `[type+0xD54]`) refuses a `Spawned=yes` Aircraft. Stock's
/// `ObjectClass::CanBeSelected` (0x005F6C30) reads only `Selectable=`.
#[test]
fn npatch_hides_a_spawned_aircraft_from_selection() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=HORNET\n1=NORMAL\n\
         [HORNET]\nStrength=100\nSelectable=yes\nSpawned=yes\n\
         [NORMAL]\nStrength=100\nSelectable=yes\nSpawned=no\n",
    ))
    .expect("aircraft rules");
    let mut sim = Simulation::new();
    let hornet = sim.interner.intern("HORNET");
    let normal = sim.interner.intern("NORMAL");
    let mut spawned = GameEntity::test_default(101, "HORNET", "Test", 20, 5);
    spawned.set_type_ref_for_test(hornet);
    spawned.set_category_for_test(EntityCategory::Aircraft);
    sim.substrate.entities.insert(spawned);
    sim.substrate
        .entities
        .status_mut_for_test(101)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    let mut ordinary = GameEntity::test_default(102, "NORMAL", "Test", 20, 5);
    ordinary.set_type_ref_for_test(normal);
    ordinary.set_category_for_test(EntityCategory::Aircraft);
    sim.substrate.entities.insert(ordinary);
    sim.substrate
        .entities
        .status_mut_for_test(102)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    let mut spawned_vehicle = GameEntity::test_default(103, "HORNET", "Test", 20, 5);
    spawned_vehicle.set_type_ref_for_test(hornet);
    spawned_vehicle.set_category_for_test(EntityCategory::Unit);
    sim.substrate.entities.insert(spawned_vehicle);
    sim.substrate
        .entities
        .status_mut_for_test(103)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);

    let selectable = |rules: &RuleSet, stable_id| {
        object_is_selectable(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            stable_id,
            rules,
        )
    };
    assert!(
        !selectable(&rules, 101),
        "default UnselectableSpawnedAircraft hides the spawned aircraft"
    );
    assert!(
        selectable(&rules, 102),
        "an ordinary aircraft stays selectable"
    );
    assert!(selectable(&rules, 103), "only Aircraft are gated");

    let stock = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nUnselectableSpawnedAircraft=no\n\
         [AircraftTypes]\n0=HORNET\n1=NORMAL\n\
         [HORNET]\nStrength=100\nSelectable=yes\nSpawned=yes\n\
         [NORMAL]\nStrength=100\nSelectable=yes\nSpawned=no\n",
    ))
    .expect("stock rules");
    assert!(
        selectable(&stock, 101),
        "UnselectableSpawnedAircraft=no keeps Spawned=yes selectable"
    );
    assert!(selectable(&stock, 102));
    assert!(selectable(&stock, 103));

    let mut npatch = stock;
    npatch.set_npatch_fixes_for_test(true);
    assert!(
        !selectable(&npatch, 101),
        "NPExt still hides the spawned aircraft when UnselectableSpawnedAircraft=no"
    );
    assert!(
        selectable(&npatch, 102),
        "an ordinary aircraft stays selectable"
    );
    assert!(selectable(&npatch, 103), "only Aircraft are gated");
}

#[test]
fn lockstep_subject_gate_refuses_an_unrecognized_native_opcode() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let mut sim = Simulation::new();
    sim.session.set_game_mode(ScenarioGameMode::Lan);
    let rules = RuleSet::empty_for_test();
    let command = Command::SynchronizedRecord {
        record: CommandRecord::encode(0xff, 0, 0, &[]).unwrap(),
    };
    assert!(network_command_actor_foreign(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.entities,
        &sim.bombs,
        &sim.interner,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        "Americans".into(),
        None,
        &command,
        rules,
        None,
        false
    ));
}

/// Event IDLE admits its actor on `+0x90` and `+0x81` alone
/// (`0x004C74E8..0x004C74FE`), with no strength test: a live miner at 0
/// strength still stops and goes on Guard. VERA's dying mark, native's
/// UnInit, refuses it.
#[test]
fn stop_admits_a_live_actor_at_zero_strength() {
    use crate::sim::mission::MissionType;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HARV\n[HARV]\nStrength=600\nSpeed=4\nHarvester=yes\n\
         MovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .expect("HARV rules");
    let mut sim = Simulation::new();
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(
        32,
        32,
        crate::map::resolved_terrain::test_flat_cell,
    ));
    spawn_rule_backed_unit(
        &mut sim.substrate.entities,
        &mut sim.interner,
        sim.session.binary_frame(),
        42,
        "HARV",
        &rules,
    );
    sim.substrate.install_miner_record(
        42,
        crate::sim::miner::Miner::new(
            crate::sim::miner::MinerKind::War,
            &crate::sim::miner::MinerConfig::default(),
            40,
        ),
    );
    *sim.substrate.entities.health_mut_for_test(42).unwrap() = crate::sim::combat::Health::new(0);
    sim.substrate
        .mission_assign_exact(42, MissionId::from_known(MissionType::Harvest), 0)
        .expect("miner");
    assert!(sim.apply_command("Americans", &Command::Stop { entity_id: 42 }, Some(&rules)));
    let mission = sim.substrate.entities.mission(42).unwrap().current();
    assert_eq!(mission, MissionId::from_known(MissionType::Guard));

    sim.substrate
        .entities
        .status_mut_for_test(42)
        .unwrap()
        .death_mut_for_test()
        .set_dying_for_test(true);
    sim.substrate
        .mission_assign_exact(42, MissionId::from_known(MissionType::Harvest), 0)
        .expect("miner");
    assert!(!sim.apply_command("Americans", &Command::Stop { entity_id: 42 }, Some(&rules)));
    let mission = sim.substrate.entities.mission(42).unwrap().current();
    assert_eq!(mission, MissionId::from_known(MissionType::Harvest));
}

/// DETONATE `0x004C7823` clears its carrier's planning tokens
/// (`0x004C7831`) before it looks for a bomb. Online, a carrier with no
/// bomb answers to its owner: another House's DETONATE leaves its plan,
/// the owner's own still clears it.
#[test]
fn network_detonate_on_a_bombless_carrier_answers_to_its_owner() {
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;
    let rules = amcv_move_rules();
    let mut sim = Simulation::new();
    for (index, name) in [(0, "Americans"), (1, "British")] {
        let owner = sim.intern(name);
        sim.houses
            .register(HouseState::new(owner, index, None, true, 0, 10));
    }
    sim.session.set_game_mode(ScenarioGameMode::Wol);
    spawn_rule_backed_unit(
        &mut sim.substrate.entities,
        &mut sim.interner,
        sim.session.binary_frame(),
        42,
        "AMCV",
        &rules,
    );
    start_empty_planning_path_for_test(&mut sim.planning, 42);
    let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).unwrap();
    crate::sim::command::DetonateRecord {
        house_id: 1,
        frame: 0,
        entity_id: 42,
    }
    .write_into(&mut record);
    let detonate = Command::SynchronizedRecord { record };

    assert!(!sim.apply_command("British", &detonate, Some(&rules)));
    assert!(has_planning_path_for_test(&sim.planning, 42));
    assert!(!sim.apply_command("Americans", &detonate, Some(&rules)));
    assert!(!has_planning_path_for_test(&sim.planning, 42));
}

#[test]
fn accepted_archive_keeps_its_tokens_after_capture_and_resolves_missing_target_to_null() {
    use crate::sim::house_state::HouseState;
    let rules = amcv_move_rules();
    let mut sim = Simulation::new();
    let old_owner = sim.intern("Americans");
    let new_owner = sim.intern("British");
    for owner in [old_owner, new_owner] {
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
    }
    spawn_rule_backed_unit(
        &mut sim.substrate.entities,
        &mut sim.interner,
        sim.session.binary_frame(),
        42,
        "AMCV",
        &rules,
    );
    spawn_rule_backed_unit(
        &mut sim.substrate.entities,
        &mut sim.interner,
        sim.session.binary_frame(),
        43,
        "AMCV",
        &rules,
    );
    sim.substrate
        .entities
        .get_mut(42)
        .unwrap()
        .set_archive_target(Some(combat::TargetKind::Cell(5, 6)));
    assert!(issue_local_command(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        sim.replaying_recorded_commands,
        CommandEnvelope::new(
            old_owner,
            0,
            Command::ArchiveObject {
                entity_id: 42,
                target_id: 43,
            }
        )
    ));
    let record = network_command_queues(
        &sim.substrate.entities,
        &mut sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        sim.replaying_recorded_commands,
    )
    .local_records()
    .unwrap()[0]
        .clone();
    assert_eq!(
        ArchiveRecord::decode(&record).unwrap().target,
        MegaMissionTarget::Object { id: 43 }
    );
    sim.change_owner_with_rules(42, new_owner, &rules, None, &mut FrameEffects::default());
    sim.substrate.entities.remove(43);
    let queued = take_frame_commands_for_test(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        sim.replaying_recorded_commands,
    );
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].owner, old_owner);
    assert!(sim.apply_command("Americans", &queued[0].payload, Some(&rules)));
    assert_eq!(
        sim.substrate.entities.get(42).unwrap().archive_target(),
        None
    );

    // Native6E6F0F resolves an unknown kind to NULL too. It must still
    // execute the archive setter, rather than silently dropping the event.
    sim.substrate
        .entities
        .get_mut(42)
        .unwrap()
        .set_archive_target(Some(combat::TargetKind::Cell(7, 8)));
    let mut null = record;
    null.payload_mut()[9] = 0xff;
    let command =
        decode_native_command_record(&sim.substrate.entities, &sim.session, &sim.houses, &null, 0)
            .unwrap();
    assert!(sim.apply_command("Americans", &command.payload, Some(&rules)));
    assert_eq!(
        sim.substrate.entities.get(42).unwrap().archive_target(),
        None
    );
}

#[test]
fn idle_record_preserves_unresolved_token_and_decodes_at_execution() {
    use crate::sim::house_state::HouseState;

    let rules = amcv_move_rules();
    let mut sim = Simulation::new();
    sim.interner.intern("Interner gap");
    let actor_owner = sim.interner.intern("Americans");
    let issuer = sim.interner.intern("British");
    sim.houses
        .register(HouseState::new(actor_owner, 0, None, true, 0, 10));
    sim.houses
        .register(HouseState::new(issuer, 1, None, true, 0, 10));
    sim.session.set_binary_frame_for_test(u32::MAX - 3);

    // Encoding must not resolve a stale identifier. The native token is
    // retained until4C74CE, independently of the issuer's House.
    let record = encode_stop_record(&sim.session, &sim.houses, issuer, 42).unwrap();
    assert_eq!(record.house_id(), 1);
    assert_eq!(record.frame_stamp(), -4);
    assert_eq!(StopRecord::decode(&record).unwrap().entity_id, 42);
    assert!(
        decode_native_command_record(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &record,
            123
        )
        .is_none()
    );
    assert!(
        encode_scatter_record(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            issuer,
            42
        )
        .is_none()
    );

    spawn_rule_backed_unit(
        &mut sim.substrate.entities,
        &mut sim.interner,
        sim.session.binary_frame(),
        42,
        "AMCV",
        &rules,
    );
    let actor = sim.substrate.entities.get_mut(42).unwrap();
    actor.navigation.set_nav_list_for_test(
        vec![crate::sim::components::NavTargetRef::cell(12, 13)],
        false,
    );
    let command = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        123,
    )
    .unwrap();
    assert_eq!(command.owner, issuer);
    assert_eq!(command.execute_tick, 123);
    assert_eq!(command.payload, Command::Stop { entity_id: 42 });
    assert!(sim.apply_command("British", &command.payload, Some(&rules)));
    assert!(
        sim.substrate
            .entities
            .get(42)
            .unwrap()
            .navigation
            .nav_list()
            .is_empty()
    );
}

#[test]
fn idle_record_rejects_unmapped_issuer_and_out_of_range_identifier() {
    use crate::sim::house_state::HouseState;

    let mut sim = Simulation::new();
    let issuer = sim.interner.intern("British");
    assert!(encode_stop_record(&sim.session, &sim.houses, issuer, 1).is_none());
    sim.houses
        .register(HouseState::new(issuer, 0, None, true, 0, 10));
    assert!(encode_stop_record(&sim.session, &sim.houses, issuer, i32::MAX as u64).is_some());
    assert!(encode_stop_record(&sim.session, &sim.houses, issuer, i32::MAX as u64 + 1).is_none());
}

/// ARCHIVE (`0x004C6DAA`, event 0x1E) natively stores an archive on an
/// object already Selling, so a Construction Yard sold and then undeployed
/// goes both ways. VERA's Fix Original Gameplay Bugs refuses it as Ares's
/// `Networking_RespondToEvent_Selling` (hook `0x4C6DDB`) does; off, the
/// archive is stored as natively.
#[test]
fn fix_original_bugs_refuses_an_archive_to_an_object_being_sold() {
    use crate::sim::house_state::HouseState;
    use crate::sim::mission::MissionType;
    for (fix, stored) in [(false, true), (true, false)] {
        let ini = IniFile::from_str(&format!(
            "[General]\nFixOriginalBugs={}\n[VehicleTypes]\n0=AMCV\n\
             [AMCV]\nStrength=1000\nSpeed=4\n",
            if fix { "yes" } else { "no" }
        ));
        let rules = RuleSet::from_ini(&ini).expect("amcv rules");
        assert_eq!(rules.refuses_selling_archive(), fix);
        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        for sid in [42, 43] {
            spawn_rule_backed_unit(
                &mut sim.substrate.entities,
                &mut sim.interner,
                sim.session.binary_frame(),
                sid,
                "AMCV",
                &rules,
            );
        }
        sim.substrate
            .entities
            .mission_mut_for_test(42)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Selling), 0);
        sim.apply_command(
            "Americans",
            &Command::ArchiveObject {
                entity_id: 42,
                target_id: 43,
            },
            Some(&rules),
        );
        assert_eq!(
            sim.substrate.entities.get(42).unwrap().archive_target(),
            stored.then_some(combat::TargetKind::Entity(43)),
            "fix={fix}"
        );
    }
}

/// Phobos's Stop exception (hook `0x4C75DA`) as [`aircraft_holds_its_pad`]
/// reads it: an Aircraft that is not spawned, on Sleep, Guard or Enter (so
/// also one still coming down onto its pad), whose dock is its first radio
/// contact. A dock it is no longer linked to, another first contact or any
/// other mission lets Stop's BREAK through.
#[test]
fn aircraft_holds_its_pad_on_sleep_guard_or_enter_linked_to_its_dock() {
    use crate::sim::house_state::HouseState;
    use crate::sim::mission::MissionType;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=ORCA\n[BuildingTypes]\n0=GAAIRC\n\
         [ORCA]\nStrength=150\nAmmo=1\nLandable=yes\nAirportBound=yes\nDock=GAAIRC\n\
         Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
         [GAAIRC]\nStrength=1000\nFoundation=2x2\nHelipad=yes\nUnitReload=yes\n",
    ))
    .expect("rules");
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    let pad = sim
        .spawn_object_at_height("GAAIRC", "Americans", 10, 10, 0, 0, &rules)
        .expect("pad");
    let orca = sim
        .spawn_object_at_height("ORCA", "Americans", 24, 12, 0, 0, &rules)
        .expect("aircraft");
    let holds =
        |sim: &mut Simulation, mission: MissionType, contact: Option<u64>, spawned: bool| {
            let entity = sim.substrate.entities.get_mut(orca).unwrap();
            let note = entity.note_names();
            entity.ammo_mut().unwrap().set_dock(Some(pad), note);
            entity.seldom.radio_contacts.clear_all();
            if let Some(contact) = contact {
                entity.seldom.radio_contacts.set_slot(0, contact);
            }
            sim.substrate
                .entities
                .set_spawn_owner_for_test(orca, spawned.then_some(pad));
            sim.substrate
                .entities
                .mission_mut_for_test(orca)
                .unwrap()
                .set_current_for_test(MissionId::from_known(mission), 0);
            let spawn_owner = sim.substrate.entities.spawn_owner_id(orca).owner();
            let (entity, hot) = sim.substrate.entities.get_with_hot(orca).unwrap();
            aircraft_holds_its_pad(entity, hot.mission(), spawn_owner)
        };
    for mission in [MissionType::Sleep, MissionType::Guard, MissionType::Enter] {
        assert!(holds(&mut sim, mission, Some(pad), false), "{mission:?}");
    }
    assert!(!holds(&mut sim, MissionType::Move, Some(pad), false));
    assert!(!holds(&mut sim, MissionType::Enter, None, false));
    assert!(!holds(&mut sim, MissionType::Enter, Some(u64::MAX), false));
    assert!(!holds(&mut sim, MissionType::Enter, Some(pad), true));
    let spawn_owner = sim.substrate.entities.spawn_owner_id(pad).owner();
    let (building, hot) = sim.substrate.entities.get_with_hot(pad).unwrap();
    assert!(!aircraft_holds_its_pad(building, hot.mission(), spawn_owner));
}

#[test]
fn stop_requires_a_linked_transport_in_the_entering_units_cell() {
    use crate::sim::house_state::HouseState;
    use crate::sim::mission::MissionType;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=FV\n[InfantryTypes]\n0=E1\n\
         [FV]\nStrength=150\nPassengers=1\n[E1]\nStrength=125\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    let fv = sim
        .spawn_object("FV", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let gi = sim
        .spawn_object("E1", "Americans", 11, 10, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .mission_mut_for_test(gi)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Enter), 0);
    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .seldom
        .radio_contacts
        .set_slot(0, fv);
    assert!(
        !sim.boarding_in_transport_cell(gi, &rules),
        "Stop still works on approach"
    );
    let position = sim.substrate.entities.get(fv).unwrap().position;
    sim.substrate.entities.get_mut(gi).unwrap().position = position;
    assert!(sim.boarding_in_transport_cell(gi, &rules));
    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .seldom
        .radio_contacts
        .clear_all();
    assert!(!sim.boarding_in_transport_cell(gi, &rules));
}
