//! Projectiles from shot to impact: inviso detonations and their RNG,
//! persistent projectiles, launch coords and speeds, vertical bombs, special
//! arms, clusters and rockers.

use super::*;
use crate::sim::world::effective_shared_cell_dummy;

/// A SHOOTER whose `Range=10` GUN fires TESTPROJ, with `projectile` and
/// `warhead` keys, at a TARGET.
#[cfg(not(feature = "phobos"))]
fn shooter_rules(projectile: &str, warhead: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "\
[Animations]\n0=PIFF\n\
[InfantryTypes]\n\n\
[VehicleTypes]\n0=SHOOTER\n1=TARGET\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[SHOOTER]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=GUN\n\n\
[TARGET]\nStrength=500\nArmor=heavy\nSpeed=6\n\n\
[GUN]\nDamage=10\nROF=20\nRange=10\nProjectile=TESTPROJ\nWarhead=TESTWH\n\n\
[TESTPROJ]\n{projectile}\n\
[TESTWH]\n{warhead}\
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .expect("shooter test rules should parse")
}

fn persistent_projectile_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\n[VehicleTypes]\n0=SHOOTER\n1=TARGET\n\n[AircraftTypes]\n\n[BuildingTypes]\n\n[SHOOTER]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=GUN\n\n[TARGET]\nStrength=500\nArmor=heavy\nSpeed=6\n\n[GUN]\nDamage=10\nROF=20\nRange=10\nSpeed=128\nProjectile=TESTPROJ\nWarhead=TESTWH\n\n[TESTPROJ]\nInviso=no\nImage=TESTBULLET\n\n[TESTWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("persistent projectile rules should parse")
}

#[test]
fn fire_admission_preserves_flat_projectile_layer_through_save_and_retirement() {
    use crate::sim::world::display_layers::DisplayLayer;
    for flat in [false, true] {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[VehicleTypes]\n0=SHOOTER\n1=TARGET\n\
                [SHOOTER]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=GUN\n\
                [TARGET]\nStrength=500\nArmor=heavy\nSpeed=6\n\
                [GUN]\nDamage=10\nROF=20\nRange=10\nSpeed=128\nProjectile=TESTPROJ\nWarhead=TESTWH\n\
                [TESTPROJ]\nImage=SHOT\nROT=0\nArcing=yes\n\
                [TESTWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"),
            &IniFile::from_str(&format!("[SHOT]\nFlat={}\n", if flat { "yes" } else { "no" })),
        ).unwrap();
        assert_eq!(rules.projectile("TESTPROJ").unwrap().flat, flat);
        let mut entities = EntityStore::new();
        insert_live(&mut entities, make_entity(1, "SHOOTER", 5, 5, 300));
        insert_live(&mut entities, make_entity(2, "TARGET", 8, 5, 500));
        let mut interner = test_interner();
        install_entity_attack_target_for_test(&mut entities, 1, 2);
        align_attackers_to_targets(&mut entities);
        let fire = tick(&mut entities, &rules, &mut interner, 0, &mut SimRng::new(1));
        assert_eq!(fire.projectile_spawns.len(), 1);
        assert_eq!(fire.projectile_spawns[0].flat, flat);
        let mut sim = crate::sim::world::Simulation::new();
        sim.interner = interner;
        // Preserve the real firer and target identities across the save.
        assert_eq!(sim.substrate.allocate_stable_id(), 1);
        assert_eq!(sim.substrate.allocate_stable_id(), 2);
        sim.substrate.entities = entities;
        let id = sim.substrate.allocate_stable_id();
        sim.admit_projectile(id, fire.projectile_spawns[0]);
        let layer = if flat {
            DisplayLayer::SURFACE
        } else {
            DisplayLayer::AIR
        };
        assert_eq!(sim.substrate.display.members(layer), [id]);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "flat-shot", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(restored.substrate.display.members(layer), [id]);
        assert!(restored.retire_non_entity_object(id, crate::sim::world::UninitContext::default()));
        assert_eq!(restored.substrate.display.layer_of(id), None);
        assert!(
            restored.projectiles.get(id).is_some(),
            "display removal precedes deferred free"
        );
        restored.process_pending_delete();
        assert!(restored.projectiles.get(id).is_none());
    }
}

