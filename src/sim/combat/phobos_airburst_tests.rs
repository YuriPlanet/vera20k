//! Phobos airburst/splits production-reader and emitter regressions.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::intern_rule_type_ids;
use crate::util::native_x87::NativeF64Bits;

const VERSES_ZERO: &str = "Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%";
const VERSES_FULL: &str = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%";

fn rules_ini(
    parent: &str,
    child_weapon: &str,
    child_projectile: &str,
    warhead: &str,
    globals: &str,
    extra: &str,
) -> IniFile {
    rules_ini_full(
        parent,
        child_weapon,
        child_projectile,
        warhead,
        globals,
        extra,
        VERSES_FULL,
        "",
    )
}

fn rules_ini_full(
    parent: &str,
    child_weapon: &str,
    child_projectile: &str,
    warhead: &str,
    globals: &str,
    extra: &str,
    child_verses: &str,
    victim_keys: &str,
) -> IniFile {
    let text = format!(
        "[CombatDamage]\n{globals}\n\
         [VehicleTypes]\n0=SOURCE\n1=VICTIM\n\
         [AircraftTypes]\n0=PLANE\n\
         [SOURCE]\nStrength=100\nPrimary=PARENT_GUN\nSecondary=CHILD_GUN\nSpeed=4\n\
         [VICTIM]\nStrength=1000\nArmor=none\nSpeed=4\n{victim_keys}\n\
         [PLANE]\nStrength=1000\nArmor=none\nSpeed=10\n\
         [PARENT_GUN]\nProjectile=PARENT_SHOT\nWarhead=QUIET\nDamage=0\nRange=10\nSpeed=40\n\
         [CHILD_GUN]\nProjectile=CHILD_SHOT\nWarhead=CHILD_WH\nDamage=10\nSpeed=50\n\
         Bright=yes\nRange=8\n{child_weapon}\n\
         [PARENT_SHOT]\n{parent}\n\
         [CHILD_SHOT]\n{child_projectile}\n\
         [Warheads]\n0=QUIET\n1=CHILD_WH\n\
         [QUIET]\nCellSpread=0\n{VERSES_ZERO}\n\
         [CHILD_WH]\nCellSpread=0\n{child_verses}\n{warhead}\n\
         {extra}\n",
    );
    crate::sim::arena_fixture::clear_ground_ini(&text)
}

struct Scene {
    world: Simulation,
    rules: RuleSet,
    parent: u64,
    request: ProjectileDetonation,
}

fn build_scene(
    ini: &IniFile,
    source_cell: (u16, u16),
    parent_cell: (u16, u16),
    parent_z: i32,
    target_cell: (u16, u16),
    parent_firepower: f64,
) -> Scene {
    build_scene_with_source(
        "SOURCE",
        ini,
        source_cell,
        parent_cell,
        parent_z,
        target_cell,
        parent_firepower,
    )
}

fn build_scene_with_source(
    source_type: &str,
    ini: &IniFile,
    source_cell: (u16, u16),
    parent_cell: (u16, u16),
    parent_z: i32,
    (rx, ry): (u16, u16),
    parent_firepower: f64,
) -> Scene {
    let mut rules = RuleSet::from_ini(ini).unwrap();
    rules.set_weapon_speed_for_test("CHILD_GUN", 50);
    rules.set_weapon_speed_for_test("PARENT_GUN", 40);
    let mut world = crate::sim::arena_fixture::rival_arena(&rules, 31);
    intern_rule_type_ids(&mut world.interner, &rules);
    world.resolve_type_handles(&rules);
    world.session.set_binary_frame_for_test(100);
    let source = world
        .spawn_object(
            source_type,
            "Americans",
            source_cell.0,
            source_cell.1,
            0,
            &rules,
        )
        .unwrap();
    world.add_entity_occupancy(source);
    world
        .substrate
        .entities
        .status_mut_for_test(source)
        .unwrap()
        .set_in_playfield_for_test(true);
    let target = ProjectileTarget::Cell { rx, ry };
    let payload = ProjectilePayload::new(
        0,
        world.interner.intern("QUIET"),
        Some(world.interner.intern("PARENT_SHOT")),
        true,
    )
    .with_firepower_multiplier(NativeF64Bits::from_bits(parent_firepower.to_bits()));
    let parent = world.construct_projectile(source, target, payload, &rules);
    let position = ProjectileCoord::new(
        i32::from(parent_cell.0) * 256 + 128,
        i32::from(parent_cell.1) * 256 + 128,
        parent_z,
    );
    world
        .projectiles
        .get_mut(parent)
        .unwrap()
        .set_position_for_test(position);
    let request = ProjectileDetonation {
        projectile_id: parent,
        source_id: source,
        target,
        impact: ProjectileCoord::new(position.x + 11, position.y + 11, position.z + 10),
        payload,
        reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
    };
    Scene {
        world,
        rules,
        parent,
        request,
    }
}

