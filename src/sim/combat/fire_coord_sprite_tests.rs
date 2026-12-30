//! GetFLH (`0x006F3AD0`) turns the weapon offset of a sprite vehicle through
//! its locomotor's Draw_Matrix, slope included: `0x006F3B6C` tests only for a
//! locomotor. No game files are needed.
use super::{FireSource, fire_coordinate};
use crate::rules::art_data::ArtRegistry;
use crate::rules::flh::Flh;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::slope_transition;
use crate::sim::rocking::RockingState;
use crate::sim::world::Simulation;
use crate::sim::world::path_grid_snapshot;

/// `slope01.tem`'s ramp, rising toward +X.
const RAMP: u8 = 1;

/// A sprite vehicle with the Terror Drone's offset, 30 leptons straight up.
fn sprite_rules(general: &str) -> RuleSet {
    let art = IniFile::from_str("[WALKER]\nVoxel=no\nPrimaryFireFLH=0,0,30\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[General]\n{general}\n\
             [VehicleTypes]\n0=WALKER\n1=TARGET\n\
             [WALKER]\nStrength=100\nArmor=light\nSpeed=8\nROT=5\nSight=8\nPrimary=JUMP\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
             [TARGET]\nStrength=1000\nArmor=light\nSpeed=8\nROT=5\nSight=8\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
             [JUMP]\nDamage=10\nROF=20\nRange=5\nSpeed=30\nProjectile=SHELL\nWarhead=SA\n\
             [SHELL]\nROT=8\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )),
        &art,
    )
    .unwrap();
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&art));
    assert!(rules.object_voxel_half_sizes("WALKER").is_none());
    rules
}

/// Weapon 0's launch offset two frames after a `kind` WALKER on slope `from`
/// sampled slope `to`, rocking at `angles`.
fn launch_offset(
    rules: &RuleSet,
    kind: LocomotorKind,
    [from, to]: [u8; 2],
    angles: [f32; 2],
) -> [i32; 3] {
    let mut sim = Simulation::new();
    let mut walker = GameEntity::test_default(1, "WALKER", "Americans", 10, 11);
    walker.locomotor = Some(LocomotorState::for_test_kind(kind));
    slope_transition::snap_after_successful_unlimbo(&mut walker, false, from, 9);
    slope_transition::sample_process_entry(&mut walker, false, to, 10);
    sim.substrate.entities.insert(walker);
    let mut rocking = RockingState::default();
    rocking.set_angles_native_for_test(angles);
    assert!(
        sim.substrate
            .entities
            .set_rocking_for_test(1, Some(rocking))
    );
    let walker = sim.substrate.entities.get(1).unwrap();
    let source =
        FireSource::of_entity(walker, sim.substrate.entities.body_facing(1).unwrap(), None);
    let location = crate::sim::movement::ground_pose::position_world_coord(&walker.position);
    let shot = fire_coordinate(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        None,
        12,
        rules,
        &source,
        rules.object("WALKER").unwrap(),
        0,
        0,
        Flh::default(),
    );
    [
        shot.coord.x - location.x,
        shot.coord.y - location.y,
        shot.coord.z - shot.source_z,
    ]
}

/// The upright offset takes the third column of the slope's startup matrix
/// (`0x007559B0`), Y negated. A rocking sprite turns about its own origin: its
/// zero half sizes add no lift or shift.
#[test]
fn a_sprite_vehicles_launch_offset_follows_its_slope() {
    // Phobos builds the straight ramps at the corner ramps' shallow angle.
    for (phobos, x_ramp, y_ramp, onto_ramp) in [
        ("Phobos=no", [-14, 0, 26], [0, -14, 26], [0, -10, 28]),
        ("Phobos=yes", [-10, 0, 27], [0, -10, 27], [0, -7, 29]),
    ] {
        let rules = sprite_rules(phobos);
        for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
            for (slopes, expected) in [
                ([0, 0], [0, 0, 30]),
                ([1, 1], x_ramp),
                ([2, 2], y_ramp),
                ([7, 7], [7, 7, 27]),
                // Two of the three transition frames in.
                ([0, 2], onto_ramp),
            ] {
                assert_eq!(
                    launch_offset(&rules, kind, slopes, [0.0; 2]),
                    expected,
                    "{phobos} {kind:?} {slopes:?}"
                );
            }
            assert_eq!(
                launch_offset(&rules, kind, [0, 0], [0.25, -0.1]),
                [7, 2, 28],
                "{kind:?} rocking"
            );
        }
    }
}

/// An ordered attack from a ramp: the projectile starts from the point the
/// slope tilts the muzzle to, downhill of the one level ground gives.
#[test]
fn a_sprite_vehicle_on_a_ramp_launches_from_the_tilted_point() {
    for (phobos, slope, expected) in [
        ("Phobos=no", 0, [0, 0, 30]),
        ("Phobos=no", RAMP, [-14, 0, 26]),
        ("Phobos=yes", 0, [0, 0, 30]),
        ("Phobos=yes", RAMP, [-10, 0, 27]),
    ] {
        let rules = sprite_rules(phobos);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(10, 10)
            .unwrap()
            .slope_type = slope;
        let walker = sim
            .spawn_object("WALKER", "Americans", 10, 10, 64, &rules)
            .expect("the ramp takes a vehicle");
        let target = sim
            .spawn_object("TARGET", "Russians", 13, 10, 64, &rules)
            .unwrap();
        let owner = sim.substrate.entities.get(walker).unwrap().owner();
        sim.fog.mark_visible_for_owner(owner, 13, 10);
        let mut order = Some(Command::Attack {
            attacker_id: walker,
            target_id: target,
        });
        let origin = (0..60)
            .find_map(|_| {
                let orders: Vec<_> = order
                    .take()
                    .map(|order| CommandEnvelope::new(owner, sim.session.tick() + 1, order))
                    .into_iter()
                    .collect();
                let grid = path_grid_snapshot(&sim.map.path_grid);
                let frame = sim.advance_tick(&orders, Some(&rules), grid.as_deref(), None, 67);
                assert!(frame.frame_committed);
                sim.projectiles
                    .iter()
                    .find(|(_, bullet)| bullet.source_id() == walker)
                    .map(|(_, bullet)| bullet.launch_origin())
            })
            .expect("the walker fires at the target in range");
        let (entity, status) = sim.substrate.entities.get_with_status(walker).unwrap();
        let from = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        assert_eq!(
            [origin.x - from.x, origin.y - from.y, origin.z - from.z],
            expected,
            "{phobos} slope {slope}"
        );
    }
}
