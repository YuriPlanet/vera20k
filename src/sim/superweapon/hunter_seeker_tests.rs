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