#[test]
fn persistent_projectile_delays_damage_across_save_load_continuation() {
    let rules = persistent_projectile_rules();
    assert!(matches!(
        classify_projectile_delivery(rules.weapon("GUN").unwrap(), &rules),
        ProjectileDelivery { .. }
    ));
    let mut entities = EntityStore::new();
    insert_live(&mut entities, make_entity(1, "SHOOTER", 5, 5, 300));
    insert_live(&mut entities, make_entity(2, "TARGET", 8, 5, 500));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut entities, 1, 2);

    let mut scenario_rng = SimRng::new(1);
    align_attackers_to_targets(&mut entities);
    let fire = tick(&mut entities, &rules, &mut interner, 0, &mut scenario_rng);
    assert_eq!(entities.health(2).unwrap().current(), 500);
    assert_eq!(fire.projectile_spawns.len(), 1);

    let mut sim = crate::sim::world::Simulation::new();
    let projectile_id = sim.substrate.allocate_stable_id();
    sim.admit_projectile(projectile_id, fire.projectile_spawns[0]);
    let target_positions =
        BTreeMap::from([(2, ProjectileCoord::new(8 * 256 + 128, 5 * 256 + 128, 0))]);
    let shared_cell_dummy = effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
    );
    assert!(
        sim.projectiles
            .advance(0, &target_positions, None, &shared_cell_dummy, |_, _| None,)
            .detonations
            .is_empty()
    );

    let snapshot = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "projectile-flight", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&snapshot)
        .expect("pending projectile snapshot should load")
        .sim;
    let restored_shared_cell_dummy = effective_shared_cell_dummy(
        restored.map.resolved_terrain.as_ref(),
        &restored.map.shared_cell_dummy,
    );
    let mut detonations = Vec::new();
    for _ in 0..8 {
        detonations = restored
            .projectiles
            .advance(
                0,
                &target_positions,
                None,
                &restored_shared_cell_dummy,
                |_, _| {
                    Some(
                        crate::sim::projectile::ProjectileCollisionResponse::TargetZClamp(
                            target_positions[&2],
                        ),
                    )
                },
            )
            .detonations;
        if !detonations.is_empty() {
            break;
        }
    }
    assert_eq!(
        detonations.len(),
        1,
        "resumed projectile must deliver the supplied world admission"
    );

    entities.remove(1);
    align_attackers_to_targets(&mut entities);
    tick_detonations(
        &mut entities,
        &mut OccupancyGrid::new(),
        &rules,
        &mut interner,
        &mut crate::sim::houses::Houses::default(),
        &HouseAllianceMap::new(),
        1,
        &[2],
        &detonations,
        &mut scenario_rng,
        &mut SimRng::new(1),
    );
    assert_eq!(entities.health(2).unwrap().current(), 490);
}

/// One Inviso bullet's detonation draws in the frame's tail: the anim
/// scatter (one raw draw), then the cluster successor
/// (`RandomRanged(0x100, 0x200)` and one raw draw, `0x00469057`).
#[cfg(not(feature = "phobos"))]
fn inviso_detonation_draws(
    rng: &mut SimRng,
    coord: (u16, u16, SimFixed, SimFixed),
) -> (u16, u16, SimFixed, SimFixed) {
    let effect = inviso_scatter::scatter_inviso_effect_coord(
        crate::map::cell_index::CellGrid::Retail,
        rng,
        coord.0,
        coord.1,
        coord.2,
        coord.3,
    );
    let _ = crate::sim::projectile::projectile_next_cluster_coord(
        crate::map::cell_index::CellGrid::Retail,
        ProjectileCoord::new(0, 0, 0),
        0x100,
        0x200,
        rng,
    );
    effect
}

