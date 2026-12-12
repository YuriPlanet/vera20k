//! Detach and ownership tests: the detach sweep that restores missions and
//! clears targets, naval build-const acquisition order, raw infantry owners
//! and destructors that limbo or kill riders.

use super::*;

#[test]
fn lifecycle_authority_alive_queued_object_remains_queued() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    sim.substrate.pending_delete.queue_object(1);

    sim.process_pending_delete();
    assert!(sim.substrate.entities.contains(1));
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![1]);
}

fn attack_fixture(current: MissionType, suspended: MissionId) -> MissionTestFixture {
    MissionTestFixture {
        current: MissionId::from_known(current),
        suspended,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    }
}

/// Two attackers share one target that then leaves play ALIVE â€” sold, captured,
/// mind-controlled or teleported. Nothing dies, so the pointer-expiry broadcast
/// never runs and this sweep is the only thing that releases them.
///
/// Pins the three clauses that make the detach sweep different from the expiry
/// one: the Restore runs before the target clear, the clear is skipped when the
/// Restore replaced the target, and the walk is descending.
#[test]
fn detach_sweep_restores_before_clearing_target_in_descending_id_order() {
    let rules = receiver_authority_rules();
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Infantry);
    insert_entity(&mut sim, 2, EntityCategory::Infantry);
    insert_entity(&mut sim, 3, EntityCategory::Structure);
    insert_entity(&mut sim, 4, EntityCategory::Unit);

    for attacker in [1, 2] {
        sim.substrate
            .entities
            .attack_target_mut_for_test(attacker)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(3)));
        let (entity, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(attacker)
            .unwrap();
        entity
            .seldom
            .suspended_attack_target
            .set_for_test(Some(TargetKind::Entity(4)));
        entity.navigation.set_nav_com_for_test(None);
        entity
            .navigation
            .set_suspended_nav_com_for_test(Some(NavTargetRef::Cell { rx: 7, ry: 8 }));
        hot.mission_mut().apply_test_fixture(attack_fixture(
            MissionType::Attack,
            MissionId::from_known(MissionType::Move),
        ));
    }
    sim.lifecycle_test_events.clear();

    sim.stop_all_targeting_on_detach(3, &rules, &mut crate::sim::world::FrameEffects::default());

    // The detaching object is untouched and still present: this is not removal.
    assert!(sim.substrate.entities.contains(3));

    for attacker in [1, 2] {
        let (entity, hot) = sim.substrate.entities.get_with_hot(attacker).unwrap();
        assert_eq!(
            hot.mission().current(),
            MissionId::from_known(MissionType::Move),
            "attacker {attacker} restored its suspended mission"
        );
        assert_eq!(hot.mission().suspended(), MissionId::NONE);
        // Restore-then-clear: the archived target is reinstalled and the
        // null-out is skipped because it no longer matches the detaching object.
        assert_eq!(
            sim.substrate.entities.attack_target_of(attacker),
            Some(TargetKind::Entity(4)),
            "attacker {attacker} kept the target the Restore installed"
        );
        assert_eq!(
            entity.navigation.nav_com(),
            Some(NavTargetRef::Cell { rx: 7, ry: 8 }),
            "attacker {attacker} got its destination back"
        );
    }

    let visits: Vec<(u64, bool, bool)> = sim
        .lifecycle_test_events
        .iter()
        .filter_map(|event| match event {
            LifecycleTestEvent::DetachTargetingSweepVisited {
                detach_id: 3,
                listener_id,
                restored,
                target_cleared,
            } => Some((*listener_id, *restored, *target_cleared)),
            _ => None,
        })
        .collect();
    assert_eq!(
        visits,
        vec![(2, true, false), (1, true, false)],
        "the sweep walks descending stable-ID order"
    );
}

/// The other half of the sweep: an attacker with no suspended mission. The
/// Restore writes nothing, so the conditional null-out is the clause that fires
/// and the attacker is left with no target â€” which is what hands it to the
/// Attack handler's idle exit on its next dispatch.
#[test]
fn detach_sweep_clears_target_when_no_mission_was_suspended() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Infantry);
    insert_entity(&mut sim, 2, EntityCategory::Structure);

    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(2)));
    sim.substrate
        .entities
        .mission_mut_for_test(1)
        .unwrap()
        .apply_test_fixture(attack_fixture(MissionType::Attack, MissionId::NONE));
    sim.substrate
        .entities
        .passive_scan_mut_for_test(1)
        .unwrap()
        .set_passively_acquired_target_for_test(true);
    sim.lifecycle_test_events.clear();

    sim.stop_all_targeting_on_detach(
        2,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );

    let attacker_mission = sim.substrate.entities.mission(1).unwrap();
    assert!(sim.substrate.entities.attack_target_of(1).is_none());
    assert!(!sim.substrate.entities.passive_scan(1).unwrap().acquired());
    assert_eq!(
        attacker_mission.current(),
        MissionId::from_known(MissionType::Attack),
        "a Restore with nothing suspended writes no mission field"
    );
    assert_eq!(attacker_mission.suspended(), MissionId::NONE);
    assert!(matches!(
        sim.lifecycle_test_events.as_slice(),
        [LifecycleTestEvent::DetachTargetingSweepVisited {
            detach_id: 2,
            listener_id: 1,
            restored: false,
            target_cleared: true,
        }]
    ));
}

