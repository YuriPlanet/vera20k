//! Phobos `Convert.HumanToComputer` / `Convert.ComputerToHuman` and the
//! owner-change mission fix through the production `ChangeOwner` path.

use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::{FrameEffects, Simulation};

fn rules() -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=HW\n1=H2C\n2=C2H\n3=MINER\n\
         4=PLAIN\n5=UNKNOWN\n6=AUTODEATH\n7=OPPOSITE\n8=DISCARD\n\
         [HW]\nStrength=100\nSpeed=4\nConvert.HumanToComputer=H2C\n\
         [H2C]\nStrength=100\nSpeed=4\nConvert.ComputerToHuman=HW\n\
         [C2H]\nStrength=100\nSpeed=4\nConvert.ComputerToHuman=HW\nDefaultToGuardArea=yes\n\
         [MINER]\nStrength=100\nSpeed=4\nResourceGatherer=yes\nDefaultToGuardArea=yes\n\
         Convert.ComputerToHuman=HW\n\
         [PLAIN]\nStrength=100\nSpeed=4\nDefaultToGuardArea=yes\n\
         [UNKNOWN]\nStrength=100\nSpeed=4\nDefaultToGuardArea=yes\n\
         Convert.ComputerToHuman=NOSUCH\n\
         [AUTODEATH]\nStrength=100\nSpeed=4\nDefaultToGuardArea=yes\n\
         AutoDeath.Behavior=kill\n\
         [OPPOSITE]\nStrength=100\nSpeed=4\nDefaultToGuardArea=yes\n\
         Convert.HumanToComputer=HW\n\
         [DISCARD]\nStrength=100\nSpeed=4\nDefaultToGuardArea=yes\n\
         AttachEffect.AttachTypes=STICKY\n\
         [AttachEffectTypes]\n0=STICKY\n\
         [STICKY]\nDuration=100\nDiscardOn=ownerchange\n",
    ))
    .expect("convert owner rules")
}