/// Stock `[FlakProj]` (`Inviso=`, `FlakScatter=`, `Inaccurate=`, `Ranged=`)
/// fired at an aircraft. `BulletClass::Fire` moves the burst off its target
/// by two Scenario draws ahead of GetROF's jitter (`0x00468734..0x004688A5`)
/// and hands the moved coordinate to `ProximityDetector::Setup`
/// (`0x00468A80..0x00468A93`), so the fuse measures from there and the burst
/// goes off at its first AI however far it moved. The impact ladder keeps an
/// `Inaccurate=` bullet's Location (`0x00468D80`), so the detonation scatters
/// from the placement. `BallisticScatter=` is raised so the burst can land
/// more than `0x200` out, where a fuse measured from the target would not
/// fire. The shooter fires from its centre.
// Phobos `ROF.RandomDelay` (`0x006FD0B5`) redraws the full-rearm jitter, so
// this stock golden only holds without the capability.
#[cfg(not(feature = "phobos"))]
#[test]
fn a_flak_burst_goes_off_where_fire_moved_it() {
    let mut rules = shooter_rules(
        "Inviso=yes\nAA=yes\nAG=no\nRanged=yes\nInaccurate=yes\nFlakScatter=yes\n",
        "AnimList=PIFF\n",
    );
    rules.combat_damage.ballistic_scatter = 0x400;
    initialize_fixture_anim_types(&mut rules);
    let altitude = 1_177;
    let mut store = EntityStore::new();
    insert_live(&mut store, make_entity(1, "SHOOTER", 5, 5, 300));
    let mut aircraft = make_entity(2, "TARGET", 8, 5, 500);
    aircraft
        .position
        .set_exact_z_leptons_for_test(Some(altitude));
    insert_live(&mut store, aircraft);
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    let centre = |cell: i32| cell * 256 + 128;
    let target = ProjectileCoord::new(centre(8), centre(5), altitude);
    let place = |rng: &mut SimRng| {
        crate::sim::projectile::launch::bullet_fire_flak_placement(
            ProjectileCoord::new(centre(5), centre(5), 0),
            target,
            0,
            rules.combat_damage.ballistic_scatter,
            rules.weapon("GUN").unwrap().range_leptons,
            rng,
        )
    };
    let seed = (1..)
        .find(|&seed| {
            crate::sim::projectile::coord_distance(place(&mut SimRng::new(seed)), target) >= 0x240
        })
        .unwrap();

    let mut scenario_rng = SimRng::new(seed);
    let mut expected_rng = scenario_rng.clone();
    let placement = place(&mut expected_rng);
    expected_rng.next_range_u32_inclusive(0, 2);
    let expected_effect = inviso_detonation_draws(
        &mut expected_rng,
        (
            placement.x.div_euclid(256) as u16,
            placement.y.div_euclid(256) as u16,
            SimFixed::from_num(placement.x.rem_euclid(256)),
            SimFixed::from_num(placement.y.rem_euclid(256)),
        ),
    );
    align_attackers_to_targets(&mut store);
    let result = tick(&mut store, &rules, &mut interner, 0, &mut scenario_rng);

    assert_eq!(scenario_rng.logical_state(), expected_rng.logical_state());
    assert_eq!(result.fixture_anims.len(), 1);
    assert_eq!(
        constructed_anim_coord(&result.fixture_anims[0]),
        expected_effect
    );
}

// SelectAnim behavior and RNG are compared against the original executable
// in detonation_anim::tests, including the native zero-damage no-animation case.

/// `TechnoClass::FireAt 0x006FEA36`..`0x006FEA4C`: a `ROT > 0` shot leaves the
/// tube at ONE lepton per frame and the weapon's `Speed=` is stored as
/// `Bullet+0x110` instead, which `BulletTypeClass::Acceleration` (`+0x2D0`)
/// then ramps toward. The launch direction is the aim facing, not the bearing
/// to the target.
#[test]
fn gsi_08_06_homing_launch_uses_one_lepton_and_stores_speed_as_the_ceiling() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=LNCHR\n1=HTNK\n\
         [LNCHR]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nPrimary=Rocket\nTurret=yes\n\
         [HTNK]\nStrength=2000\nArmor=heavy\nSpeed=4\nCost=900\nPrimary=Rocket\n\
         [Rocket]\nDamage=65\nROF=50\nRange=6\nSpeed=30\nProjectile=Seeker\nWarhead=AP\n\
         [Seeker]\nROT=60\nArm=2\nRanged=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("homing launch fixture parses");

    let mut store = EntityStore::new();
    let mut shooter = make_entity_owned(1, "LNCHR", 5, 5, 300, "Soviet");
    shooter.barrel_facing = Some(crate::sim::movement::facing_class::FacingClass::new(
        0x4000, 0,
    ));
    insert_live(&mut store, shooter);
    store.body_facing_mut_for_test(1).unwrap().snap(0x0000, 0);
    let _ = test_intern("HTNK");
    insert_live(
        &mut store,
        make_entity_owned(2, "HTNK", 8, 5, 2000, "Americans"),
    );
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(3));

    let spawn = result
        .projectile_spawns
        .first()
        .expect("the missile is a tracked projectile");
    assert_eq!(
        spawn.speed_leptons_per_frame, 1,
        "every ROT > 0 launch starts at one lepton per frame"
    );
    let guidance = spawn.guidance.expect("a ROT > 0 shot carries guidance");
    // Original ReadSpeed528A90 converts authored30 to76; the saved
    // weapon_speed.json control establishes the native retained DWORD.
    assert_eq!(
        guidance.max_speed, 76,
        "effective weapon Speed is the ceiling"
    );
    assert_eq!(guidance.acceleration, 3, "BulletTypeClass ctor default");
    // This fixture checks the shot's facing, not an idealized unit vector:
    // native Bullet::Fire renormalizes using its approximate square root.
    // Full launch bits are compared with execution in projectile::launch.
    assert_eq!(
        spawn.velocity.integer_projection(),
        ProjectileCoord::new(1, 0, 0)
    );
}

