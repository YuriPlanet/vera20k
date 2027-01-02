//! Phobos `UnitExt::DepletedAmmoActions` cancellation of an airborne simple
//! deployer's Jumpjet landing.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::jumpjet_movement::jumpjet_flight::{STATE_ASCEND, STATE_DESCEND};

#[test]
fn cancelling_auto_deploy_sets_an_airborne_simple_deployer_jumpjet_ascending() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nPhobos=yes\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [VehicleTypes]\n0=ADEP\n\
             [ADEP]\nStrength=300\nSpeed=6\nAmmo=5\nInitialAmmo=1\nReload=100\n\
             IsSimpleDeployer=yes\nDeployToLand=yes\n\
             Ammo.AutoDeployMinimumAmount=2\nAmmo.AutoDeployMaximumAmount=2\n\
             Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
             [Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n",
        ),
        &IniFile::from_str(""),
    )
    .unwrap();
    let mut sim = Simulation::with_seed(0);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("ADEP", "Russians", 10, 10, 64, &rules)
        .unwrap();
    let frame = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(id, MissionId::from_known(MissionType::Unload), frame)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .request_landing_for_deploy();
    sim.with_jumpjet_process(id, |jet, _| {
        *jet = jet
            .clone()
            .with_phase_for_test(STATE_DESCEND)
            .with_moving_for_test(true);
    })
    .expect("spawned Jumpjet has its runtime");

    unit_depleted_ammo_actions(&mut sim, id, &rules, &mut FrameEffects::default());

    let entity = sim.substrate.entities.get(id).unwrap();
    let jet = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.jumpjet_runtime())
        .expect("Jumpjet runtime retained");
    assert_eq!(jet.phase(), STATE_ASCEND);
    assert_eq!(jet.flight().target_height(), jet.params().height());
}
