//! Ares 3.0 ParticleTypeExt `DamageRange` and AnimTypeExt
//! `SpawnsParticle.Range*` on the shared Gas system.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::world::Simulation;
use glam::IVec3;

fn rules(gas: &str) -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nArmor=light\n\
         [Animations]\n0=SPAWNER\n\
         [ParticleSystems]\n0=GasCloudSys\n[GasCloudSys]\nBehavesLike=Gas\n\
         [Particles]\n0=GASP\n\
         [GASP]\nBehavesLike=Gas\nMaxEC=100\nMaxDC=1\nDamage=5\nWarhead=WGAS\n{gas}\
         [Warheads]\n0=WGAS\n\
         [WGAS]\nCellSpread=2\nPercentAtMax=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
    let art = IniFile::from_str(
        "[SPAWNER]\nRate=900\nEnd=8\nSpawnsParticle=GASP\nNumParticles=3\n\
         SpawnsParticle.RangeMinimum=2\nSpawnsParticle.RangeMaximum=2\n",
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
        .process_with_fixed_art(&art)
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("SPAWNER", 8);
    rules.install_art_data(registry);
    rules
}

fn world(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x62C23D);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim
}

fn gas_particles(sim: &Simulation) -> Vec<IVec3> {
    let system = sim.particle_systems().gas_cloud_system().unwrap();
    let system = sim.particle_systems().get(system).unwrap();
    system.particles.iter().map(|p| p.coords()).collect()
}

/// ParticleClass_Update_Gas_DamageRange (100297C0, hook 0x62C23D): with
/// `DamageRange=1.5` the gas damages an object on the next cell, where the
/// original loop reaches only the particle's own cell.
#[test]
fn ares_gas_damage_range_reaches_the_next_cell() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("DamageRange=1.5\n");
    let mut sim = world(&rules);
    let target = sim
        .spawn_object("TARGET", "Russians", 13, 12, 0, &rules)
        .unwrap();
    let kind = rules.p_type_id_by_name("GASP").unwrap();
    sim.spawn_gas_particle(kind, IVec3::new(12 * 256 + 128, 12 * 256 + 128, 0), &rules)
        .unwrap();
    let system = sim.particle_systems().gas_cloud_system().unwrap();
    sim.substrate
        .particle_systems
        .get_mut(system)
        .unwrap()
        .particles[0]
        .damage_counter = 1;
    sim.session.set_binary_frame_for_test(1);
    super::system_ai::tick_particle_systems(&mut sim, &rules);
    assert!(sim.entities().get(target).unwrap().health.current() < 1000);
}

