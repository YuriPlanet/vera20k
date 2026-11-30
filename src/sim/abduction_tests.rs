//! Regression tests for the Ares abduction (`conductAbduction` 10054A80).

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionType;
use crate::sim::world::{FrameEffects, Simulation};

const RULES: &str = "\
[InfantryTypes]
0=E1
1=E2
[VehicleTypes]
0=CATCHER
1=OPENCATCH
[AircraftTypes]
[BuildingTypes]
[Warheads]
0=GrabWH
[E1]
Strength=100
Speed=4
Sight=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[E2]
Strength=100
Speed=4
Sight=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
ImmuneToAbduction=yes
[CATCHER]
Strength=400
Speed=4
ROT=5
Passengers=2
SizeLimit=2
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=Grab
[OPENCATCH]
Strength=400
Speed=4
ROT=5
Passengers=2
SizeLimit=2
OpenTopped=yes
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=Grab
[Grab]
Damage=30
ROF=50
Range=3
Projectile=Invisible
Warhead=GrabWH
Abductor=yes
Abductor.AbductBelowPercent=0.5
[Invisible]
Inviso=yes
[GrabWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(RULES)).expect("abduction rules")
}

/// Americans (human) and Russians (computer), in that house order.
fn arena(rules: &RuleSet) -> (Simulation, crate::sim::pathfinding::PathGrid) {
    let mut sim = Simulation::with_seed(51);
    for (name, side, human) in [("Americans", 0, true), ("Russians", 1, false)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn health(sim: &Simulation, id: u64) -> i32 {
    sim.substrate.entities.get(id).unwrap().health.current()
}

fn carried(sim: &Simulation, carrier: u64) -> Vec<u64> {
    sim.substrate
        .entities
        .get(carrier)
        .and_then(|entity| entity.passenger_role().cargo())
        .map_or_else(Vec::new, |cargo| cargo.passengers().to_vec())
}

/// The snapped Inviso shot of an `Abductor` weapon (hook 0x46920B) puts a
/// target at or below `AbductBelowPercent` into the firer's hold and deals
/// it nothing; one above it takes the hit.
#[test]
fn a_built_in_abductor_shot_takes_a_weakened_target_into_its_hold() {
    let _ares = crate::rules::ares_switch::read_ares_way(false);
    let rules = rules();
    assert!(!rules.ares());
    let (mut sim, grid) = arena(&rules);
    let catcher = spawn(&mut sim, &rules, "CATCHER", "Russians", 10, 10);
    let target = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let sender = sim.interner.get("Americans").unwrap();
    let fire_until = |sim: &mut Simulation, done: &dyn Fn(&Simulation) -> bool| {
        let tick = sim.session.tick() + 1;
        sim.queue_command(CommandEnvelope::new(
            sender,
            tick,
            Command::Attack {
                attacker_id: catcher,
                target_id: target,
            },
        ));
        for _ in 0..200 {
            let commands = sim.take_due_commands();
            sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
            if done(sim) {
                return true;
            }
        }
        false
    };
    assert!(fire_until(&mut sim, &|sim| health(sim, target) < 100));
    assert_eq!(
        health(&sim, target),
        70,
        "above half health: an ordinary hit"
    );
    assert!(carried(&sim, catcher).is_empty());

    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .health
        .set_for_test(50);
    assert!(fire_until(&mut sim, &|sim| !carried(sim, catcher).is_empty()));
    assert_eq!(carried(&sim, catcher), [target]);
    let abductee = sim.substrate.entities.get(target).unwrap();
    assert!(abductee.lifecycle.in_limbo());
    assert_eq!(
        abductee.health.current(),
        50,
        "the neutered bullet deals nothing"
    );
    assert_eq!(abductee.passenger_role().transporter(), Some(catcher));
}

/// conductAbduction's refusals: `ImmuneToAbduction` (TechnoTypeExt +0x304)
/// and a full hold (CanHoldPassenger by size, `Passengers.BySize`).
#[test]
fn immune_types_and_full_holds_refuse_an_abduction() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let (mut sim, _grid) = arena(&rules);
    let catcher = spawn(&mut sim, &rules, "CATCHER", "Russians", 10, 10);
    let immune = spawn(&mut sim, &rules, "E2", "Americans", 12, 10);
    let first = spawn(&mut sim, &rules, "E1", "Americans", 12, 12);
    let second = spawn(&mut sim, &rules, "E1", "Americans", 13, 12);
    let third = spawn(&mut sim, &rules, "E1", "Americans", 14, 12);
    for id in [immune, first, second, third] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(10);
    }
    let grab = rules.weapon("Grab").unwrap();
    let abduct = |sim: &mut Simulation, id| {
        sim.ares_conduct_abduction(
            catcher,
            id,
            grab,
            &rules,
            None,
            &mut FrameEffects::default(), None
        )
    };
    assert!(!abduct(&mut sim, immune));
    assert!(abduct(&mut sim, first));
    assert!(abduct(&mut sim, second));
    assert!(!abduct(&mut sim, third), "Passengers=2 by size");
    assert_eq!(carried(&sim, catcher), [second, first]);
}

