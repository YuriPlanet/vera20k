//! Installed Ares TechnoClass_Update1004B320, through the ordinary AI host.
use super::*;
use crate::rules::terrain_rules::LandType;
use crate::sim::world::sim_construction::take_looks;

#[test]
fn surface_conversion_ai_handles_water_beach_bridge_and_land_in_place() {
    for ares in [false, true] {
        let _scope = crate::rules::ares_switch::read_ares_way(ares);
        check_surface_conversion(ares);
    }
}

fn check_surface_conversion(ares: bool) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=LAND\n1=WATER\n\
         [LAND]\nStrength=100\nSpeed=5\nSpeedType=Hover\nMovementZone=Amphibious\n\
         Convert.Water=WATER\nLocomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n\
         [WATER]\nStrength=200\nSpeed=5\nSpeedType=Hover\nMovementZone=Amphibious\n\
         Convert.Land=LAND\nConvert.Water=WATER\n\
         AttachEffect.Duration=30\nAttachEffect.InitialDelay=2\nAttachEffect.FirepowerMultiplier=3\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert_eq!(rules.ares(), ares);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 29);
    let id = sim
        .spawn_object("LAND", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let owner = sim.entities().get(id).unwrap().owner();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .power_off();
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(10, 10)
        .unwrap()
        .land_type = LandType::Water.as_index();
    sim.take_lifecycle_outputs_for_test();
    take_looks(&mut sim.substrate.entities, &mut sim.substrate.anims);
    // The new descriptor reaches attached effects in the same AI head.
    for frame in 100..103 {
        sim.session.set_binary_frame_for_test(frame);
        sim.object_ai_stage(Some(&rules));
    }
    let (actor, actor_core) = sim.entities().get_with_core(id).unwrap();
    assert_eq!(
        sim.interner.resolve(actor.type_ref()),
        if rules.ares() { "WATER" } else { "LAND" }
    );
    assert_eq!(
        actor_core.health().current(),
        if rules.ares() { 200 } else { 100 }
    );
    assert_eq!(actor.owner(), owner);
    assert_eq!(sim.entities().len(), 1);
    assert!(!actor.locomotor.as_ref().unwrap().is_powered());
    if rules.ares() {
        assert_eq!(
            actor.firepower_multiplier(),
            crate::util::native_x87::NativeF64Bits::from_bits(3.0_f64.to_bits())
        );
        // The atlas check learns of the new model.
        assert_eq!(
            take_looks(&mut sim.substrate.entities, &mut sim.substrate.anims).entities,
            crate::sim::Touched::Ids(vec![id])
        );
        // A self pointer must not call ConvertTechno again and overwrite
        // the existing damage reservation with actual health.
        sim.substrate
            .entities
            .estimated_health_mut_for_test(id)
            .unwrap()
            .reset(7);
        sim.session.set_binary_frame_for_test(104); // no stock recovery pulse
        sim.object_ai_stage(Some(&rules));
        assert_eq!(sim.entities().estimated_health(id).unwrap().get(), 7);
    }
    // OnBridge overrides the water beneath; Beach is water off the bridge.
    // Finish on actual land, exercising the reverse binding once more.
    for (land, bridge, expected) in [
        (LandType::Water, true, "LAND"),
        (LandType::Beach, false, "WATER"),
        (LandType::Clear, false, "LAND"),
    ] {
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .set_on_bridge_for_test(bridge);
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(10, 10)
            .unwrap()
            .land_type = land.as_index();
        sim.object_ai_stage(Some(&rules));
        let actor = sim.entities().get(id).unwrap();
        assert_eq!(
            sim.interner.resolve(actor.type_ref()),
            if rules.ares() { expected } else { "LAND" }
        );
        assert_eq!(actor.owner(), owner);
        assert!(!actor.locomotor.as_ref().unwrap().is_powered());
        assert_eq!(sim.entities().len(), 1);
    }
}
