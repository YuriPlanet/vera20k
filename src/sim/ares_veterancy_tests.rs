//! Ares UpdateVeterancy10046AF0 and RegisterDestruction_Veterancy1004EEF0
//! through the AI promotion sample and the kill record.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::combat::veterancy::LEVEL_VETERAN;
use crate::sim::combat::{KillCallback, KillSource};
use crate::sim::world::{SimSoundEvent, Simulation, UninitContext};
use crate::util::native_x87::NativeF32Bits;

fn rules(body: &str) -> RuleSet {
    let ini: IniFile = clear_ground_ini(&format!(
        "[General]\nVeteranRatio=3.0\nVeteranCap=2\n[Countries]\n0=Americans\n1=Russians\n{body}"
    ));
    RuleSet::from_ini(&ini).expect("fixture rules")
}

fn promotions(sim: &mut Simulation) -> usize {
    sim.take_sound_events_for_test()
        .iter()
        .filter(|event| matches!(event, SimSoundEvent::UnitPromoted { .. }))
        .count()
}

fn board(sim: &mut Simulation, transport: u64, passengers: Vec<u64>) {
    sim.substrate
        .entities
        .get_mut(transport)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap()
        .set_passengers_for_test(passengers);
}

/// An elite IFV with Experience.PromotePassengers passes the kill to its
/// trainable gunner, times Experience.PassengerModifier, and the gunner,
/// which never reaches its own AI sample, is promoted at once, without flash.
#[test]
fn elite_ifv_kill_promotes_its_gunner_immediately() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(
        "[VehicleTypes]\n0=IFV\n[InfantryTypes]\n0=E1\n1=VICTIM\n\
         [IFV]\nStrength=100\nSpeed=4\nCost=900\nGunner=yes\nPassengers=1\n\
         Experience.PromotePassengers=yes\nExperience.PassengerModifier=200%\n\
         [E1]\nStrength=100\nSpeed=4\nCost=100\n\
         [VICTIM]\nStrength=100\nSpeed=4\nCost=150\n",
    );
    let mut sim = rival_arena(&rules, 11);
    let ifv = sim
        .spawn_object("IFV", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let gunner = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let victim = sim
        .spawn_object("VICTIM", "Russians", 14, 10, 0, &rules)
        .unwrap();
    sim.object_ai_stage(Some(&rules));
    board(&mut sim, ifv, vec![gunner]);
    sim.substrate
        .entities
        .get_mut(ifv)
        .unwrap()
        .veterancy
        .set_elite();
    let _ = promotions(&mut sim);
    sim.record_the_kill(
        victim,
        KillSource::Techno(Some(ifv)),
        KillCallback::Terminal,
        UninitContext::new(&rules),
    );
    // 150 x 200% over 100 x VeteranRatio 3 is exactly one rank.
    let gunner_id = gunner;
    let gunner = sim.substrate.entities.get(gunner_id).unwrap();
    assert_eq!(gunner.veterancy.raw(), NativeF32Bits::ONE);
    assert_eq!(gunner.veterancy.rank_cache(), LEVEL_VETERAN);
    assert_eq!(
        sim.substrate.entities.flashing(gunner_id).unwrap().frames(),
        0
    );
    let ifv = sim.substrate.entities.get(ifv).unwrap();
    assert_eq!(f32::from_bits(ifv.veterancy.raw().bits()), 2.0);
    assert_eq!(promotions(&mut sim), 1);
}
