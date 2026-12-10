//! Team-script tests moved from `sim/combat/combat_tests/damage_response_tests.rs`.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::EntityDamageEvent;
use crate::sim::combat::RAD_NO_ATTACKER;
use crate::sim::combat::UnderAttackEvent;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionId;
use crate::sim::mission::MissionType;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;

/// One 10-point `SA` hit on stock rules through the production receiver. The
/// `actors` spawn on row 10 of a flat arena: the first is the victim and, when
/// `sourced`, the second is the source. `setup` adjusts the world before the
/// hit. Answers the world, the actors' ids and the Scenario RNG state just
/// before the hit.
fn retail_arena_hit(
    rules: &RuleSet,
    actors: &[(&str, &str, bool, u16)],
    sourced: bool,
    setup: impl FnOnce(&mut Simulation, &[u64]),
) -> (Simulation, Vec<u64>, u64) {
    let (sim, ids, rng, _) = retail_arena_hit_by(rules, actors, sourced, ("SA", 10), setup);
    (sim, ids, rng)
}

/// [`retail_arena_hit`] with a hit of `damage` by `warhead`, also answering
/// the hit's under-attack pings.
fn retail_arena_hit_by(
    rules: &RuleSet,
    actors: &[(&str, &str, bool, u16)],
    sourced: bool,
    (warhead, damage): (&str, i32),
    setup: impl FnOnce(&mut Simulation, &[u64]),
) -> (Simulation, Vec<u64>, u64, Vec<UnderAttackEvent>) {
    let mut sim = Simulation::with_seed(0x5CA7);
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    let mut ids = Vec::new();
    for &(type_id, house, human, rx) in actors {
        let owner = sim.interner_mut_for_test().intern(house);
        sim.houses_mut_for_test()
            .get_or_register_for_test(owner, || HouseState::new(owner, 0, None, human, 0, 10));
        ids.push(sim.spawn_object(type_id, house, rx, 10, 0, rules).unwrap());
    }
    setup(&mut sim, &ids);
    let (source, source_owner) = if sourced {
        (ids[1], Some(sim.entities().get(ids[1]).unwrap().owner()))
    } else {
        (RAD_NO_ATTACKER, None)
    };
    let rng = sim.scenario_rng().state();
    let warhead = sim.interner_mut_for_test().intern(warhead);
    let mut pings = Vec::new();
    crate::sim::combat::world_receiver::commit_entities(
        &mut sim,
        &mut crate::sim::combat::world_receiver::ReceiverRun::default(),
        &[EntityDamageEvent::area(
            ids[0],
            damage,
            0,
            source,
            source_owner,
            warhead,
        )],
        None,
        rules,
        None,
        &mut pings,
    );
    (sim, ids, rng, pings)
}

/// What the Foot and Infantry receivers add after the Techno tail, on
/// stock rules:
/// - a computer's `Engineer=` man in Guard queues Hunt
///   (`0x00518BF2..0x00518C3F`), with or without a source; a human's, or one
///   in Sleep, does not;
/// - a teamless Foot in `[Harmless]` (NoThreat, not Zombie) hit by a source
///   takes `Enter_Idle_Mode(0, 1)` (`0x004D749F..0x004D74C7`): the tail's
///   Scatter gave it a NavCom, so it queues Move. A team member, or a hit
///   without a source, keeps Harmless.
#[test]
fn retail_infantry_postlude_hunts_and_idles() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    assert!(rules.object("ENGINEER").unwrap().engineer);
    let harmless = rules.mission_control.entry(MissionType::Harmless).unwrap();
    assert!(harmless.no_threat && !harmless.zombie && !harmless.retaliate);
    let queued = |type_id: &str, human: bool, mission: MissionType, sourced: bool, team: bool| {
        let (sim, ids, _) = retail_arena_hit(
            &rules,
            &[
                (type_id, "Neutral", human, 10),
                ("E2", "Russians", false, 14),
            ],
            sourced,
            |sim, ids| {
                let victim = sim.entities_mut_for_test().get_mut(ids[0]).unwrap();
                set_mission(victim, mission, MissionId::NONE);
                if team {
                    let owner = victim.owner();
                    let script = sim.interner_mut_for_test().intern("Script");
                    crate::sim::team_script_vm::attach(sim);
                    sim.team_script_vm_mut()
                        .vm_mut()
                        .create_team(owner, script, vec![ids[0]], 0);
                }
            },
        );
        sim.entities().get(ids[0]).unwrap().mission.queued().known()
    };
    use MissionType::{Guard, Harmless, Hunt, Move, Sleep};
    assert_eq!(queued("ENGINEER", false, Guard, false, false), Some(Hunt));
    assert_eq!(queued("ENGINEER", false, Guard, true, false), Some(Hunt));
    assert_eq!(queued("ENGINEER", true, Guard, false, false), None);
    assert_eq!(queued("ENGINEER", false, Sleep, false, false), None);
    assert_eq!(queued("E1", false, Harmless, true, false), Some(Move));
    assert_eq!(queued("E1", false, Harmless, false, false), None);
    assert_eq!(queued("E1", false, Harmless, true, true), None);
}

fn set_mission(
    entity: &mut crate::sim::game_entity::GameEntity,
    current: crate::sim::mission::MissionType,
    suspended: MissionId,
) {
    entity
        .mission
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: MissionId::from_known(current),
            suspended,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
}
