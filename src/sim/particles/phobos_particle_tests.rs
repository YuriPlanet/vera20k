//! Phobos `AdjustTargetCoordsOnRotation` on a Fire particle system.
//!
//! `ParticleSystemClass::AI_Fire @ 0x0062F9A0` reaches the sweep block at
//! `0x0062FA41` only when the owner's body is rotating. The hook skips to
//! `0x0062FBAF`, so the system keeps its location and aim, and the block's
//! "aim swung" byte stays clear.

use super::fire::{FireHit, FireWorld, OwnerFacts, OwnerSweep};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::Simulation;
use glam::IVec3;

/// The owner is alive and turning toward `(0x400, 0, 0)`; its FLH is
/// `(0x10, 0x20, 0)`, distinct from both the system and its aim.
struct SweepWorld;

impl FireWorld for SweepWorld {
    fn owner(
        &mut self,
        _: &EntityStore,
        _: &VoxelAnimStore,
        _: &StringInterner,
        _: &TerrainObjectStore,
        _: Option<&ResolvedTerrainGrid>,
        _: u32,
        _: &RuleSet,
        _: Option<u64>,
    ) -> Option<OwnerFacts> {
        Some(OwnerFacts {
            alive: true,
            sweep: Some(OwnerSweep {
                target: IVec3::new(0x400, 0, 0),
                location: IVec3::ZERO,
                facing: 0,
                flh: IVec3::new(0x10, 0x20, 0),
            }),
        })
    }

    fn receive_damage(&mut self, _: &mut Simulation, _: &RuleSet, _: FireHit) {}
}

fn rules(rotation_key: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[Particles]\n0=FireP\n\
         [ParticleSystems]\n0=FireSys\n\
         [FireP]\nBehavesLike=Fire\nMaxEC=64\n\
         [FireSys]\nBehavesLike=Fire\nHoldsWhat=FireP\n\
         SpawnFrames=100\nLifetime=-1\n{rotation_key}"
    ));
    RuleSet::from_ini(&ini).expect("Fire particle rules")
}

/// Frame 3 is not a `SpawnFrames=100` spawn, so the only birth comes from the
/// sweep block's every-third-frame cadence.
fn tick(rotation_key: &str) -> (IVec3, IVec3, usize) {
    let rules = rules(rotation_key);
    let mut sim = Simulation::with_seed(7);
    let id = spawn_particle_system(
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
        rules.ps_type_id_by_name("FireSys").expect("FireSys"),
        IVec3::ZERO,
        None,
        None,
        IVec3::new(100, 0, 0),
        None,
        &rules,
    )
    .expect("spawn the Fire system");
    sim.session.set_binary_frame_for_test(3);
    super::fire::tick_system_with(&mut sim, &rules, id, &mut SweepWorld);
    let sys = sim.particle_systems().get(id).expect("system stays live");
    (sys.coords, sys.target_coords, sys.particles().len())
}

#[test]
fn rotation_adjustment_moves_the_system_to_its_owner_flh_and_spawns() {
    let (coords, target, particles) = tick("");
    assert_eq!(coords, IVec3::new(0x10, 0x20, 0));
    assert_ne!(target, IVec3::new(100, 0, 0));
    assert_eq!(particles, 1, "the swung aim gives its third-frame spawn");
}

#[test]
fn disabling_the_adjustment_keeps_the_last_location_aim_and_cadence() {
    let (coords, target, particles) = tick("AdjustTargetCoordsOnRotation=no\n");
    assert_eq!(coords, IVec3::ZERO);
    assert_eq!(target, IVec3::new(100, 0, 0));
    assert_eq!(
        particles, 0,
        "the skipped block does not mark the aim swung"
    );
}
