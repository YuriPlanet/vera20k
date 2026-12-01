//! The applier's dead rule ([`super::CallFollowUps`]).

use super::{CallFollowUp, SelfDestructTail};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::world::Simulation;

/// Two rival tanks on open ground.
fn arena() -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n[VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=6\n\
         [CombatDamage]\nC4Warhead=Super\n[Warheads]\n0=Super\n\
         [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let first = sim
        .spawn_object_at_height("MTNK", "Russians", 10, 10, 0, 0, &rules)
        .unwrap();
    let second = sim
        .spawn_object_at_height("MTNK", "Americans", 14, 10, 0, 0, &rules)
        .unwrap();
    (sim, rules, first, second)
}

/// A unit an earlier note kills takes none of its own later notes (an owner
/// change among them) and is the target of none; it stays in the store until
/// its removal.
#[test]
fn notes_after_a_units_death_skip_it() {
    let (mut sim, rules, dead, other) = arena();
    let notes = &mut sim.substrate.call_follow_ups;
    notes.push(CallFollowUp::SelfDestruct {
        id: dead,
        then: SelfDestructTail::FlyDestination,
    });
    notes.push(CallFollowUp::MissionTimer {
        id: dead,
        start: 5,
        delay: 77,
    });
    notes.push(CallFollowUp::ArchiveTarget {
        id: other,
        target: Some(TargetKind::Entity(dead)),
    });
    let rival = sim.substrate.entities.get(other).unwrap().owner();
    let own = sim.substrate.entities.get(dead).unwrap().owner();
    sim.substrate
        .call_follow_ups
        .push(CallFollowUp::ChangeOwner {
            id: dead,
            owner: rival,
        });
    sim.apply_call_follow_ups_for_test(&rules);
    let victim = sim.substrate.entities.get(dead).expect("its removal waits");
    assert!(!victim.is_ai_alive());
    assert_eq!(victim.owner(), own, "a dead unit changes no owner");
    assert_ne!(
        victim.mission.dispatch_timer(),
        MissionDispatchTimer::from_raw(5, 77)
    );
    assert_eq!(
        sim.substrate.entities.get(other).unwrap().archive_target(),
        None
    );
}
