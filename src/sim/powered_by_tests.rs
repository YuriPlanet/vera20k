//! Ares PoweredBy=: PoweredUnitClass::Update1006A6F0 through the actual
//! Techno AI head, its EnableEMPEffect2/DisableEMPEffect2 transitions, the
//! ValidateThings invalidation and the Unit spark veto (hook736135).

use super::*;
use crate::sim::world::ObjectAiCtx;
use crate::sim::world::building_operational_state;
use crate::sim::world::intern_rule_type_ids;

fn scene(owner: &str) -> (Simulation, RuleSet, u64, u64) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[BuildingTypes]\n0=PWR\n[VehicleTypes]\n0=DRONE\n\
         [PWR]\nStrength=500\nPower=100\n\
         [DRONE]\nStrength=100\nSpeed=4\nPoweredBy=PWR\nPoweredUnit=yes\nVoiceSelectDeactivated=OfflineVoice\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n",
    );
    let rules = RuleSet::from_ini_with_sounds_for_test(&ini, &["OfflineVoice"]).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 23);
    intern_rule_type_ids(&mut sim.interner, &rules);
    let pwr = sim.spawn_object("PWR", owner, 4, 4, 0, &rules).unwrap();
    let drone = sim.spawn_object("DRONE", owner, 14, 14, 0, &rules).unwrap();
    sim.resolve_type_handles(&rules);
    (sim, rules, pwr, drone)
}

fn visit(sim: &mut Simulation, rules: &RuleSet, id: u64, frame: u32) {
    sim.session.set_binary_frame_for_test(frame);
    sim.object_ai_visit_one(id, Some(rules), &mut ObjectAiCtx::default());
}

#[test]
fn ares_powered_by_scans_every_fifteen_frames_and_toggles_through_the_shared_owners() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, pwr, drone) = scene("Russians");
    // ValidateThings100677B0: PoweredBy replaces the stock PoweredUnit flag.
    assert!(!rules.object("DRONE").unwrap().powered_unit);
    assert_eq!(
        building_operational_state(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            pwr,
            &rules
        ),
        Some(true)
    );
    visit(&mut sim, &rules, drone, 15);
    let state = sim
        .substrate
        .entities
        .get(drone)
        .unwrap()
        .seldom
        .ares
        .powered_by
        .unwrap();
    assert_eq!((state.last_scan(), state.powered()), (15, true));

    sim.substrate
        .entities
        .get_mut(pwr)
        .unwrap()
        .set_building_online_for_test(false);
    visit(&mut sim, &rules, drone, 29);
    assert!(
        !sim.substrate
            .entities
            .get(drone)
            .unwrap()
            .deactivated
            .is_offline(),
        "fourteen frames after the last scan nothing is asked"
    );
    visit(&mut sim, &rules, drone, 30);
    let entity = sim.substrate.entities.get(drone).unwrap();
    assert!(entity.deactivated.is_offline());
    assert!(!entity.seldom.ares.powered_by.unwrap().powered());
    assert!(!ares_is_powered(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        drone,
        &rules
    ));
    assert_eq!(
        entity.mission.current().known(),
        Some(MissionType::Sleep),
        "EnableEMPEffect2 queues and commences Sleep for a Foot"
    );

    sim.substrate
        .entities
        .get_mut(pwr)
        .unwrap()
        .set_building_online_for_test(true);
    visit(&mut sim, &rules, drone, 45);
    let entity = sim.substrate.entities.get(drone).unwrap();
    assert!(!entity.deactivated.is_offline());
    assert_eq!(
        entity.mission.queued().known(),
        Some(MissionType::Hunt),
        "DisableEMPEffect2 sends a computer house's unit hunting"
    );
}
