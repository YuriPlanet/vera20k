//! Team-script tests moved from `sim/combat/unit_damage_response_tests.rs`.

use crate::rules::retail_ini_fixture::retail_unlayered_rules;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::world_receiver::{ReceiverRun, commit_entities};
use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
use crate::sim::components::NavTargetRef;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;

fn arena(rules: &RuleSet) -> Simulation {
    crate::sim::arena_fixture::rival_arena(rules, 0x7438F0)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, cell: (u16, u16)) -> u64 {
    sim.spawn_object(kind, owner, cell.0, cell.1, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

/// One `SA` hit of `damage` on `target` from `source`, through the receiver.
fn hit(sim: &mut Simulation, rules: &RuleSet, target: u64, source: u64, damage: i32) {
    hit_with(sim, rules, target, source, damage, false);
}

fn hit_with(
    sim: &mut Simulation,
    rules: &RuleSet,
    target: u64,
    source: u64,
    damage: i32,
    ignore_defenses: bool,
) {
    hit_by(sim, rules, "SA", target, source, damage, ignore_defenses);
}

fn hit_by(
    sim: &mut Simulation,
    rules: &RuleSet,
    warhead: &str,
    target: u64,
    source: u64,
    damage: i32,
    ignore_defenses: bool,
) {
    let owner = sim.entities().get(source).map(|entity| entity.owner());
    let warhead = sim.interner_mut_for_test().intern(warhead);
    let flags = ReceiverCallFlags {
        ignore_defenses,
        arg6: false,
    };
    let event =
        EntityDamageEvent::direct_receiver(target, damage, 0, source, owner, warhead, flags);
    commit_entities(
        sim,
        &mut ReceiverRun::default(),
        &[event],
        None,
        rules,
        None,
        &mut Vec::new(),
    );
}

fn queued(sim: &Simulation, id: u64) -> MissionId {
    sim.entities().get(id).unwrap().mission.queued()
}

fn nav_com(sim: &Simulation, id: u64) -> Option<NavTargetRef> {
    sim.entities().get(id).unwrap().navigation.nav_com()
}

const MOVE: MissionId = MissionId::from_known(MissionType::Move);

/// A computer's Rhino shot by a GI a cell away drives at it
/// (`SetDestination(source, 1)`, `Queue_Mission(Move)`), also when the hit
/// does no damage (result 0). It does not for a human's Rhino, a team
/// member, a tethered Rhino, an allied, distant or uncrushable source, an
/// Easy house or one whose IQ is below `AutoCrush=`, nor for a hit with no
/// source or a killing one.
#[test]
fn computer_crusher_charges_a_crushable_attacker() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let charge = |damage: i32, setup: &dyn Fn(&mut Simulation, u64, u64) -> u64| {
        let mut sim = arena(&rules);
        crate::sim::team_script_vm::attach(&mut sim);
        let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (10, 10));
        let gi = spawn(&mut sim, &rules, "E1", "Americans", (11, 10));
        let source = setup(&mut sim, rhino, gi);
        let health = |sim: &Simulation| sim.entities().get(rhino).unwrap().health.current();
        let before = health(&sim);
        hit(&mut sim, &rules, rhino, source, damage);
        assert_eq!(damage == 0, health(&sim) == before);
        nav_com(&sim, rhino) == Some(NavTargetRef::Object { id: source })
            && queued(&sim, rhino) == MOVE
    };
    let unchanged = |_: &mut Simulation, _: u64, gi: u64| gi;
    assert!(charge(10, &unchanged));
    assert!(
        charge(0, &unchanged),
        "a hit that does no damage reaches it"
    );
    assert!(!charge(10, &|sim, _, gi| {
        let owner = sim.interner().get("Russians").unwrap();
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(true);
        gi
    }));
    assert!(!charge(10, &|sim, rhino, gi| {
        let owner = sim.interner().get("Russians").unwrap();
        let script = sim.interner_mut_for_test().intern("Script");
        sim.team_script_vm_mut()
            .vm_mut()
            .create_team(owner, script, vec![rhino], 0);
        gi
    }));
    assert!(!charge(10, &|sim, _, gi| {
        *sim.house_alliances_mut_for_test() = crate::map::houses::HouseAllianceMap::from([(
            "RUSSIANS".to_string(),
            std::collections::BTreeSet::from(["AMERICANS".to_string()]),
        )]);
        gi
    }));
    assert!(!charge(10, &|sim, _, _| {
        spawn(sim, &rules, "E1", "Americans", (12, 10))
    }));
    assert!(!charge(10, &|sim, _, _| {
        spawn(sim, &rules, "MTNK", "Americans", (10, 11))
    }));
    assert!(!charge(10, &|sim, _, gi| {
        let owner = sim.interner().get("Russians").unwrap();
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_difficulty_for_test(HouseDifficulty::Easy);
        gi
    }));
    assert!(!charge(10, &|sim, _, gi| {
        let owner = sim.interner().get("Russians").unwrap();
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_current_iq_for_test(1);
        gi
    }));
    assert!(!charge(10, &|sim, rhino, gi| {
        sim.entities_mut_for_test()
            .get_mut(rhino)
            .unwrap()
            .seldom
            .tether
            .set_for_test(Some(gi));
        gi
    }));

    // A hit with no source (EBX null) and a killing hit (result 4, the death
    // arm) never reach it.
    let lone = |health: Option<i32>, source_present: bool| {
        let mut sim = arena(&rules);
        let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (10, 10));
        let gi = spawn(&mut sim, &rules, "E1", "Americans", (11, 10));
        if let Some(health) = health {
            sim.entities_mut_for_test()
                .get_mut(rhino)
                .unwrap()
                .health
                .set_for_test(health);
        }
        let source = if source_present {
            gi
        } else {
            crate::sim::combat::RAD_NO_ATTACKER
        };
        hit(&mut sim, &rules, rhino, source, 10);
        sim.entities()
            .get(rhino)
            .map(|rhino| (rhino.health.current(), rhino.mission.queued()))
    };
    let (health, mission) = lone(None, false).unwrap();
    assert!(health < rules.object("HTNK").unwrap().strength);
    assert_ne!(mission, MOVE);
    assert!(lone(Some(1), true).is_none_or(|(health, mission)| health == 0 && mission != MOVE));
}