/// conductAbduction (10054A80) queues Sleep on its target, then an
/// `OpenTopped=` abductor's allied rider goes through EnteredOpenTopped
/// (Ares.dll 10054FB1 -> 10044880 -> 0x00710470), whose ResetOrdersToGuard
/// (vt+0x3D0 at 0x00710484) puts it on Guard. An enemy abductee is no rider
/// and keeps Sleep.
#[test]
fn an_open_topped_abductor_puts_only_an_allied_rider_on_guard() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let (mut sim, _grid) = arena(&rules);
    let catcher = spawn(&mut sim, &rules, "OPENCATCH", "Russians", 10, 10);
    let ally = spawn(&mut sim, &rules, "E1", "Russians", 12, 10);
    let enemy = spawn(&mut sim, &rules, "E1", "Americans", 12, 12);
    let grab = rules.weapon("Grab").unwrap();
    for id in [ally, enemy] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(10);
        assert!(sim.ares_conduct_abduction(
            catcher,
            id,
            grab,
            &rules,
            None,
            &mut FrameEffects::default(), None
        ));
    }
    let mission = |id| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .mission
            .current()
            .known()
    };
    assert_eq!(mission(ally), Some(MissionType::Guard));
    assert_eq!(mission(enemy), Some(MissionType::Sleep));
}


#[test]
fn abduction_resets_a_magnetron_victims_locomotor_and_source_link() {
    use crate::rules::locomotor_type::LocomotorKind;

    let _ares = crate::rules::ares_switch::read_ares_way(false);
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let catcher = spawn(&mut sim, &rules, "CATCHER", "Russians", 10, 10);
    let source = spawn(&mut sim, &rules, "CATCHER", "Russians", 11, 11);
    let held = spawn(&mut sim, &rules, "CATCHER", "Americans", 12, 10);
    sim.substrate.entities.get_mut(held).unwrap().health.set_for_test(100);
    sim.imbue_locomotor(
        source, held, LocomotorKind::Jumpjet, &Default::default(),
        &rules, None, &mut FrameEffects::default(),
    );
    {
        let victim = sim.substrate.entities.get_mut(held).unwrap();
        assert_eq!(victim.lift.source(), Some(source));
        assert!(victim.locomotor.as_ref().unwrap().is_overridden());
        victim.flashing.start(17);
    }
    assert!(sim.ares_conduct_abduction(
        catcher, held, rules.weapon("Grab").unwrap(), &rules, None, &mut FrameEffects::default(), None,
    ));
    let victim = sim.substrate.entities.get(held).unwrap();
    let locomotor = victim.locomotor.as_ref().unwrap();
    assert_eq!(locomotor.active_kind(), LocomotorKind::Drive);
    assert!(!locomotor.is_overridden());
    assert!(!victim.lift.swap_active() && !victim.lift.may_end());
    assert_eq!(victim.lift.source(), None);
    assert_eq!(sim.substrate.entities.get(source).unwrap().lift.target(), None);
    assert_eq!(victim.flashing.frames(), 0);
    assert_eq!(carried(&sim, catcher), [held]);
}