fn world(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    for (name, side, human) in [
        ("Americans", 0, true),
        ("Russians", 1, false),
        ("French", 2, true),
    ] {
        let id = sim.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    sim
}

fn kind(sim: &Simulation, id: u64) -> String {
    sim.interner
        .resolve(sim.entities().get(id).unwrap().type_ref())
        .to_owned()
}

fn owner(sim: &Simulation, name: &str) -> crate::sim::intern::InternedId {
    sim.interner().get(name).expect("registered house")
}

/// `Ext/House/Hooks.cpp:203-300`: a human-to-computer change converts through
/// the old type's `Convert.HumanToComputer`; a same-kind change does not.
#[test]
fn a_human_to_computer_change_converts_the_foot() {
    let rules = rules();
    let mut sim = world(&rules);
    let unit = sim
        .spawn_object("HW", "Americans", 10, 10, 0, &rules)
        .expect("HW spawns");
    let ai = owner(&sim, "Russians");
    sim.change_owner_with_rules(unit, ai, &rules, None, &mut FrameEffects::empty());
    assert_eq!(kind(&sim, unit), "H2C");

    // Human to human keeps the type even with the key set.
    let rules = self::rules();
    let mut sim = world(&rules);
    let unit = sim
        .spawn_object("HW", "Americans", 10, 10, 0, &rules)
        .expect("HW spawns");
    let french = owner(&sim, "French");
    sim.change_owner_with_rules(unit, french, &rules, None, &mut FrameEffects::empty());
    assert_eq!(kind(&sim, unit), "HW");
}

/// A computer-to-human change converts through the old type's
/// `Convert.ComputerToHuman` and then runs `ChangeOwnerMissionFix`, which
/// queues `AreaGuard` because the old type sets `DefaultToGuardArea=yes`.
#[test]
fn a_computer_to_human_change_converts_and_fixes_the_mission() {
    let rules = rules();
    let mut sim = world(&rules);
    let unit = sim
        .spawn_object("C2H", "Russians", 10, 10, 0, &rules)
        .expect("C2H spawns");
    sim.substrate
        .entities
        .mission_mut(unit)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    let human = owner(&sim, "Americans");
    sim.change_owner_with_rules(unit, human, &rules, None, &mut FrameEffects::empty());
    assert_eq!(kind(&sim, unit), "HW");
    let mission = sim.substrate.entities.mission(unit).unwrap();
    let area_guard = MissionId::from_known(MissionType::AreaGuard);
    assert!(
        [mission.current(), mission.queued()].contains(&area_guard),
        "the mission fix queues AreaGuard: {:?}/{:?}",
        mission.current(),
        mission.queued()
    );
}

/// `Ext/House/Hooks.cpp:208-215, 280-291`: the owner-change arm is gated by
/// `AutoDeath.Behavior.isset() || AE.HasOwnerChangeDiscardables ||
/// Convert_HumanToComputer.Get() || Convert_ComputerToHuman.Get()`. Without
/// any of them a computer-to-human change neither converts nor runs
/// `ChangeOwnerMissionFix`; an unknown target name is not a resolved pointer.
#[test]
fn a_computer_to_human_change_without_the_outer_gate_keeps_the_mission() {
    for type_name in ["PLAIN", "UNKNOWN"] {
        let rules = rules();
        let mut sim = world(&rules);
        let unit = sim
            .spawn_object(type_name, "Russians", 10, 10, 0, &rules)
            .expect("ungated type spawns");
        sim.substrate
            .entities
            .mission_mut(unit)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
        let human = owner(&sim, "Americans");
        sim.change_owner_with_rules(unit, human, &rules, None, &mut FrameEffects::empty());
        let mission = sim.substrate.entities.mission(unit).unwrap();
        let area_guard = MissionId::from_known(MissionType::AreaGuard);
        assert!(
            ![mission.current(), mission.queued()].contains(&area_guard),
            "{type_name} must not run the mission fix without the gate"
        );
        assert_eq!(kind(&sim, unit), type_name);
    }
}

/// The outer gate is true when either `Convert.*` key resolves to a type,
/// `AutoDeath.Behavior=` is set, or an active attached effect carries
/// `DiscardOn=OwnerChange`; the mission fix then still runs even when the
/// direction's own target is absent.
#[test]
fn the_owner_change_gate_admits_convert_auto_death_and_active_owner_change_effect() {
    for (type_name, prime_effect) in [("AUTODEATH", false), ("OPPOSITE", false), ("DISCARD", true)]
    {
        let rules = rules();
        let mut sim = world(&rules);
        let unit = sim
            .spawn_object(type_name, "Russians", 10, 10, 0, &rules)
            .expect("gated type spawns");
        if prime_effect {
            sim.update_phobos_attach_effects(unit, &rules);
            let entity = sim.substrate.entities.get(unit).unwrap();
            assert!(
                entity
                    .phobos_attach_effects()
                    .instances()
                    .iter()
                    .any(|instance| { instance.is_active(instance.is_self_owned()) })
            );
        }
        sim.substrate
            .entities
            .mission_mut(unit)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
        let human = owner(&sim, "Americans");
        sim.change_owner_with_rules(unit, human, &rules, None, &mut FrameEffects::empty());
        let mission = sim.substrate.entities.mission(unit).unwrap();
        let area_guard = MissionId::from_known(MissionType::AreaGuard);
        assert!(
            [mission.current(), mission.queued()].contains(&area_guard),
            "{type_name} must pass the gate and queue AreaGuard"
        );
    }
}

/// `ChangeOwnerMissionFix` clears `ShouldScanForTarget` and all three
/// building-entry latches before its `ResourceGatherer` / link / mission
/// early returns.
#[test]
fn an_owner_change_clears_the_four_foot_latches_on_early_return() {
    let rules = rules();
    let mut sim = world(&rules);
    let miner = sim
        .spawn_object("MINER", "Russians", 10, 10, 0, &rules)
        .expect("MINER spawns");
    {
        let entity = sim.substrate.entities.get_mut(miner).unwrap();
        entity.seldom.building_entry.seek_absorber(true);
        entity.seldom.building_entry.seek_occupiable(true);
        entity
            .seldom
            .building_entry
            .set_nearest_occupiable_seek(true);
        entity
            .navigation
            .path_runtime_mut()
            .set_scold_latch_for_test(1);
    }
    let human = owner(&sim, "Americans");
    sim.change_owner_with_rules(miner, human, &rules, None, &mut FrameEffects::empty());
    let entity = sim.substrate.entities.get(miner).unwrap();
    assert!(!entity.seldom.building_entry.seeking());
    assert!(!entity.seldom.building_entry.should_enter_absorber());
    assert!(!entity.seldom.building_entry.should_enter_occupiable());
    assert!(
        !entity
            .seldom
            .building_entry
            .should_enter_nearest_occupiable()
    );
    assert_eq!(entity.navigation.path_runtime().scold_latch_raw(), 0);
}

/// The mission fix returns early for a `ResourceGatherer=` old type: the
/// conversion still happens, but no AreaGuard is queued.
#[test]
fn a_resource_gatherer_skips_the_mission_fix() {
    let rules = rules();
    let mut sim = world(&rules);
    let miner = sim
        .spawn_object("MINER", "Russians", 10, 10, 0, &rules)
        .expect("MINER spawns");
    sim.substrate
        .entities
        .mission_mut(miner)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Harvest), 0);
    let human = owner(&sim, "Americans");
    sim.change_owner_with_rules(miner, human, &rules, None, &mut FrameEffects::empty());
    assert_eq!(kind(&sim, miner), "HW");
    let mission = sim.substrate.entities.mission(miner).unwrap();
    assert!(
        ![mission.current(), mission.queued()]
            .contains(&MissionId::from_known(MissionType::AreaGuard)),
        "the resource gatherer skips the mission fix"
    );
}
