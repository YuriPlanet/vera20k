//! Death-phase boundary tests: logical UnInit leaves the dead row in its
//! store until the frame-tail pending-delete drain physically removes it.

use super::*;

#[test]
fn uninit_keeps_logically_dead_entity_until_pending_delete_drain() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
    assert!(sim.in_logic_vector(1));
    let target = TargetKind::Entity(1);
    assert!(crate::sim::combat::target_present(
        Some(target),
        &sim.substrate.entities,
        &sim.terrain_objects
    ));

    sim.lifecycle_test_events.clear();
    sim.uninit(1);

    // Phase 1, logical death: the row stays resolvable for destructor
    // callbacks, but no live-object pass treats it as a live subject.
    let (_, status) = sim
        .substrate
        .entities
        .get_with_status(1)
        .expect("logically dead row remains until the pending-delete drain");
    assert!(!status.is_object_alive());
    assert!(status.is_dying());
    assert!(!status.is_active());
    assert!(!status.is_live_on_map(true));
    assert!(!status.reachable_in_cell_list(true));
    assert!(!sim.substrate.entities.is_ai_alive(1));
    assert!(!sim.substrate.entities.mission_handler_due(1, 0));
    assert!(!sim.in_logic_vector(1));
    assert!(sim.object_is_pending_delete(1));
    assert!(!crate::sim::combat::target_present(
        Some(target),
        &sim.substrate.entities,
        &sim.terrain_objects
    ));

    let events = &sim.lifecycle_test_events;
    let removal = events
        .iter()
        .position(|event| {
            matches!(
                *event,
                LifecycleTestEvent::UninitRemovalNotifyBoundary {
                    stable_id: 1,
                    object_alive: true,
                    cell_marked: true,
                    resolvable: true,
                }
            )
        })
        .expect("UnInit pre-hook runs before logical death");
    let alive_cleared = events
        .iter()
        .position(|event| *event == LifecycleTestEvent::UninitAliveCleared { stable_id: 1 })
        .expect("logical death clears Alive");
    let queued = events
        .iter()
        .position(|event| *event == LifecycleTestEvent::PendingDeleteQueued { stable_id: 1 })
        .expect("logical death queues pending delete");
    assert!(removal < alive_cleared);
    assert!(alive_cleared < queued);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, LifecycleTestEvent::DeferredDeleteSelected { .. }))
    );

    // Phase 2, physical removal: the single drain finalizes the dead row once.
    sim.process_pending_delete();
    assert!(sim.substrate.entities.get(1).is_none());
    assert!(!sim.object_is_pending_delete(1));
    let events = &sim.lifecycle_test_events;
    let selected = events
        .iter()
        .position(|event| {
            matches!(
                event,
                LifecycleTestEvent::DeferredDeleteSelected {
                    ticket: DeferredDeleteTicket::Object(1)
                }
            )
        })
        .expect("drain selects the queued death");
    let finalized = events
        .iter()
        .position(|event| *event == LifecycleTestEvent::FinalizedCommon { stable_id: 1 })
        .expect("destructor finalizes the removed object");
    assert!(queued < selected);
    assert!(selected < finalized);
}

fn damage_rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini_with_sounds_for_test(
        &crate::rules::ini_parser::IniFile::from_str(
            "[AudioVisual]\n\
             BombAttachSound=CrazyIvanAttack\n\
             BombTickingSound=CrazyIvanBombTick\n\
             [CombatDamage]\n\
             IvanWarhead=Super\n\
             C4Warhead=Super\n\
             [VehicleTypes]\n\
             0=LTNK\n\
             [LTNK]\n\
             Strength=300\n\
             Speed=4\n\
             ROT=5\n\
             [Warheads]\n\
             0=Super\n\
             [Super]\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ),
        &["CrazyIvanAttack", "CrazyIvanBombTick"],
    )
    .expect("minimal damage rules")
}

fn register_americans(sim: &mut Simulation) -> crate::sim::intern::InternedId {
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    owner
}