/// A cell target is not the departing Techno pointer, so the live-object detach
/// sweep does not match it. AreaDamage and cliff callers explicitly invoke
/// the same restore-first sweep with their retained Cell identity.
#[test]
fn detach_sweep_never_matches_a_cell_target() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Infantry);
    insert_entity(&mut sim, 2, EntityCategory::Structure);

    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Cell(9, 11)));
    sim.substrate
        .entities
        .mission_mut_for_test(1)
        .unwrap()
        .apply_test_fixture(attack_fixture(
            MissionType::Attack,
            MissionId::from_known(MissionType::Move),
        ));

    sim.stop_all_targeting_on_detach(
        2,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(
        sim.substrate.entities.attack_target_of(1),
        Some(TargetKind::Cell(9, 11))
    );
    assert_eq!(
        sim.substrate.entities.mission(1).unwrap().current(),
        MissionId::from_known(MissionType::Attack),
        "a cell-targeted object is never restored by the detach sweep"
    );
}

#[test]
fn bridge_cell_success_restores_before_conditional_target_clear() {
    let rules = receiver_authority_rules();
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Infantry);
    insert_entity(&mut sim, 2, EntityCategory::Unit);
    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Cell(9, 11)));
    let (attacker, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(1).unwrap();
    attacker
        .seldom
        .suspended_attack_target
        .set_for_test(Some(TargetKind::Entity(2)));
    attacker
        .navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::Cell { rx: 7, ry: 8 }));
    hot.mission_mut().apply_test_fixture(attack_fixture(
        MissionType::Attack,
        MissionId::from_known(MissionType::Move),
    ));
    sim.stop_all_targeting_cell(
        9,
        11,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let (attacker, hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    assert_eq!(
        sim.substrate.entities.attack_target_of(1),
        Some(TargetKind::Entity(2))
    );
    assert_eq!(
        attacker.navigation.nav_com(),
        Some(NavTargetRef::Cell { rx: 7, ry: 8 })
    );
    assert_eq!(
        hot.mission().current(),
        MissionId::from_known(MissionType::Move)
    );
}

#[test]
fn infantry_raw_owner_remains_the_marking_house_after_live_owner_change() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Infantry);
    let old = sim.substrate.entities.get(1).unwrap().owner();
    sim.try_reveal_entity(1, common_raw_request(3, 4, 0, 192, 64));
    let changed = sim.interner.intern("Russians");
    sim.change_owner(1, changed);
    assert_eq!(sim.substrate.entities.get(1).unwrap().owner(), changed);
    assert_eq!(
        sim.substrate
            .raw_cell_occupation
            .ground_infantry_owner(3, 4),
        Some(old)
    );
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 4);
}

/// The Restore inside the expiry broadcast (`TechnoClass::PointerExpired`
/// `0x00707A51`) cannot fail natively. VERA's preflight can refuse it, here
/// for an archived NavCom that names no object; the broadcast must carry on
/// and still clear the expiring target.
#[test]
fn target_expiry_carries_on_when_the_suspended_mission_cannot_be_restored() {
    let rules = receiver_authority_rules();
    let mut sim = Simulation::with_seed(0x1234);
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    insert_entity(&mut sim, 2, EntityCategory::Unit);
    let _ = sim.try_reveal_entity(2, request(9, 11, PlacementEvidence::MarkSucceeded));

    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(2)));
    let (listener, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(1).unwrap();
    listener
        .navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::Object { id: 99 }));
    hot.mission_mut().apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Attack),
        suspended: MissionId::from_known(MissionType::Guard),
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 100,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(100),
    });

    sim.uninit_with_rules(2, &rules);

    assert_eq!(
        sim.substrate.entities.attack_target(1).unwrap().target(),
        None
    );
    assert!(!sim.substrate.entities.is_object_alive(2));
}
