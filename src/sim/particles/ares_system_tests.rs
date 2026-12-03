//! Ares ParticleSystemExt through the production system AI. The expected
//! Scenario draws replay the order the DLL takes them in (UpdateSpark
//! `10028370`, UpdateRailgun `10026E70`, UpdateSmoke `10027950` and its
//! movement `100280D0`, the colour step `10026D30`).

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::world::UninitContext;
use crate::sim::world::clone_scenario_rng;

fn rules(ini: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(ini)).expect("particle rules parse")
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, name: &str, at: IVec3, target: IVec3) -> u64 {
    spawn_particle_system(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.resolved_terrain.as_ref(),
        sim.map.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        rules.ps_type_id_by_name(name).unwrap(),
        at,
        None,
        None,
        target,
        None,
        rules,
    )
    .expect("system spawns")
}

fn tick(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    assert!(super::super::system_ai::tick_particle_system(
        sim,
        rules,
        id,
        UninitContext::new(rules),
    ));
}

fn ext(sim: &Simulation, id: u64) -> &AresParticleSystemExt {
    sim.particle_systems()
        .get(id)
        .unwrap()
        .ares()
        .expect("Ares simulates the system")
}

/// Smoke spawns one record near the system each period (two offset draws and
/// a lifetime draw), rising at no less than 2; on odd frames each record
/// first takes the 1-in-4 drift draws.
#[test]
fn smoke_spawns_and_drifts_with_ares_draws() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(
        "[ParticleSystems]\n0=Smokes\n[Smokes]\nBehavesLike=Smoke\nHoldsWhat=Puff\n\
         SpawnFrames=1\nSpawnRadius=8\nSpawnCutoff=100\n\
         [Particles]\n0=Puff\n[Puff]\nBehavesLike=Smoke\nMaxEC=40\nVelocity=1.0\n\
         StartStateAI=2\nEndStateAI=9\nTranslucency=25\n",
    );
    let mut sim = Simulation::with_seed(47);
    let at = IVec3::new(1000, 2000, 300);
    let id = spawn(&mut sim, &rules, "Smokes", at, IVec3::ZERO);
    assert_eq!(ext(&sim, id).mode(), AresSystemMode::Smoke);
    let unique_id = sim.particle_systems().get(id).unwrap().native_unique_id();
    let mut expected = clone_scenario_rng(&sim.scenario_rng);

    sim.session.set_binary_frame_for_test(2);
    tick(&mut sim, &rules, id);

    let x = at.x + expected.next_range_i32_inclusive(-9, 9);
    let y = at.y + expected.next_range_i32_inclusive(-9, 9);
    let lifetime = expected.next_range_i32_inclusive(0, 40) + 40;
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    let smoke = &ext(&sim, id).smoke()[0];
    assert_eq!(smoke.location(), IVec3::new(x, y, at.z + 10));
    assert_eq!(smoke.rise_speed(), TWO_F32);
    assert_eq!(smoke.phase(), unique_id + 1);
    assert_eq!(smoke.state(), 2);
    assert_eq!(smoke.lifetime(), lifetime);
    // SpawnFrames 1.0 is above the default SpawnTranslucencyCutoff 0.
    assert_eq!(smoke.translucency(), 50);

    sim.session.set_binary_frame_for_test(3);
    tick(&mut sim, &rules, id);

    let mut drift = [0, 0];
    if expected.next_range_i32_inclusive(0, 3) == 0 {
        let delta = expected.next_range_i32_inclusive(-1, 1);
        let axis = usize::from(expected.next_range_i32_inclusive(0, 1) == 0);
        drift[axis] += delta;
    }
    expected.next_range_i32_inclusive(-9, 9);
    expected.next_range_i32_inclusive(-9, 9);
    expected.next_range_i32_inclusive(0, 40);
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    let records = ext(&sim, id).smoke();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].drift(), drift);
    assert_eq!(
        records[0].location(),
        IVec3::new(x + drift[0], y + drift[1], at.z + 12)
    );
    assert_eq!(records[0].lifetime(), lifetime - 1);
    assert_eq!(records[1].phase(), unique_id + 2);
}