/// Native evidence: `ObjectClass::UnInit @ 0x005F65F0` clears ObjectClass
/// Alive before the frame-tail drain deletes the row. Queued readers must
/// use the live query and reject it, while the raw resolver stays for
/// destructor/array semantics.
#[test]
fn same_frame_uninit_row_is_not_live_and_refuses_damage() {
    let rules = damage_rules();
    let mut sim = Simulation::with_seed(1);
    register_americans(&mut sim);
    let _grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let live = sim
        .spawn_object_at_height("LTNK", "Americans", 2, 2, 0, 0, &rules)
        .expect("live unit spawns");
    let dead = sim
        .spawn_object_at_height("LTNK", "Americans", 4, 4, 0, 0, &rules)
        .expect("dead unit spawns");
    assert!(sim.substrate.entities.is_object_alive(live));
    assert!(sim.substrate.entities.is_object_alive(dead));

    sim.uninit(dead);

    assert!(sim.substrate.entities.get(dead).is_some());
    assert!(!sim.substrate.entities.is_object_alive(dead));
    assert!(sim.substrate.entities.get_if_object_alive(dead).is_none());
    assert!(
        sim.substrate
            .entities
            .get_mut_if_object_alive(dead)
            .is_none()
    );
    let stores = sim.object_stores_for_test();
    assert!(stores.get(dead).is_some());
    assert!(!stores.is_object_alive(dead));
    assert!(stores.get_if_object_alive(dead).is_none());
    assert!(sim.substrate.entities.get_if_object_alive(live).is_some());
    drop(stores);

    let warhead = sim.interner.intern("Super");
    let flags = crate::sim::combat::ReceiverCallFlags {
        ignore_defenses: true,
        arg6: false,
    };
    let hit = |target| {
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            target,
            25,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            flags,
        )
    };
    let mut effects = FrameEffects::default();
    let live_before = sim.substrate.entities.health(live).unwrap().current();
    let _ = sim.commit_direct_damage_receiver(&rules, None, hit(live), &mut effects);
    assert!(sim.substrate.entities.health(live).unwrap().current() < live_before);

    let dead_before = sim.substrate.entities.health(dead).unwrap().current();
    let _ = sim.commit_direct_damage_receiver(&rules, None, hit(dead), &mut effects);
    assert_eq!(
        sim.substrate.entities.health(dead).unwrap().current(),
        dead_before,
        "the half-dead row takes no health write"
    );
    assert!(!sim.substrate.entities.is_object_alive(dead));
    assert!(sim.object_is_pending_delete(dead));
}

/// Action36 (`0x006E0B60`) reads the Techno array items without an alive
/// filter; the row is erased only in Techno's destructor (`0x006F461C`), at
/// the frame-tail drain. A pending-delete row is therefore still visited and
/// owner-changed in the same frame.
#[test]
fn action36_still_sees_a_pending_delete_techno_row() {
    let mut sim = Simulation::new();
    let owner = register_americans(&mut sim);
    let target = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(target, 1, None, false, 0, 10));
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    insert_entity(&mut sim, 2, EntityCategory::Unit);
    assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
    assert!(matches!(sim.reveal(2), RevealOutcome::Revealed { .. }));

    sim.uninit(2);
    assert!(sim.substrate.entities.get(2).is_some());
    assert!(!sim.substrate.entities.is_object_alive(2));

    let rules = crate::rules::ruleset::RuleSet::empty_for_test();
    assert!(sim.trigger_change_all_house_objects_for_test(owner, target, &rules));
    assert_eq!(sim.substrate.entities.get(1).unwrap().owner(), target);
    assert_eq!(
        sim.substrate.entities.get(2).unwrap().owner(),
        target,
        "Action36 keeps the native unfiltered Techno-array scan"
    );
    assert!(!sim.substrate.entities.is_object_alive(2));

    sim.process_pending_delete();
    assert!(sim.substrate.entities.get(1).is_some());
    assert!(sim.substrate.entities.get(2).is_none());
}

/// Cargo and captives are torn down by the carrier/controller UnInit, and
/// the drain then physically removes every queued row while the released
/// captive survives.
#[test]
fn uninit_teardown_removes_cargo_and_controller_while_releasing_captive() {
    let mut sim = Simulation::new();
    let american = register_americans(&mut sim);
    let controller_owner = sim.interner.intern("Controller");
    sim.houses
        .register(HouseState::new(controller_owner, 1, None, false, 0, 10));
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    insert_entity(&mut sim, 2, EntityCategory::Infantry);
    insert_entity(&mut sim, 3, EntityCategory::Unit);
    insert_entity(&mut sim, 4, EntityCategory::Unit);
    let _ = sim.reveal(1);
    let _ = sim.reveal(4);

    let mut cargo = PassengerCargo::new(5, 1.0);
    cargo.board_forced_chain(&[(2, 1.0)]);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::transport(cargo));
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));

    sim.substrate
        .entities
        .get_mut(3)
        .unwrap()
        .set_owner_for_test(controller_owner);
    sim.substrate
        .entities
        .get_mut(3)
        .unwrap()
        .set_capture_manager_for_test(Box::new(
            crate::sim::capture_manager::CaptureManagerState::with_nodes_for_test(&[(4, american)]),
        ));
    let victim = sim.substrate.entities.get_mut(4).unwrap();
    victim.set_owner_for_test(controller_owner);
    victim.seldom.mind_control.capture(3, 0);
    assert!(victim.seldom.mind_control.is_mind_controlled());

    sim.uninit(1);
    sim.uninit(3);

    assert_eq!(
        sim.substrate.entities.get(4).unwrap().owner(),
        american,
        "the controller's UnInit frees its captives before logical death"
    );
    assert!(
        !sim.substrate
            .entities
            .get(4)
            .unwrap()
            .seldom
            .mind_control
            .is_mind_controlled()
    );
    assert!(sim.substrate.entities.get_if_object_alive(4).is_some());
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![2, 1, 3]);

    sim.process_pending_delete();
    for id in [1, 2, 3] {
        assert!(sim.substrate.entities.get(id).is_none(), "row {id} drained");
        assert!(!sim.object_is_pending_delete(id));
    }
    assert!(sim.substrate.entities.get_if_object_alive(4).is_some());
    assert!(sim.substrate.entities.get(2).is_none());
}

