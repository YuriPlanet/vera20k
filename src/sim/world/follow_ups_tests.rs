//! The applier's dead rule ([`super::CallFollowUps`]).

use super::{CallFollowUp, SelfDestructTail, Teardown};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{KillSource, TargetKind};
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
    let (victim, victim_hot) = sim
        .substrate
        .entities
        .get_with_hot(dead)
        .expect("its removal waits");
    assert!(!victim.is_ai_alive_with(victim_hot.status(), victim_hot.health()));
    assert_eq!(victim.owner(), own, "a dead unit changes no owner");
    assert_ne!(
        victim_hot.mission().dispatch_timer(),
        MissionDispatchTimer::from_raw(5, 77)
    );
    assert_eq!(
        sim.substrate.entities.get(other).unwrap().archive_target(),
        None
    );
}

/// A recorded kill with its UnInit is booked whoever lives: Phobos AutoDeath's
/// limbo arm leaves it after its own parasite exit, whose suppressed arm may
/// already have UnInit the object, and the kill is still recorded.
#[test]
fn a_recorded_kill_is_booked_after_an_earlier_uninit() {
    let (mut sim, rules, dead, _) = arena();
    let own = sim.substrate.entities.get(dead).unwrap().owner();
    let lost = sim.houses[&own].stats().units_lost();
    let notes = &mut sim.substrate.call_follow_ups;
    notes.push(CallFollowUp::Teardown(Teardown::UnInit {
        id: dead,
        effects: true,
    }));
    notes.push(CallFollowUp::Teardown(Teardown::RecordKillAndUnInit {
        id: dead,
        source: KillSource::House(Some(own)),
    }));
    sim.apply_call_follow_ups_for_test(&rules);
    let (victim, victim_core) = sim
        .substrate
        .entities
        .get_with_core(dead)
        .expect("its removal waits");
    assert!(!victim.is_ai_alive_with(victim_core.status(), victim_core.health()));
    assert_eq!(
        sim.houses[&own].stats().units_lost(),
        lost + 1,
        "the kill is recorded after the earlier UnInit"
    );
}