/// GSI-08.08 — a special detonation arm suppresses shrapnel and area damage,
/// but NOT the shared tail.
///
/// `BulletClass::DetonateAtCoord @ 0x004690b0`: only the final else at
/// `0x00469a3f` runs `BulletClass::SpawnShrapnel @ 0x0046a310` and
/// `Apply_area_damage @ 0x00489280`, so any arm shadows both. Every arm then
/// leaves through `JMP LAB_00469AA4`, which is the explosion-anim /
/// scorch-crater / debris / `Airburst` tail — `Warhead::SelectExplosionAnim`
/// is called from inside it at `0x00469bcf`. Stock `[Controller]` carries
/// `AnimList=YURICNTL`, so a Yuri beam impact must still draw.
#[test]
fn gsi_08_08_special_arm_suppresses_damage_but_keeps_the_detonation_tail() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=TARGET\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [TARGET]\nStrength=200\nArmor=heavy\n\
         [Warheads]\n0=Controller\n1=Plain\n[Animations]\n0=YURICNTL\n\
         [Controller]\nMindControl=yes\nAnimList=YURICNTL\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Plain]\nAnimList=YURICNTL\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("Controller/Plain warhead rules");
    initialize_fixture_anim_types(&mut rules);

    struct TailOutcome {
        damage_events: usize,
        anims: Vec<(String, u16, u16, u8)>,
    }

    fn run(rules: &RuleSet, warhead_name: &str) -> TailOutcome {
        let mut interner = test_interner();
        let mut entities = EntityStore::new();
        insert_live(&mut entities, make_entity(10, "TARGET", 8, 5, 200));
        let warhead_ref = interner.intern(warhead_name);
        let detonation = ProjectileDetonation {
            projectile_id: 1,
            source_id: 77,
            target: ProjectileTarget::Entity(10),
            impact: ProjectileCoord::new(8 * 256 + 128, 5 * 256 + 128, 0),
            payload: payload_from_weapon(
                50,
                warhead_ref,
                interner.intern("MissingWeapon"),
                &rules,
                &mut interner,
            ),
            reason: ProjectileDetonationReason::ReachedTarget,
        };
        let mut trace = FixtureTrace::default();
        let emitted = emit_detonations(
            &[detonation],
            &mut entities,
            rules,
            &mut interner,
            false,
            &mut SimRng::new(9),
            Some(&mut trace),
        );
        let anims: Vec<(String, u16, u16, u8)> = trace
            .constructed_anims
            .iter()
            .map(|effect| {
                (
                    interner.resolve(effect.type_id).to_string(),
                    (effect.world_coord.x / 256) as u16,
                    (effect.world_coord.y / 256) as u16,
                    (effect.world_coord.z / 104) as u8,
                )
            })
            .collect();
        TailOutcome {
            damage_events: emitted.damage_events.len(),
            anims,
        }
    }

    let mind_control = run(&rules, "Controller");
    assert_eq!(
        mind_control.damage_events, 0,
        "the MindControl arm at 0x00469211 shadows Apply_area_damage"
    );
    assert_eq!(
        mind_control.anims,
        vec![("YURICNTL".to_string(), 8, 5, 0)],
        "LAB_00469AA4 still selects and starts the AnimList explosion"
    );

    let plain = run(&rules, "Plain");
    assert_eq!(
        plain.damage_events, 1,
        "the ordinary arm at 0x00469a3f is unchanged"
    );
    assert_eq!(
        plain.anims, mind_control.anims,
        "the tail selects the same anim at the same place whichever arm reached it"
    );
}