fn detonate(scene: &mut Scene) {
    let mut run = crate::sim::combat::world_receiver::ReceiverRun::default();
    crate::sim::combat::world_receiver::commit_projectiles(
        &mut scene.world,
        &mut run,
        &[scene.request],
        &scene.rules,
        None,
    );
    run.finish();
}

fn child_ids(scene: &Scene) -> Vec<u64> {
    scene
        .world
        .projectiles
        .iter()
        .filter(|(id, _)| **id != scene.parent)
        .map(|(id, _)| *id)
        .collect()
}

fn child_targets(scene: &Scene) -> Vec<ProjectileTarget> {
    child_ids(scene)
        .into_iter()
        .map(|id| scene.world.projectiles.get(id).unwrap().target())
        .collect()
}

#[test]
fn airburst_target_as_source_uses_cell_get_coords_on_a_bridge() {
    let ini = rules_ini(
        "Airburst=yes\nAirburstWeapon=CHILD_GUN\nCluster=1\n\
         Airburst.UseCluster=yes\nAirburst.TargetAsSource=yes\n",
        "",
        "",
        "",
        "",
        "",
    );
    let mut scene = build_scene(&ini, (6, 20), (10, 20), 600, (10, 20), 1.0);
    let cell = scene
        .world
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(10, 20)
        .unwrap();
    cell.has_bridge_deck = true;
    cell.bridge_deck_level = 4;
    cell.bridge_facts = crate::map::bridge_facts::BridgeCellFacts {
        raw_flags: crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL,
        fixed_deck_level: Some(4),
        ..Default::default()
    };

    let ground = target_get_coords(
        &scene.world.substrate.entities,
        &scene.world.substrate.voxel_anims,
        &scene.world.terrain_objects,
        scene.world.map.resolved_terrain.as_ref(),
        &scene.world.map.shared_cell_dummy,
        ProjectileTarget::Cell { rx: 10, ry: 20 },
    )
    .unwrap();
    let flight = target_coord(
        &scene.world.substrate.entities,
        &scene.world.substrate.voxel_anims,
        &scene.world.terrain_objects,
        scene.world.map.resolved_terrain.as_ref(),
        &scene.world.map.shared_cell_dummy,
        ProjectileTarget::Cell { rx: 10, ry: 20 },
    )
    .unwrap();
    assert_ne!(
        ground.z, flight.z,
        "bridge target coord differs from GetCoords"
    );

    detonate(&mut scene);
    let children = child_ids(&scene);
    assert_eq!(children.len(), 1);
    let child_z = scene
        .world
        .projectiles
        .get(children[0])
        .unwrap()
        .position()
        .z;
    assert!(
        child_z < flight.z,
        "TargetAsSource starts from GetCoords, below the bridge deck: {child_z} vs {}",
        flight.z
    );
}

#[test]
fn airburst_ranged_child_carries_the_weapon_projectile_range() {
    let ini = rules_ini(
        "Airburst=yes\nAirburstWeapon=CHILD_GUN\nCluster=1\n\
         Airburst.UseCluster=yes\n",
        "",
        "Ranged=yes\n",
        "",
        "",
        "",
    );
    let mut scene = build_scene(&ini, (6, 20), (10, 20), 600, (10, 20), 1.0);
    detonate(&mut scene);
    let children = child_ids(&scene);
    assert_eq!(children.len(), 1);
    let child = scene.world.projectiles.get(children[0]).unwrap();
    assert_eq!(
        child.payload().ares_range_for_test(),
        Some(100_000),
        "child gets the weapon's ProjectileRange default, not INT_MAX"
    );
}

