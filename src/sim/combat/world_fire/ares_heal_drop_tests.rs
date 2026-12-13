use super::*;
use crate::rules::ini_parser::IniFile;

#[test]
fn ares_healer_keeps_any_damaged_techno_target() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=MEDIC\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=MTNK\n\n\
         [MEDIC]\nStrength=125\nPrimary=Mend\n\n\
         [MTNK]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         Strength=300\nArmor=heavy\nSpeed=6\nSight=10\n\n\
         [Mend]\nDamage=-50\nROF=50\nRange=6\nWarhead=AP\n\n\
         [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
    ))
    .expect("healer rules parse");
    let mut world = Simulation::new();
    crate::sim::world::intern_rule_type_ids(&mut world.interner, &rules);
    world.resolve_type_handles(&rules);
    let tank = world
        .spawn_object("MTNK", "Americans", 5, 5, 0, &rules)
        .expect("a vehicle target");
    let mend = rules.weapon("Mend");
    let drops = |world: &Simulation| {
        heal_weapon_drops_target(
            &world.substrate.entities,
            &world.interner,
            &rules,
            mend,
            TargetKind::Entity(tank),
            EntityCategory::Infantry,
        )
    };
    let health = |world: &mut Simulation, value| {
        world
            .substrate
            .entities
            .health_mut_for_test(tank)
            .unwrap()
            .set_for_test(value)
    };
    health(&mut world, 100);
    assert!(!drops(&world), "a damaged vehicle stays the target");
    health(&mut world, 300);
    assert!(drops(&world), "a healthy one goes");
}