/// `BulletClass::ResolveImpactCoordAndDetonate @ 0x00468D80`: a `Cluster=5`
/// shot detonates at its impact, then four times 256..512 leptons around that
/// impact (`0x0049F420` is handed the copy made at `0x00469008`), never around
/// the previous cluster.
#[test]
fn clusters_scatter_around_the_impact() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=LAUNCHER\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [LAUNCHER]\nStrength=100\nPrimary=ClusterGun\n\
         [ClusterGun]\nDamage=10\nProjectile=ClusterP\nWarhead=Blast\n\
         [ClusterP]\nCluster=5\n\
         [Warheads]\n0=Blast\n[Animations]\n0=EXPLOSML\n\
         [Blast]\nAnimList=EXPLOSML\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("cluster rules");
    initialize_fixture_anim_types(&mut rules);
    let mut interner = test_interner();
    let mut entities = EntityStore::new();
    let impact = ProjectileCoord::new(40 * 256 + 64, 50 * 256 + 200, 0);
    let detonation = ProjectileDetonation {
        projectile_id: 1,
        source_id: 77,
        target: ProjectileTarget::Cell { rx: 40, ry: 50 },
        impact,
        payload: payload_from_weapon(
            10,
            interner.intern("Blast"),
            interner.intern("ClusterGun"),
            &rules,
            &mut interner,
        ),
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    let mut trace = FixtureTrace::default();
    emit_detonations(
        &[detonation],
        &mut entities,
        &rules,
        &mut interner,
        false,
        &mut SimRng::new(11),
        Some(&mut trace),
    );
    let points: Vec<(i32, i32)> = trace
        .constructed_anims
        .iter()
        .map(|effect| (effect.world_coord.x, effect.world_coord.y))
        .collect();
    assert_eq!(points.len(), 5, "one anim per cluster");
    assert_eq!(points[0], (impact.x, impact.y), "the first at the impact");
    for &(x, y) in &points[1..] {
        let (dx, dy) = (f64::from(x - impact.x), f64::from(y - impact.y));
        let distance = dx.hypot(dy);
        assert!(
            (255.0..=513.0).contains(&distance),
            "each later cluster lies 256..512 leptons from the impact, got {distance}"
        );
    }
}

/// Phobos `0x4687F8`: the Inviso flak placement reads its own
/// `Nullable<Leptons>` scatter bounds and takes the hook's third Scenario
/// draw plus float magnitude calculation.
#[test]
fn phobos_inviso_flak_scatter_uses_phobos_bounds_and_draws() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [InfantryTypes]\n\
         [VehicleTypes]\n0=ART\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [ART]\nStrength=100\nPrimary=GUN\n\
         [GUN]\nDamage=10\nRange=4\nProjectile=FlakP\nWarhead=Blast\n\
         [FlakP]\nFlakScatter=yes\nInviso=yes\n\
         BallisticScatter.Min=1\nBallisticScatter.Max=2\n\
         [Warheads]\n0=Blast\n[Animations]\n\
         [Blast]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("Phobos flak rules");
    assert!(rules.phobos(), "Phobos=yes switches the extension on");
    let weapon = rules.weapon("GUN").expect("GUN");
    let projectile = rules.projectile("FlakP").expect("FlakP");
    let default_max = rules.combat_damage.ballistic_scatter;
    assert_eq!(
        projectile.phobos_flak_scatter_bounds(default_max),
        (256, 512),
        "the Phobos bounds are the parsed keys, not the stock defaults"
    );
    let origin = ProjectileCoord::new(0, 0, 0);
    let target = ProjectileCoord::new(1, 1, 0);
    let mut rng = SimRng::new(97_531);
    let mut expected_rng = rng.clone();
    let placement = super::projectile_delivery::inviso_fire_placement(
        &mut rng,
        &rules,
        true,
        weapon.range_leptons,
        projectile,
        origin,
        target,
    );
    let expected = crate::sim::projectile::launch::bullet_fire_flak_placement_phobos(
        origin,
        target,
        256,
        512,
        default_max,
        weapon.range_leptons,
        &mut expected_rng,
    );
    assert_eq!(placement, expected);
    assert_eq!(rng.logical_state(), expected_rng.logical_state());
}