#[test]
fn airburst_use_cluster_limits_the_children_to_cluster() {
    let ini = rules_ini(
        "Airburst=yes\nAirburstWeapon=CHILD_GUN\nCluster=2\n\
         Airburst.UseCluster=yes\nAirburst.RandomClusters=no\n",
        "",
        "",
        "",
        "",
        "",
    );
    let mut scene = build_scene(&ini, (6, 20), (10, 20), 600, (10, 20), 1.0);
    detonate(&mut scene);
    let targets = child_targets(&scene);
    assert_eq!(targets.len(), 2, "UseCluster keeps only Cluster children");
    assert!(
        targets
            .iter()
            .all(|target| !matches!(target, ProjectileTarget::None)),
        "evenly selected cells are real targets"
    );
}

#[test]
fn splits_spawns_the_requested_cluster() {
    let ini = rules_ini(
        "Splits=yes\nAirburstWeapon=CHILD_GUN\nCluster=6\n\
         Splits.TargetCellRange=2\nSplits.AllowRepeatTargets=no\n",
        "",
        "",
        "",
        "",
        "",
    );
    let mut scene = build_scene(&ini, (6, 20), (10, 20), 600, (10, 20), 1.0);
    detonate(&mut scene);
    let targets = child_targets(&scene);
    assert_eq!(targets.len(), 6, "Splits emits Cluster children");
    assert!(
        targets
            .iter()
            .all(|target| !matches!(target, ProjectileTarget::None)),
        "Splits children keep the cell targets"
    );
}
#[test]
fn default_airburst_spread_is_the_native_three_by_three_area() {
    let ini = rules_ini(
        "Airburst=yes\nAirburstWeapon=CHILD_GUN\nCluster=2\n",
        "",
        "",
        "",
        "",
        "",
    );
    let mut scene = build_scene(&ini, (6, 20), (10, 20), 600, (10, 20), 1.0);
    detonate(&mut scene);
    let targets = child_targets(&scene);
    assert_eq!(targets.len(), 9, "AirburstSpread defaults to 1.5 cells");
    let mut cells: Vec<(u16, u16)> = targets
        .iter()
        .map(|target| match target {
            ProjectileTarget::Cell { rx, ry } => (*rx, *ry),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    cells.sort_unstable();
    let mut expected = Vec::new();
    for ry in 19..=21 {
        for rx in 9..=11 {
            expected.push((rx, ry));
        }
    }
    expected.sort_unstable();
    assert_eq!(cells, expected, "Cluster is ignored without UseCluster");
}

/// Phobos `SimulatedFiringElectricBolt` (`Ext/Bullet/Body.cpp:257-280`): a
/// split child's Building owner clamps the child weapon's positive
/// `EBoltZAdjust` to zero through the real airburst emitter.
#[test]
fn building_split_child_electric_bolt_clamps_positive_z_adjust() {
    let ini = rules_ini(
        "Airburst=yes\nAirburstWeapon=CHILD_GUN\nCluster=1\nAirburst.UseCluster=yes\n",
        "IsElectricBolt=yes\nEBoltZAdjust=3\nBolt.Duration=5\n",
        "",
        "",
        "",
        "[General]\nPhobos=yes\n\
         [BuildingTypes]\n0=BASE\n\
         [BASE]\nStrength=1000\nPrimary=PARENT_GUN\n",
    );
    let mut scene = build_scene_with_source("BASE", &ini, (6, 20), (10, 20), 600, (10, 20), 1.0);
    scene.world.lifecycle_outputs.clear_for_test();
    detonate(&mut scene);
    let births: Vec<_> = scene
        .world
        .lifecycle_outputs
        .iter()
        .filter_map(|output| match output {
            crate::sim::world::LifecycleOutput::ElectricBoltCreated(birth) => Some(*birth),
            _ => None,
        })
        .collect();
    assert_eq!(births.len(), 1, "the split emits one child electric bolt");
    let birth = births[0];
    assert_eq!(
        birth.z_adjust, 0,
        "a Building owner clamps positive EBoltZAdjust"
    );
    assert_eq!(birth.lifetime, 16, "1 << (clamp(Duration=5, 1, 31) - 1)");
    assert_eq!(birth.owner, None, "simulated child bolts set no owner");
}
