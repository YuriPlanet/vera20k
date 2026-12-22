//! Small synthetic scenes through ordered rules, Fire_SW and normal Put.
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::world::intern_rule_type_ids;

fn scene() -> (RuleSet, Simulation, InternedId, InternedId) {
    scene_with_late_rules("[IGNORED]\nHunterSeeker.Ignore=?invalid\n")
}

fn scene_with_late_rules(extra: &str) -> (RuleSet, Simulation, InternedId, InternedId) {
    scene_with(extra, "[LAUNCHER]\nFoundation=1x1\n")
}

fn scene_with(extra: &str, art: &str) -> (RuleSet, Simulation, InternedId, InternedId) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(concat!(
        "[Countries]\n0=Americans\n1=Russians\n[Sides]\nAllied=Americans\nSoviet=Russians\n",
        "[Allied]\nHunterSeeker=HUNTER\n[SpecialWeapons]\nHSBuilding=LAUNCHER\n",
        "[VehicleTypes]\n0=HUNTER\n1=FLYER\n2=IGNORED\n3=TARGET\n4=HARV\n",
        "[BuildingTypes]\n0=LAUNCHER\n[LAUNCHER]\nStrength=500\n",
        "[HUNTER]\nStrength=1\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n",
        "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        "[FLYER]\nStrength=100\nSpeed=5\nSpeedType=Winged\nMovementZone=Fly\n",
        "Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n",
        "[IGNORED]\nStrength=100\nHunterSeeker.Ignore=yes\n",
        "[TARGET]\nStrength=100\n[HARV]\nStrength=100\nHarvester=yes\n",
        "[SuperWeaponTypes]\n0=Seek\n[Seek]\nType=HunterSeeker\nIsPowered=no\n",
        "HunterSeeker.Type=HUNTER\nAction=Custom\nMoney.Amount=-50\n"
    ));
    let mut layers = RulesLayerStack::new(ini);
    // Unknown scalar pointers retain the earlier value; an explicit none clears
    // it, selecting the side fallback. Missing SW buildings use HSBuilding.
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Seek]\nHunterSeeker.Type=<none>\nSW.MaxCount=1\n"),
    );
    layers.push(RulesLayerKind::Scenario, IniFile::from_str(extra));
    let processed = layers
        .process_with_fixed_art(&IniFile::from_str(art))
        .unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.get("Americans").unwrap();
    let sw_type = sim.interner.get("Seek").unwrap();
    let mut instance = SuperWeaponInstance::new(sw_type, owner, 0);
    instance.is_active = true;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw_type, instance);
    (rules, sim, owner, sw_type)
}

#[test]
fn hunter_seeker_is_not_admitted_without_ares() {
    let (rules, mut sim, owner, sw_type) = scene();
    assert_eq!(
        rules.super_weapon("Seek").unwrap().kind,
        SuperWeaponKind::NoEffect
    );
    assert!(rules.super_weapon("Seek").unwrap().hunter_seeker.is_none());
    // Also refuse a forged extension record before charge, RNG or wallet writes.
    let mut rules = rules;
    rules.super_weapons.get_mut("Seek").unwrap().kind = SuperWeaponKind::HunterSeeker;
    let before = sim.state_hash();
    assert!(!sim.fire_super_weapon(
        &rules,
        owner,
        sw_type,
        (0, 0),
        None,
        &mut FrameEffects::default(),
        false
    ));
    assert_eq!(sim.state_hash(), before);
}

#[test]
fn hunter_seeker_vehicle_takes_off_after_locking_on() {
    check_hunter_launch(false);
}

#[test]
fn hunter_seeker_vehicle_waits_for_a_late_target_and_strikes_on_exit() {
    check_hunter_launch(true);
}

fn check_hunter_launch(late: bool) {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (rules, mut sim, owner, sw_type) = scene_with_late_rules(
        "[General]\nAres=yes\nHunterSeekerAscentSpeed=80\n\
         HunterSeekerEmergeSpeed=6\nHunterSeekerDescentSpeed=6\n\
         HunterSeekerDetonateProximity=150\nHunterSeekerDescendProximity=700\n\
         [Seek]\nHunterSeeker.Type=FLYER\nHunterSeeker.Buildings=LAUNCHER\nMoney.Amount=0\n\
         [FLYER]\nHunterSeeker=yes\nFlightLevel=400\nSpeed=28\nSelectable=no\n\
         Primary=DroneStrike\n[DroneStrike]\nDamage=200\nROF=20\nRange=3\nWarhead=DroneWH\n\
         [DroneWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    sim.spawn_object("LAUNCHER", "Americans", 8, 10, 0, &rules)
        .unwrap();
    let spawn_prey = |sim: &mut Simulation| {
        sim.spawn_object("TARGET", "Russians", 25, 10, 0, &rules)
            .unwrap()
    };
    let initial = (!late).then(|| spawn_prey(&mut sim));
    assert!(sim.fire_super_weapon(
        &rules,
        owner,
        sw_type,
        (0, 0),
        None,
        &mut FrameEffects::default(),
        false
    ));
    let id = sim
        .substrate
        .entities
        .values_sorted()
        .find(|e| sim.interner.resolve(e.type_ref()) == "FLYER")
        .unwrap()
        .stable_id();
    let position = |sim: &Simulation| {
        crate::sim::movement::ground_pose::object_get_coords(
            sim.substrate.entities.get(id).unwrap(),
            sim.substrate.entities.on_bridge(id),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    let start = position(&sim);
    assert!(sim.interner.get("DroneWH").is_none());
    let step = |sim: &mut Simulation| {
        sim.tick_air_movement_with_cell_lists_one(id, &rules, None, &mut FrameEffects::default())
            .unwrap();
    };
    let prey = initial.unwrap_or_else(|| {
        step(&mut sim);
        assert_eq!(sim.substrate.entities.attack_target_of(id), None);
        assert_eq!(position(&sim), start);
        spawn_prey(&mut sim)
    });
    step(&mut sim);
    assert_eq!(
        sim.substrate.entities.attack_target_of(id),
        Some(crate::sim::combat::TargetKind::Entity(prey))
    );
    assert_eq!(position(&sim).z - start.z, 6);
    for _ in 1..40 {
        step(&mut sim);
    }
    let after = position(&sim);
    assert_eq!(after.z - start.z, 400);
    assert!(after.x > start.x, "{start:?} -> {after:?}");
    let alive = |sim: &Simulation, victim| {
        sim.substrate
            .entities
            .get_with_core(victim)
            .is_some_and(|(_, core)| core.is_alive())
    };
    if late {
        // Exercise the alternative off-map hit before any other weapon
        // has needed this warhead. Only the target takes the parting hit.
        crate::sim::hunter_seeker::ares_hunter_seeker_parting_strike(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &mut sim.interner,
            id,
            &rules,
        );
        sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
        assert!(alive(&sim, id));
        assert!(!alive(&sim, prey));
        return;
    }
    for _ in 40..100 {
        if !alive(&sim, id) {
            break;
        }
        step(&mut sim);
    }
    assert!(sim.interner.get("DroneWH").is_some());
    assert!(!alive(&sim, id));
    assert!(!alive(&sim, prey));
}
