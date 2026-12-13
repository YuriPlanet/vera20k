use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{NativeRulesRegistryState, RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;

fn art() -> IniFile {
    IniFile::from_str(
        "[CARRIER]\nVoxel=yes\nWeapon1FLH=0,0,11\nWeapon19FLH=$0 ,0,49h\nEliteWeapon19FLH=0,0,99\nWeapon20FLH=0,0,80\n[NEW]\nVoxel=yes\n",
    )
}

fn fixture(patches: &[&str]) -> (RuleSet, NativeRulesRegistryState) {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=CARRIER\n[CARRIER]\nGunner=yes\nTurret=yes\nTurretCount=20\nWeaponCount=20\n\
         Weapon1=BASE\nWeapon19=EXTENDED\nEliteWeapon19=ELITE\nWeapon20=TAIL\n\
         RepairTurretWeapon=18\nRepairTurretIndex=3\nWeaponTurretIndex19=18\nWeaponTurretIndex20=19\n\
         WeaponUIName1=Name:First\nWeaponUIName19=Name:Extended\nWeaponUIName20=Name:Last\n\
         [BASE]\nDamage=1\n[EXTENDED]\nDamage=2\n[ELITE]\nDamage=3\n[TAIL]\nDamage=4\n",
    ));
    for patch in patches {
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(patch));
    }
    let processed = layers.process_with_fixed_art(&art()).unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art()));
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    (rules, trace.into_registry_state_discarding_events())
}

#[test]
fn extended_ifv_selects_weapon_model_and_normal_elite_muzzle() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    // Ares10040020/1003DBC0 -> SwitchGunner10042480 -> GetFLH6F3AD0.
    let (rules, _) = fixture(&[]);
    let object = rules.object("CARRIER").unwrap();
    assert!(object.gunner);
    let mut actor =
        crate::sim::game_entity::GameEntity::test_default(1, "CARRIER", "Americans", 10, 10);
    actor.set_gunner_weapon(18, object, rules.ares());
    assert_eq!(
        (actor.current_weapon_number(), actor.current_turret_index()),
        (18, 18)
    );
    let world = crate::sim::world::Simulation::new();
    let mut source = crate::sim::combat::fire_coord::FireSource::of_entity(
        &actor,
        crate::sim::movement::FacingClass::default(),
        None,
    );
    for (rank, name, height) in [(0, "EXTENDED", 73), (200, "ELITE", 99)] {
        source.veterancy = rank;
        assert_eq!(
            crate::sim::combat::combat_weapon::weapon_for_index(object, rank, 18)
                .and_then(|record| record.weapon_id)
                .unwrap(),
            name
        );
        let fire = crate::sim::combat::fire_coord::fire_coordinate(
            world.entities(),
            world.interner(),
            world.terrain_objects(),
            world.resolved_terrain(),
            world.session().binary_frame(),
            &rules,
            &source,
            object,
            18,
            0,
            Default::default(),
        );
        assert_eq!(fire.coord.z - fire.source_z, height);
    }
    assert_eq!(
        object.gunner_turrets.weapon_ui_name(18),
        Some("Name:Extended")
    );
    actor.set_gunner_weapon(20, object, rules.ares());
    assert_eq!(actor.current_weapon_number(), 0);
}