#[test]
fn abducted_spawnee_leaves_its_slot_and_abducted_parent_clears_spawn_targets() {
    use crate::sim::combat::TargetKind;
    use crate::sim::spawn_manager::{SpawnSlot, SpawnSlotState};
    use crate::sim::timer::CdTimer;
    use crate::sim::world::PlacementEvidence;

    let _ares = crate::rules::ares_switch::read_ares_way(false);
    let ini = RULES.replace("[AircraftTypes]\n", "[AircraftTypes]\n0=CHILD\n")
        .replace("[OPENCATCH]\n", "[OPENCATCH]\nSpawns=CHILD\nSpawnsNumber=1\nSpawnRegenRate=100\n");
    let extra = "\n[Countries]\n0=Americans\n1=Russians\n2=Special\n[Special]\nMultiplayPassive=yes\n         [CHILD]\nStrength=100\nSpawned=yes\nSize=1\nLocomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n";
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!("{ini}{extra}"))).unwrap();
    let (mut sim, _) = arena(&rules);
    let special = sim.interner.intern("Special");
    sim.houses.register(HouseState::new(special, 2, Some(special), false, 0, 10));
    let catcher = spawn(&mut sim, &rules, "CATCHER", "Russians", 10, 10);
    let parent = spawn(&mut sim, &rules, "OPENCATCH", "Americans", 12, 10);
    let manager = sim.substrate.entities.get_mut(parent).unwrap().spawn_manager.as_mut().unwrap();
    let child = manager.slots()[0].spawn().unwrap();
    let timer = CdTimer::started(3, 7);
    manager.slots_mut_for_test()[0] = SpawnSlot::for_test(Some(child), SpawnSlotState::InFlight, timer, false);
    manager.set_current_target_for_test(Some(TargetKind::Entity(catcher)));
    manager.set_queued_target_for_test(Some(TargetKind::Entity(catcher)));
    assert!(sim.reveal_constructed_object_at_height(
        child, 12, 11, 0, 0, PlacementEvidence::MarkSucceeded, &rules, &mut FrameEffects::default(),
    ).is_some());
    let weapon = rules.weapon("Grab").unwrap();
    sim.substrate.entities.get_mut(child).unwrap().health.set_for_test(25);
    assert!(sim.ares_conduct_abduction(
        catcher, child, weapon, &rules, None, &mut FrameEffects::default(), None,
    ));
    let detached = sim.substrate.entities.get(child).unwrap();
    assert_eq!(detached.seldom.spawn_owner_id.owner(), None);
    assert_eq!(detached.owner(), special);
    let manager = sim.substrate.entities.get(parent).unwrap().spawn_manager.as_ref().unwrap();
    assert_eq!(manager.slots()[0].state(), SpawnSlotState::Regenerating);
    assert_eq!(manager.slots()[0].spawn(), None);
    assert_eq!(manager.slots()[0].timer(), timer);
    sim.substrate.entities.get_mut(parent).unwrap().health.set_for_test(100);
    assert!(sim.ares_conduct_abduction(
        catcher, parent, weapon, &rules, None, &mut FrameEffects::default(), None,
    ));
    let manager = sim.substrate.entities.get(parent).unwrap().spawn_manager.as_ref().unwrap();
    assert!(!manager.expiry_names().any(|name| name == catcher));
    assert_eq!(carried(&sim, catcher), [parent, child]);
}

#[test]
fn temporal_abduction_reattaches_the_masters_previously_freed_slave_manager() {
    use crate::sim::slave_manager::SlaveState;
    use crate::sim::world::{ObjectAiCtx, PlacementEvidence};

    let _ares = crate::rules::ares_switch::read_ares_way(false);
    let ini = RULES
        .replace("[OPENCATCH]\n", "[OPENCATCH]\nEnslaves=E1\nSlavesNumber=1\nSlaveRegenRate=88\n")
        .replace("[Grab]\nDamage=30", "[Grab]\nDamage=5000\nAbductor.Temporal=yes")
        .replace("[GrabWH]\n", "[GrabWH]\nTemporal=yes\n");
    let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
    let (mut sim, _) = arena(&rules);
    let catcher = spawn(&mut sim, &rules, "CATCHER", "Russians", 10, 10);
    let master = spawn(&mut sim, &rules, "OPENCATCH", "Americans", 12, 10);
    let victim = sim.substrate.entities.get_mut(master).unwrap();
    victim.health.set_for_test(100);
    let manager = victim.slave_manager.as_ref().unwrap();
    let child = manager.nodes()[0].slave().unwrap();
    let clock = manager.ai_timer();
    assert!(sim.reveal_constructed_object_at_height(
        child, 14, 10, 0, 0, PlacementEvidence::MarkSucceeded, &rules, &mut FrameEffects::default(),
    ).is_some());
    sim.temporal_initiate_warp(catcher, Some(master), &rules, None, &mut FrameEffects::default());
    assert!(sim.substrate.entities.get(master).unwrap().temporal.is_warped());
    sim.temporal_ai_prologue(master, &rules, &mut ObjectAiCtx::default(), &mut false);
    assert_eq!(carried(&sim, catcher), [master]);
    let freed = sim.substrate.entities.get(child).unwrap();
    assert_eq!(freed.owner(), sim.substrate.entities.get(catcher).unwrap().owner());
    assert_eq!(freed.seldom.slave.owner(), None);
    let manager = sim.substrate.entities.get(master).unwrap().slave_manager.as_ref().unwrap();
    assert_eq!(manager.ai_timer(), clock);
    let [node] = manager.nodes() else { panic!("the same slave pool is retained") };
    assert_eq!(node.state(), SlaveState::Dead);
    assert_eq!(node.slave(), None);
    assert_eq!(node.timer().duration(), 88);
}