/// Phobos `ClusterScatter.Min/Max` reach the runtime cluster loop, not only
/// the ProjectileType parser.
#[test]
fn phobos_cluster_scatter_reads_custom_bounds() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [InfantryTypes]\n\
         [VehicleTypes]\n0=LAUNCHER\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [LAUNCHER]\nStrength=100\nPrimary=ClusterGun\n\
         [ClusterGun]\nDamage=10\nProjectile=ClusterP\nWarhead=Blast\n\
         [ClusterP]\nCluster=5\nClusterScatter.Min=3\nClusterScatter.Max=4\n\
         [Warheads]\n0=Blast\n[Animations]\n0=EXPLOSML\n\
         [Blast]\nAnimList=EXPLOSML\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("custom cluster rules");
    initialize_fixture_anim_types(&mut rules);
    assert_eq!(
        rules.projectile("ClusterP").unwrap().cluster_scatter_min,
        3 * 256
    );
    let mut interner = test_interner();
    let mut entities = EntityStore::new();
    let impact = ProjectileCoord::new(40 * 256 + 64, 50 * 256 + 200, 0);
    let detonation = ProjectileDetonation {
        projectile_id: 1,
        source_id: 77,
        target: ProjectileTarget::Cell { rx: 40, ry: 50 },
        impact,
        payload: payload_from_weapon(
            10,
            interner.intern("Blast"),
            interner.intern("ClusterGun"),
            &rules,
            &mut interner,
        ),
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    let mut trace = FixtureTrace::default();
    emit_detonations(
        &[detonation],
        &mut entities,
        &rules,
        &mut interner,
        false,
        &mut SimRng::new(11),
        Some(&mut trace),
    );
    let points: Vec<(i32, i32)> = trace
        .constructed_anims
        .iter()
        .map(|effect| (effect.world_coord.x, effect.world_coord.y))
        .collect();
    assert_eq!(points.len(), 5);
    assert_eq!(points[0], (impact.x, impact.y));
    for &(x, y) in &points[1..] {
        let (dx, dy) = (f64::from(x - impact.x), f64::from(y - impact.y));
        let distance = dx.hypot(dy);
        assert!(
            (767.0..=1026.0).contains(&distance),
            "each later cluster lies 3..4 cells (768..1024 leptons) from the impact, got {distance}"
        );
    }
}

/// GSI-08.33 — `DirectRocker` is the chain's only conditional arm.
///
/// `BulletClass::DetonateAtCoord @ 0x0046978e` tests the flag, then
/// `Target != 0` (`0x004697a4`) and `Target->What_Am_I() == 1`
/// (`0x004697b2`, `UnitClass`). All three failures jump to `0x004699c4`, the
/// *next* test, so a `DirectRocker=yes` warhead that hits infantry still runs
/// ordinary damage. Dead in stock — `rulesmd.ini` carries no live
/// `DirectRocker=` line — but kept correct.
#[test]
fn gsi_08_33_direct_rocker_only_claims_a_vehicle_target() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=FOOT\n\
         [VehicleTypes]\n0=TARGET\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [TARGET]\nStrength=200\nArmor=heavy\n\
         [FOOT]\nStrength=200\nArmor=none\n\
         [Warheads]\n0=Rocker\n[Animations]\n0=YURICNTL\n\
         [Rocker]\nDirectRocker=yes\nAnimList=YURICNTL\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("DirectRocker warhead rules");
    initialize_fixture_anim_types(&mut rules);
    assert!(
        rules.warhead("Rocker").expect("Rocker").direct_rocker,
        "DirectRocker= must reach the parsed field, not a dead raw byte"
    );

    fn run(rules: &RuleSet, category: EntityCategory, type_ref: &str) -> usize {
        let mut interner = test_interner();
        let mut entities = EntityStore::new();
        let mut target = make_entity(10, type_ref, 8, 5, 200);
        target.set_category_for_test(category);
        insert_live(&mut entities, target);
        let detonation = ProjectileDetonation {
            projectile_id: 1,
            source_id: 77,
            target: ProjectileTarget::Entity(10),
            impact: ProjectileCoord::new(8 * 256 + 128, 5 * 256 + 128, 0),
            payload: payload_from_weapon(
                50,
                interner.intern("Rocker"),
                interner.intern("MissingWeapon"),
                &rules,
                &mut interner,
            ),
            reason: ProjectileDetonationReason::ReachedTarget,
        };
        let mut trace = FixtureTrace::default();
        let emitted = emit_detonations(
            &[detonation],
            &mut entities,
            rules,
            &mut interner,
            false,
            &mut SimRng::new(9),
            Some(&mut trace),
        );
        assert_eq!(
            trace.constructed_anims.len(),
            1,
            "both branches reach LAB_00469AA4"
        );
        emitted.damage_events.len()
    }

    assert_eq!(
        run(&rules, EntityCategory::Unit, "TARGET"),
        0,
        "a vehicle target enters the arm and shadows Apply_area_damage"
    );
    assert_eq!(
        run(&rules, EntityCategory::Infantry, "FOOT"),
        1,
        "infantry falls through 0x004697b2 to the next test, so damage runs"
    );
}