/// P1 62C2ED -> 1005DDB0 can cull a tree through 71B986 and 100546C0.
/// DamageRange's separate loop supplies no attacker at 1002A467.
#[test]
fn builtin_owned_gas_culls_a_tree_only_on_the_ordinary_cell_path() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::sim::{
        combat::{TargetKind, world_fire::FireVisit},
        world::FrameEffects,
    };

    let _ares = crate::rules::ares_switch::read_ares_way(false);
    for (has_owner, range, expected_health) in [(true, 0, 0), (false, 0, 25), (true, 1, 25)] {
        let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[General]\nTreeStrength=100\n[VehicleTypes]\n0=SOURCE\n[SOURCE]\nStrength=100\nPrimary=GUN\n\
             [GUN]\nDamage=0\nROF=1\nRange=10\nSpeed=100\nProjectile=INVIS\nWarhead=SHOT\n\
             UseFireParticles=yes\nAttachedParticleSystem=EmitterSys\n[INVIS]\nInviso=yes\nAG=yes\n\
             [TerrainTypes]\n0=TREE01\n[TREE01]\nStrength=100\nArmor=wood\nImmune=no\n\
             TemperateOccupationBits=7\n\
             [ParticleSystems]\n0=GasCloudSys\n1=EmitterSys\n[GasCloudSys]\nBehavesLike=Gas\n\
             [EmitterSys]\nBehavesLike=Fire\nHoldsWhat=GASP\nSpawnFrames=1\n\
             [Particles]\n0=GASP\n[GASP]\nBehavesLike=Gas\nMaxEC=100\nMaxDC=1\n\
             Damage=5\nWarhead=WGAS\nDamageRange={range}\n\
             [Warheads]\n0=WGAS\n1=SHOT\n[WGAS]\nWood=yes\nCulling=yes\nCulling.BelowHealth=35\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n[SHOT]\n"
        ));
        let rules = RuleSet::from_rules_layers(&RulesLayerStack::new(ini).with_ares_keys_off(true))
            .unwrap();
        assert!(!rules.ares());
        let mut sim = world(&rules);
        crate::sim::terrain_spawn::seed_terrain_animations(
            &mut sim,
            &[crate::map::overlay::TerrainObject {
                rx: 12,
                ry: 12,
                name: "TREE01".into(),
            }],
            &rules,
            false,
        );
        let tree = sim.terrain_objects.cell_index()[&(12, 12)];
        sim.terrain_objects
            .objects_mut_for_test()
            .get_mut(&tree)
            .unwrap()
            .set_health_for_test(30);
        let coords = sim.terrain_objects.get(tree).unwrap().world_coord();
        let coords = IVec3::new(coords.x, coords.y, coords.z);
        let kind = rules.p_type_id_by_name("GASP").unwrap();
        if has_owner {
            let firer = sim
                .spawn_object("SOURCE", "Americans", 8, 12, 64, &rules)
                .unwrap();
            sim.commit_fire_visit(
                FireVisit::Direct {
                    id: firer,
                    target: TargetKind::Cell(13, 12),
                    weapon_index: 0,
                },
                &rules,
                None,
                &mut FrameEffects::default(),
            );
            let system = sim
                .entities()
                .get(firer)
                .unwrap()
                .seldom
                .fire_particle_system
                .system()
                .expect("FireAt links the authored Fire system to its firer");
            super::system_ai::tick_particle_systems(&mut sim, &rules);
            let system = sim.substrate.particle_systems.get_mut(system).unwrap();
            assert_eq!(system.owner_entity, Some(firer));
            let [gas] = system.particles.as_mut_slice() else {
                panic!("AI_Fire should spawn its authored Gas particle");
            };
            assert_eq!(gas.type_id, kind);
            // Sample the owned particle once it reaches the tree's cell.
            // FireAt and AI_Fire already established its real owner and type.
            gas.coords = coords;
        } else {
            sim.spawn_gas_particle(kind, coords, &rules).unwrap();
        }
        sim.session.set_binary_frame_for_test(1);
        super::system_ai::tick_particle_systems(&mut sim, &rules);
        assert_eq!(
            sim.terrain_objects
                .get(tree)
                .map_or(0, |tree| tree.health()),
            expected_health,
            "owned={has_owner}, DamageRange={range}"
        );
    }
}

/// AnimClass_Expired_SpawnsParticle (1000AE40, hook 0x425002): with both
/// ranges at 2 cells, each SpawnsParticle particle lands 512 leptons from
/// the anim, where the original puts every one on the anim.
#[test]
fn ares_spawns_particle_range_spreads_the_particles() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("");
    let mut sim = world(&rules);
    let center = IVec3::new(20 * 256 + 128, 20 * 256 + 128, 0);
    let world = AnimWorldCoord {
        x: center.x,
        y: center.y,
        z: center.z,
    };
    let (rx, ry, sx, sy, z) = world.to_cell_sub_z();
    let kind = sim.interner.intern("SPAWNER");
    sim.spawn_anim_at_world(
        &rules,
        AnimClassSpawnDescriptor::new(kind, rx, ry, sx, sy, z),
        world,
    )
    .unwrap();
    for _ in 0..8 {
        if sim
            .particle_systems()
            .gas_cloud_system()
            .is_some_and(|_| !gas_particles(&sim).is_empty())
        {
            break;
        }
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 22);
    }
    let particles = gas_particles(&sim);
    assert_eq!(particles.len(), 3);
    for at in particles {
        let d = (at - center).truncate().as_vec2().length();
        // The Gas AI may already have drifted them a little.
        assert!((448.0..=576.0).contains(&d), "{at} is {d} from {center}");
    }
}