/// The non-Entity kinds own different state at UnInit: VoxelAnim clears
/// Voxel's alive byte after Conceal, Spotlight dies and leaves Logic while
/// the expiry broadcast has already cleared the parent's light id, and Smudge
/// keeps its retained row with limbo/alive cleared until physical removal.
#[test]
fn non_unit_uninit_branches_clear_their_own_state_before_drain() {
    let rules = crate::rules::ruleset::RuleSet::empty_for_test();
    let mut sim = Simulation::new();
    let _ = crate::sim::world::sim_construction::intern_rule_type_ids(&mut sim.interner, &rules);

    let voxel_type = crate::rules::voxel_anim_type::VoxelAnimType::from_ini_section(
        "TIRE",
        crate::rules::ini_parser::IniFile::from_str("[TIRE]\nDuration=150\n")
            .section("TIRE")
            .unwrap(),
    );
    let debris = crate::sim::voxel_anim::spawn_debris_piece(
        50,
        500,
        crate::rules::voxel_anim_type::VoxelAnimTypeId(0),
        &voxel_type,
        None,
        IVec3::ZERO,
        &mut crate::sim::rng::SimRng::new(1),
    )
    .unwrap();
    sim.substrate.voxel_anims.insert(debris);
    assert!(sim.reveal_voxel_anim(50));

    insert_entity(&mut sim, 60, EntityCategory::Structure);
    sim.substrate
        .entities
        .get_mut(60)
        .unwrap()
        .building
        .building_light
        .stamp(true);
    sim.construct_spotlight(60, &rules);
    let light_id = sim
        .substrate
        .entities
        .get(60)
        .unwrap()
        .building
        .building_light
        .light()
        .expect("HasSpotlight building owns its light");

    let mut grid = crate::sim::smudge_grid::SmudgeGrid::new(4, 4);
    grid.insert_object_for_test(70, 0, crate::sim::smudge_grid::SimCoord { x: 0, y: 0, z: 0 });
    sim.map.smudge_grid = Some(grid);

    sim.uninit(50);
    sim.uninit(light_id);
    sim.uninit(70);

    assert!(sim.substrate.voxel_anims.get(50).is_some());
    assert!(
        !sim.substrate
            .voxel_anims
            .get(50)
            .unwrap()
            .lifecycle()
            .object_alive()
    );
    assert!(!sim.substrate.entities.is_object_alive(50));
    assert!(sim.substrate.spotlights.get(light_id).is_some());
    assert!(!sim.substrate.spotlights.get(light_id).unwrap().alive());
    assert!(!sim.in_logic_vector(light_id));
    assert_eq!(
        sim.substrate
            .entities
            .get(60)
            .unwrap()
            .building
            .building_light
            .light(),
        None,
        "UnInit's expiry broadcast clears BuildingClass+0x600"
    );
    let smudge = sim
        .map
        .smudge_grid
        .as_ref()
        .unwrap()
        .object(70)
        .expect("Smudge keeps its retained row");
    assert!(!smudge.object_alive());
    assert!(smudge.in_limbo());
    assert!(!sim.object_stores_for_test().is_object_alive(70));

    sim.process_pending_delete();
    assert!(sim.substrate.voxel_anims.get(50).is_none());
    assert!(sim.substrate.spotlights.get(light_id).is_none());
    assert_eq!(
        sim.substrate
            .entities
            .get(60)
            .unwrap()
            .building
            .building_light
            .light(),
        None,
        "the drain removes the dead light row and keeps BuildingClass+0x600 clear"
    );
    assert!(sim.map.smudge_grid.as_ref().unwrap().object(70).is_none());
}
