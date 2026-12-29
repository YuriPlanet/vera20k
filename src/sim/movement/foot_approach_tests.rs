//! Original candidate geometry observations, not a second search implementation.
use super::*;
use serde_json::Value;

#[test]
fn original_infantry_and_unit_approach_radii_and_rays() {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fv_cell_attack/cleg_approach_vectors.json",
    ))
    .unwrap();
    assert_eq!(native["infantry_identity"]["rtti"], 15);
    let cases = native["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 380);
    for row in cases {
        let range = row["weapon_range"].as_i64().unwrap() as i32;
        let adjusted = if range >= 512 { range - 128 } else { range };
        assert_eq!(i64::from(adjusted), row["adjusted"].as_i64().unwrap());
        let width = row["foundation"][0].as_i64().unwrap() as i32;
        let height = row["foundation"][1].as_i64().unwrap() as i32;
        let foundation = ((width, height) != (0, 0)).then_some((width, height));
        let category = if row["rtti"] == 15 {
            EntityCategory::Infantry
        } else {
            EntityCategory::Unit
        };
        assert_eq!(
            i64::from(approach_search_radius(adjusted, category, foundation)),
            row["radius"].as_i64().unwrap(),
            "{row}"
        );
    }
    let mut rays = 0;
    for pose in native["numeric"]["poses"].as_array().unwrap() {
        let target: [i32; 2] = serde_json::from_value(pose["target_xy"].clone()).unwrap();
        let source: [i32; 2] = serde_json::from_value(pose["source_xy"].clone()).unwrap();
        let facing = facing16_between(target, source);
        assert_eq!(u64::from(facing), pose["facing_word"].as_u64().unwrap());
        let base = ((u32::from(facing) + 128) >> 8) as u8;
        for row in pose["candidates"].as_array().unwrap() {
            let direction =
                (i16::from(base).wrapping_add(row["offset"].as_i64().unwrap() as i16) as u16) << 8;
            let radius = row["radius"].as_i64().unwrap() as i32;
            let expected: [i32; 3] = serde_json::from_value(row["unsnapped_xyz"].clone()).unwrap();
            assert_eq!(
                facing_step_world_xy(target, direction, radius),
                [expected[0], expected[1]]
            );
            rays += 1;
        }
    }
    assert_eq!(rays, 100);
}

/// Original non-CloseRange candidate block4D60FB..61A4 executes both map
/// queries. Ground at4D6181 is stored after PUSH: [esp+38] is the candidate's
/// Z, not a temporary. These controls cover flat, elevated, sloped and bridge
/// cells; they do not execute the whole approach or terrain admission.
#[test]
fn original_approach_candidate_heights() {
    use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fv_cell_attack/cleg_approach_vectors.json",
    ))
    .unwrap();
    let rows = native["candidate_heights"].as_array().unwrap();
    assert_eq!(rows.len(), 16);
    for row in rows {
        let point: [i32; 2] = serde_json::from_value(row["point_xy"].clone()).unwrap();
        let cell: [u16; 2] = serde_json::from_value(row["input"]["cell_xy"].clone()).unwrap();
        let width = cell[0] + 1;
        let height = cell[1] + 1;
        let mut terrain = ResolvedTerrainGrid::from_cells(
            width,
            height,
            (0..height)
                .flat_map(|ry| (0..width).map(move |rx| test_flat_cell(rx, ry)))
                .collect(),
        );
        let sampled = &mut terrain.cells_mut_for_test()
            [usize::from(cell[1]) * usize::from(width) + usize::from(cell[0])];
        sampled.level = row["level"].as_u64().unwrap().try_into().unwrap();
        sampled.slope_type = row["slope"].as_u64().unwrap().try_into().unwrap();
        sampled.bridge_facts.raw_flags = row["flags"].as_u64().unwrap().try_into().unwrap();
        let cells = NativeCellQuery::canonical(&terrain);
        assert_eq!(
            i64::from(
                crate::sim::movement::ground_pose::query_ground_height(
                    &cells,
                    DriveCoord {
                        x: point[0],
                        y: point[1],
                        z: 0
                    },
                )
                .unwrap()
            ),
            row["ground_z"].as_i64().unwrap(),
            "{row}"
        );
        assert_eq!(
            in_range::native_ground_target_z(point[0], point[1], &cells),
            row["candidate_z"].as_i64(),
            "{row}"
        );
    }
}

#[test]
fn original_approach_candidate_geometry_and_order() {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fv_cell_attack/approach_vectors.json",
    ))
    .unwrap();
    let original_offsets = native["original_constants"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|row| row.get("signed_offsets"))
        .unwrap();
    assert_eq!(serde_json::json!(OFFSETS), *original_offsets);
    for (i, offset) in native["numeric"]["neighbor_offsets"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        assert_eq!(serde_json::json!(cell_delta_unchecked(i as u8)), *offset);
    }
    let mut count = 0;
    for pose in native["numeric"]["poses"].as_array().unwrap() {
        let source: [i32; 2] = serde_json::from_value(pose["source_xy"].clone()).unwrap();
        let target: [i32; 2] = serde_json::from_value(pose["target_xy"].clone()).unwrap();
        let facing = facing16_between(target, source);
        assert_eq!(u64::from(facing), pose["facing_word"].as_u64().unwrap());
        let base = ((u32::from(facing) + 128) >> 8) as u8;
        assert_eq!(u64::from(base), pose["base_direction"].as_u64().unwrap());
        for row in pose["candidates"].as_array().unwrap() {
            let offset = row["offset"].as_i64().unwrap() as i16;
            let direction = (i16::from(base).wrapping_add(offset) as u16) << 8;
            let radius = row["radius"].as_i64().unwrap() as i32;
            let actual = facing_step_world_xy(target, direction, radius);
            let expected: [i32; 3] = serde_json::from_value(row["unsnapped_xyz"].clone()).unwrap();
            assert_eq!(
                actual,
                [expected[0], expected[1]],
                "source={source:?} target={target:?} offset={offset} radius={radius}"
            );
            count += 1;
        }
    }
    assert_eq!(count, 465);
}

/// Retail rulesmd.ini through the production reader: the Kirov (`ZEP`) and
/// the Floating Disc (`DISK`) are `BalloonHover=`; the Kirov's bombs, rookie
/// and elite, and the Disc's drain fall `Vertical=`, so the arm sends them
/// over their Target; the Disc's laser does not, so it goes on to the Foot
/// approach.
#[test]
fn retail_balloons_take_their_target_with_vertical_weapons() {
    use crate::sim::combat::combat_weapon::{primary_for_tier, secondary_for_tier};
    use crate::sim::combat::veterancy::RANK_ELITE_U16;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let zep = rules.object("ZEP").unwrap();
    let disk = rules.object("DISK").unwrap();
    assert!(zep.balloon_hover && disk.balloon_hover);
    for (weapon, vertical) in [
        (primary_for_tier(zep, 0), true),
        (primary_for_tier(zep, RANK_ELITE_U16), true),
        (primary_for_tier(disk, 0), false),
        (secondary_for_tier(disk, 0), true),
    ] {
        let weapon = rules.weapon(weapon.unwrap()).unwrap();
        assert_eq!(
            balloon_hover_destination(Some(weapon), TargetKind::Entity(7), &rules),
            vertical.then_some(NavTargetRef::object(7)),
            "{}",
            weapon.id
        );
    }
}

/// A tank with a 4-cell gun, and nothing else.
fn tank_rules() -> RuleSet {
    tank_rules_with("", "")
}

/// [`tank_rules`] with `tank` keys for the tank and `gun` keys for its gun.
fn tank_rules_with(tank: &str, gun: &str) -> RuleSet {
    RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
        "[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nArmor=heavy\nSpeed=6\nSight=10\nPrimary=TankGun\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n{tank}\
         [TankGun]\nDamage=10\nROF=20\nRange=4\nProjectile=InvisibleAll\nWarhead=HITWH\n{gun}\
         [InvisibleAll]\nInviso=yes\nAA=yes\nAG=yes\n\
         [HITWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )))
    .expect("tank rules")
}

/// Stamps the test catalog's DestroyableCliffs A tile (6x4, its four corners
/// without image, so no cell holds them) with its top-left cell at (8, 9).
fn stamp_destroyable_cliff(sim: &mut Simulation) {
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    terrain.test_install_destroyable_cliff_catalog(100);
    for row in 0..4u8 {
        for column in 0..6u8 {
            let sub_tile = row * 6 + column;
            if [0, 5, 18, 23].contains(&sub_tile) {
                continue;
            }
            let cell = terrain
                .cell_mut_for_test(8 + u16::from(column), 9 + u16::from(row))
                .unwrap();
            cell.final_tile_index = 100;
            cell.final_sub_tile = sub_tile;
        }
    }
}

/// `MapClass @ 0x00586FC0`: of the tile's imaged cells in the playfield, the
/// one nearest the mover's cell, the first row by row on a tie. From (4, 8)
/// the imageless corner (8, 9) would be nearest, so (8, 10) is taken; from
/// (14, 8), (12, 9) and (13, 10) tie and the upper row wins. A cell off any
/// destroyable tile answers itself.
#[test]
fn the_destroyable_cliff_redirect_takes_the_nearest_imaged_cell() {
    let mut sim = Simulation::new();
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        32,
    ));
    sim.set_playfield_bounds_for_test(Some(crate::sim::arena_fixture::OPEN_PLAYFIELD));
    stamp_destroyable_cliff(&mut sim);

    for (target, own, nearest) in [
        ((10, 10), (4, 8), (8, 10)),
        ((12, 11), (14, 8), (12, 9)),
        ((20, 20), (4, 8), (20, 20)),
    ] {
        assert_eq!(
            destroyable_cliff_nearest_cell(
                sim.playfield_bounds(),
                sim.map.resolved_terrain.as_ref(),
                target,
                own
            ),
            nearest,
            "{target:?} from {own:?}"
        );
    }
}

/// Approach's DestroyableCliffs arm (`0x004D5ABE..0x004D5B60`): a tank out of
/// range of a Cell on the tile takes the tile's cell nearest its own as its
/// target (vt+0x3C8) and searches for a firing cell against that.
#[test]
fn approach_retargets_a_destroyable_cliff_cell_to_its_nearest_imaged_cell() {
    let rules = tank_rules();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5ABE);
    stamp_destroyable_cliff(&mut sim);
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 2, 8, 0, 0, &rules)
        .expect("tank spawns");
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(combat::TargetKind::Cell(10, 10)));

    sim.approach_target(tank, &rules, None, &mut FrameEffects::default());

    assert_eq!(
        sim.substrate.entities.attack_target_of(tank),
        Some(TargetKind::Cell(8, 10))
    );
    let tank = sim.substrate.entities.get(tank).unwrap();
    assert!(
        matches!(tank.navigation.nav_com(), Some(NavTargetRef::Cell { .. })),
        "{:?}",
        tank.navigation.nav_com()
    );
}

fn a_recording() -> crate::rules::recording_rules::RecordingRules {
    crate::rules::recording_rules::RecordingRules::new(
        crate::rules::cncnet_client::CncnetClient::V9_5_3,
    )
}

/// The Battle Fortress with its retail gun, driven by Drive, `riders` inside
/// (the first is the cargo head) and an enemy twelve cells east. `recorded`:
/// in a CnCNet recording, with Phobos.
fn battle_fortress(recorded: bool, gun: &str, riders: &[&str]) -> (RuleSet, Simulation, u64, u64) {
    use crate::sim::passenger::PassengerRole;

    // Each rider's weapons keep their retail ranges.
    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
        "[General]\nPhobos={recorded}\n[CombatDamage]\nOpenToppedRangeBonus=2\n\
         [VehicleTypes]\n0=BFRT\n1=TANK\n\
         [BFRT]\nStrength=600\nArmor=heavy\nSpeed=5\nSight=8\nPrimary=20mmRapid\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\nPassengers=5\nSizeLimit=2\n\
         OpenTopped=yes\n\
         [TANK]\nStrength=30000\nArmor=heavy\nSpeed=0\nSight=8\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [InfantryTypes]\n0=E1\n1=GGI\n2=ENGINEER\n3=SPY\n4=FLAKT\n5=UNARMED\n6=ONEGUN\n\
         [E1]\nStrength=125\nPrimary=M60\nSecondary=Para\nOpenTransportWeapon=1\n\
         [GGI]\nStrength=100\nPrimary=M60\nSecondary=MissileLauncher\nOpenTransportWeapon=1\n\
         [ENGINEER]\nStrength=75\nPrimary=DefuseKit\n\
         [SPY]\nStrength=100\nPrimary=MakeupKit\n\
         [FLAKT]\nStrength=100\nPrimary=FlakGuyGun\nSecondary=FlakGuyAAGun\n\
         [UNARMED]\nStrength=100\n\
         [ONEGUN]\nStrength=100\nPrimary=M60\nOpenTransportWeapon=1\n\
         [20mmRapid]\nDamage=30\nROF=20\nRange={gun}\nProjectile=Ground\nWarhead=HITWH\n\
         [M60]\nDamage=15\nROF=20\nRange=4\nProjectile=Ground\nWarhead=HITWH\n\
         [Para]\nDamage=15\nROF=20\nRange=5\nProjectile=Ground\nWarhead=HITWH\n\
         [MissileLauncher]\nDamage=40\nROF=40\nRange=8\nProjectile=Both\nWarhead=HITWH\n\
         [DefuseKit]\nDamage=1\nROF=20\nRange=1.5\nProjectile=Ground\nWarhead=HITWH\n\
         FireInTransport=no\n\
         [MakeupKit]\nDamage=1\nROF=20\nRange=-2\nProjectile=Ground\nWarhead=HITWH\n\
         FireInTransport=no\n\
         [FlakGuyGun]\nDamage=20\nROF=20\nRange=5\nProjectile=Ground\nWarhead=HITWH\n\
         [FlakGuyAAGun]\nDamage=20\nROF=20\nRange=8\nProjectile=Air\nWarhead=HITWH\n\
         [Ground]\nInviso=yes\nAG=yes\nAA=no\n[Air]\nInviso=yes\nAG=no\nAA=yes\n\
         [Both]\nInviso=yes\nAG=yes\nAA=yes\n\
         [HITWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )))
    .expect("Battle Fortress rules");
    assert_eq!(rules.phobos(), recorded);
    rules.set_recording_for_test(recorded.then(a_recording));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x7012C2);
    let fortress = sim
        .spawn_object_at_height("BFRT", "Americans", 4, 10, 64, 0, &rules)
        .expect("fortress");
    let enemy = sim
        .spawn_object_at_height("TANK", "Russians", 16, 10, 0, 0, &rules)
        .expect("enemy");
    crate::sim::arena_fixture::discover(&mut sim, enemy);
    let mut chain = Vec::new();
    for (index, &kind) in riders.iter().enumerate() {
        let rider = sim
            .spawn_object_at_height(kind, "Americans", 4 + index as u16, 20, 0, 0, &rules)
            .expect("rider");
        chain.push((rider, 1.0));
    }
    for &(rider, _) in &chain {
        let entity = sim.substrate.entities.get_mut(rider).unwrap();
        entity.set_passenger_role_for_test(PassengerRole::inside_for_test(fortress, true));
    }
    sim.substrate
        .entities
        .get_mut(fortress)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .expect("cargo")
        .board_forced_chain(&chain);
    (rules, sim, fortress, enemy)
}

/// Phobos measures the weapon each passenger fires from inside
/// (`0x007012C2`); the original measures the passenger's current weapon.
#[test]
fn a_recorded_transports_range_counts_the_weapons_fired_inside() {
    let cells = |cells: f32| (cells * 256.0) as i32;
    for (gun, riders, original, recorded) in [
        ("5.5", &[][..], 5.5, 5.5),
        ("5.5", &["E1"], 4.0, 5.0),
        ("5.5", &["GGI"], 4.0, 5.5),
        ("5.5", &["GGI", "E1"], 4.0, 5.0),
        ("5.5", &["E1", "GGI"], 4.0, 5.0),
        // FireInTransport=no weapons and empty slots do not count.
        ("5.5", &["ENGINEER"], 1.5, 5.5),
        ("5.5", &["SPY"], -2.0, 5.5),
        ("5.5", &["ENGINEER", "E1"], 1.5, 5.0),
        ("5.5", &["UNARMED"], 5.5, 5.5),
        ("5.5", &["ONEGUN"], 4.0, 5.5),
        // The transport's own gun still caps it.
        ("3", &["GGI"], 3.0, 3.0),
    ] {
        for (on, expected) in [(false, original), (true, recorded)] {
            let (rules, sim, fortress, _) = battle_fortress(on, gun, riders);
            let range = combat::combat_weapon::weapon_range(
                sim.substrate.entities.get(fortress).unwrap(),
                rules.object("BFRT").unwrap(),
                0,
                &sim.substrate.entities,
                &rules,
                &sim.interner,
            );
            assert_eq!(range, cells(expected), "{gun} {riders:?}, recorded {on}");
        }
    }
}

/// Without `OpenTransportWeapon=` Phobos takes the weapon the passenger
/// selects against the transport's target.
#[test]
fn a_passenger_without_a_transport_weapon_selects_by_the_transports_target() {
    for (on, airborne, expected) in [
        (false, false, 1280),
        (false, true, 1280),
        (true, false, 1280),
        (true, true, 2048),
    ] {
        let (rules, mut sim, fortress, enemy) = battle_fortress(on, "10", &["FLAKT"]);
        if airborne {
            let position = &mut sim.substrate.entities.get_mut(enemy).unwrap().position;
            position.set_z_for_test(15);
            position.set_exact_z_leptons_for_test(Some(1560));
        }
        sim.substrate
            .entities
            .attack_target_mut_for_test(fortress)
            .unwrap()
            .set_for_test(Some(combat::TargetKind::Entity(enemy)));
        let range = combat::combat_weapon::weapon_range(
            sim.substrate.entities.get(fortress).unwrap(),
            rules.object("BFRT").unwrap(),
            0,
            &sim.substrate.entities,
            &rules,
            &sim.interner,
        );
        assert_eq!(range, expected, "recorded {on}, airborne {airborne}");
    }
}

/// The retail Battle Fortress with one passenger, against an enemy tank: its
/// own gun reaches 5.5 cells.
#[test]
fn retail_battle_fortress_ranges_by_passenger() {
    use crate::sim::game_entity::GameEntity;
    use crate::sim::passenger::PassengerRole;
    let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    for (rider, expected) in [
        ("E1", [1024, 1280]),
        ("GGI", [1024, 1408]),
        ("ENGINEER", [384, 1408]),
        ("ADOG", [384, 1408]),
        ("SPY", [-512, 1408]),
        ("IVAN", [384, 1408]),
        ("TERROR", [384, 1408]),
        ("TANY", [1408, 1408]),
        ("GHOST", [1408, 1408]),
        ("BORIS", [1408, 1408]),
        ("CLEG", [1280, 1280]),
        ("FLAKT", [1280, 1280]),
        ("INIT", [1152, 1152]),
        ("E2", [1024, 1024]),
        ("SHK", [768, 768]),
    ] {
        let ranges = [false, true].map(|recorded| {
            rules.set_phobos_for_test(recorded);
            rules.set_recording_for_test(recorded.then(a_recording));
            let mut entities = EntityStore::new();
            let mut fortress = GameEntity::test_default(1, "BFRT", "Americans", 4, 10);
            let mut cargo = crate::sim::passenger::PassengerCargo::new(5, 2.0);
            cargo.board_forced_chain(&[(2, 1.0)]);
            fortress.set_passenger_role_for_test(PassengerRole::transport(cargo));
            entities.insert(fortress);
            let mut inside = GameEntity::test_default_of_category(
                2,
                rider,
                "Americans",
                4,
                10,
                EntityCategory::Infantry,
            );
            inside.set_passenger_role_for_test(PassengerRole::inside_for_test(1, true));
            entities.insert(inside);
            entities.insert(GameEntity::test_default(3, "HTNK", "Russians", 16, 10));
            entities
                .attack_target_mut_for_test(1)
                .unwrap()
                .set_for_test(Some(combat::TargetKind::Entity(3)));
            combat::combat_weapon::weapon_range(
                entities.get(1).unwrap(),
                rules.object("BFRT").unwrap(),
                0,
                &entities,
                &rules,
                &crate::sim::intern::test_interner(),
            )
        });
        assert_eq!(ranges, expected, "{rider}");
    }
}

/// A loaded Battle Fortress ordered onto a tank twelve cells away drives up
/// and stops in the last cell of its range.
#[test]
fn a_recorded_battle_fortress_attacks_from_its_passengers_range() {
    use crate::sim::command::Command;
    for (riders, original, recorded) in [
        (&["E1"; 5][..], 3, 4),
        (&["GGI"; 5], 3, 5),
        (&["E1", "E1", "ENGINEER"], 1, 4),
    ] {
        for (on, expected) in [(false, original), (true, recorded)] {
            let (rules, mut sim, fortress, enemy) = battle_fortress(on, "5.5", riders);
            assert!(sim.apply_command(
                "Americans",
                &Command::Attack {
                    attacker_id: fortress,
                    target_id: enemy,
                },
                Some(&rules),
            ));
            let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
            for _ in 0..600 {
                let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            }
            let [at, to] = [fortress, enemy].map(|id| {
                let position = &sim.substrate.entities.get(id).unwrap().position;
                (position.rx() as i16, position.ry() as i16)
            });
            let distance = chebyshev(at, to);
            let what = format!("{riders:?}, recorded {on}: {at:?}");
            assert_eq!(distance, expected, "{what}");
            let health = sim.substrate.entities.health(enemy).unwrap().current();
            assert!(health < 30_000, "{what}: the enemy is hit");
        }
    }
}

/// Approach's NavQueue arm (`0x004D5A4D..0x004D5ABB`): out of range, the
/// first queued destination, an object as much as a Cell, is set (vt+0x480
/// with 0), leaves the queue and is the answer, ahead of any search.
#[test]
fn approach_takes_the_first_queued_destination_of_any_kind() {
    let rules = tank_rules();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5A4D);
    let spawn = |sim: &mut Simulation, owner: &str, rx: u16| {
        sim.spawn_object_at_height("TANK", owner, rx, 10, 0, 0, &rules)
            .expect("tank spawns")
    };
    let tank = spawn(&mut sim, "Americans", 4);
    let enemy = spawn(&mut sim, "Russians", 20);
    let escort = spawn(&mut sim, "Americans", 8);
    let queued = [NavTargetRef::object(escort), NavTargetRef::cell(5, 5)];
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(combat::TargetKind::Entity(enemy)));
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .navigation
        .set_nav_queue_for_test(queued.to_vec());

    let answer = sim
        .approach_foot_target(tank, &rules, None, &mut FrameEffects::default())
        .unwrap();

    let actor = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(answer, Some(queued[0]));
    assert_eq!(actor.navigation.nav_com(), Some(queued[0]));
    assert_eq!(actor.navigation.nav_queue(), &queued[1..]);
}

/// The search's In_Range memo answers as reading everything again does: the
/// same answer, state and stamps on the shared Dummy, for an ordinary tank,
/// whose candidates share one memo, and a CloseRange= one, whose candidates
/// keep nothing. A gun whose MinimumRange= every candidate is inside asks
/// In_Range of each candidate in turn. With its cell unallocated and an
/// exact point, what the search reads of the target meets the Dummy; there a
/// memo that kept those reads would leave out stamps, which the comparison
/// sees.
#[test]
fn the_approach_search_memo_answers_as_reading_again() {
    for (tank, gun) in [
        ("", ""),
        ("", "MinimumRange=6\n"),
        ("CloseRange=yes\n", ""),
        ("CloseRange=yes\n", "MinimumRange=6\n"),
    ] {
        let rules = tank_rules_with(tank, gun);
        for unallocated in [false, true] {
            let search = |keep: Option<bool>| {
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5F6F);
                let spawn = |sim: &mut Simulation, owner: &str, rx: u16| {
                    sim.spawn_object_at_height("TANK", owner, rx, 10, 0, 0, &rules)
                        .expect("tank spawns")
                };
                let mover = spawn(&mut sim, "Americans", 4);
                let enemy = spawn(&mut sim, "Russians", 20);
                if unallocated {
                    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
                    let (width, height) = (terrain.width(), terrain.height());
                    let allocated: Vec<(u16, u16)> = (0..height)
                        .flat_map(|y| (0..width).map(move |x| (x, y)))
                        .filter(|&cell| cell != (20, 10))
                        .collect();
                    terrain.test_set_native_allocated_cells(&allocated);
                    sim.substrate
                        .entities
                        .get_mut(enemy)
                        .unwrap()
                        .position
                        .set_exact_z_leptons_for_test(Some(0));
                }
                sim.substrate
                    .entities
                    .attack_target_mut_for_test(mover)
                    .unwrap()
                    .set_for_test(Some(combat::TargetKind::Entity(enemy)));
                let dummy = sim
                    .map
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .shared_cell_dummy();
                let (answer, stamps) = in_range::with_forced_keep(keep, || {
                    dummy.trace_stamps(|| {
                        sim.approach_foot_target(mover, &rules, None, &mut FrameEffects::default())
                    })
                });
                (answer, stamps, sim.state_hash())
            };
            let again = search(Some(false));
            let name = format!("{tank:?} {gun:?}, unallocated {unallocated}");
            assert!(again.0.is_ok(), "{name}: {:?}", again.0);
            assert_eq!(search(None), again, "{name}");
            if unallocated && tank.is_empty() {
                assert_ne!(search(Some(true)), again, "{name}: keeping every read");
            }
        }
    }
}

/// Parallel `ApproachBatch` matches serial `approach_target` bit-for-bit on a
/// clean arena, and rejects its cached cell if another unit occupies it first.
#[test]
fn batched_approach_matches_serial_and_rejects_occupied_cell() {
    let rules = tank_rules();
    let setup = || {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5B01);
        let mover = sim
            .spawn_object_at_height("TANK", "Americans", 4, 10, 0, 0, &rules)
            .expect("mover");
        let enemy = sim
            .spawn_object_at_height("TANK", "Russians", 20, 10, 0, 0, &rules)
            .expect("enemy");
        sim.substrate
            .entities
            .attack_target_mut_for_test(mover)
            .unwrap()
            .set_for_test(Some(combat::TargetKind::Entity(enemy)));
        sim.substrate
            .entities
            .mission_mut_for_test(mover)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        (sim, mover, enemy)
    };
    let (mut serial, mover_s, _enemy_s) = setup();
    serial.batch_path_searches();
    serial.approach_target(mover_s, &rules, None, &mut FrameEffects::default());

    let (mut batched, mover_b, _enemy_b) = setup();
    batched.batch_path_searches();
    let prepare = |batched: &mut crate::sim::world::Simulation, mover_b| {
        let initial_logic = vec![mover_b];
        let deferred = vec![0usize];
        answer_batched_approaches(
            batched.playfield_bounds(),
            batched.playfield_size_height(),
            &batched.substrate.occupancy,
            &batched.substrate.raw_cell_occupation,
            &batched.substrate.entities,
            &batched.substrate.voxel_anims,
            &batched.interner,
            &batched.terrain_objects,
            &batched.session,
            &batched.house_alliances,
            &*batched.team_script_vm,
            &batched.houses,
            &batched.map,
            &batched.trigger_runtime,
            batched.path_batch.is_some(),
            &mut batched.approach_threat_memos,
            &mut batched.approach_batch,
            &rules,
            None,
            &initial_logic,
            &deferred,
        );
    };
    prepare(&mut batched, mover_b);
    assert!(
        !batched.approach_batch.is_empty(),
        "ApproachBatch must populate an answer for a due Attack Foot"
    );
    batched.approach_target(mover_b, &rules, None, &mut FrameEffects::default());
    assert_eq!(
        batched
            .substrate
            .entities
            .get(mover_b)
            .unwrap()
            .navigation
            .nav_com(),
        serial
            .substrate
            .entities
            .get(mover_s)
            .unwrap()
            .navigation
            .nav_com(),
        "batched approach must choose the exact same cell as serial"
    );
    assert_eq!(batched.state_hash(), serial.state_hash());

    // A team can queue an attack before the visit promotes it. Planning
    // may anticipate that promotion but must leave the live order alone.
    let (mut queued, id, _) = setup();
    queued.batch_path_searches();
    let mission = queued.substrate.entities.mission_mut_for_test(id).unwrap();
    mission.set_current_for_test(MissionId::from_known(MissionType::Move), 0);
    mission.write_queue_and_clear_b8(MissionId::from_known(MissionType::Attack));
    let before = queued.state_hash();
    prepare(&mut queued, id);
    assert_eq!(queued.state_hash(), before);
    let planned = queued.approach_batch.answers[0].1.as_ref().unwrap();
    assert_eq!(planned.key.mission, Some(MissionType::Attack));
    let frame = queued.session.binary_frame();
    queued
        .substrate
        .entities
        .mission_mut_for_test(id)
        .unwrap()
        .promote_queue(frame);
    let mut live = queued.clone();
    live.approach_batch.clear();
    live.approach_target(id, &rules, None, &mut FrameEffects::default());
    queued.approach_target(id, &rules, None, &mut FrameEffects::default());
    assert_eq!(queued.state_hash(), live.state_hash());

    // Now verify that if the chosen cell becomes occupied before commit,
    // `try_apply_batched_approach` rejects it and recomputes cleanly.
    let chosen_cell = match serial
        .substrate
        .entities
        .get(mover_s)
        .unwrap()
        .navigation
        .nav_com()
        .expect("chosen nav cell")
    {
        NavTargetRef::Cell { rx, ry } => (rx, ry),
        other => panic!("expected cell nav target, got {other:?}"),
    };
    let (mut blocked, mover_k, _enemy_k) = setup();
    blocked.batch_path_searches();
    prepare(&mut blocked, mover_k);
    // Park a blocker tank on the previously chosen cell before commit.
    let _blocker = blocked
        .spawn_object_at_height(
            "TANK",
            "Americans",
            chosen_cell.0,
            chosen_cell.1,
            0,
            0,
            &rules,
        )
        .expect("blocker");
    blocked.approach_target(mover_k, &rules, None, &mut FrameEffects::default());
    let final_nav = blocked
        .substrate
        .entities
        .get(mover_k)
        .unwrap()
        .navigation
        .nav_com();
    assert_ne!(
        final_nav,
        Some(NavTargetRef::Cell {
            rx: chosen_cell.0,
            ry: chosen_cell.1
        }),
        "batched approach must reject a chosen cell that became occupied"
    );
}

/// If an earlier ring candidate was occupied at batch time (`skipped_for_raw_occ`)
/// and later vacates before commit, `take_validated_batched_approach` must reject
/// the stale second-choice plan and pick the newly vacated first-choice cell.
#[test]
fn batched_approach_rejects_second_choice_when_first_candidate_vacates() {
    let rules = tank_rules();
    let setup = || {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5B02);
        let mover = sim
            .spawn_object_at_height("TANK", "Americans", 4, 10, 0, 0, &rules)
            .expect("mover");
        let enemy = sim
            .spawn_object_at_height("TANK", "Russians", 20, 10, 0, 0, &rules)
            .expect("enemy");
        sim.substrate
            .entities
            .attack_target_mut_for_test(mover)
            .unwrap()
            .set_for_test(Some(combat::TargetKind::Entity(enemy)));
        sim.substrate
            .entities
            .mission_mut_for_test(mover)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        (sim, mover, enemy)
    };
    let (mut probe, mover_p, _) = setup();
    probe.approach_target(mover_p, &rules, None, &mut FrameEffects::default());
    let first_cell = match probe
        .substrate
        .entities
        .get(mover_p)
        .unwrap()
        .navigation
        .nav_com()
        .expect("first choice")
    {
        NavTargetRef::Cell { rx, ry } => (rx, ry),
        other => panic!("expected cell nav target, got {other:?}"),
    };

    // Park a blocker on `first_cell`, run batch so the planner skips it and picks
    // a second-choice cell, then vacate `first_cell` before commit.
    let (mut sim, mover, _) = setup();
    let blocker = sim
        .spawn_object_at_height(
            "TANK",
            "Americans",
            first_cell.0,
            first_cell.1,
            0,
            0,
            &rules,
        )
        .expect("blocker");
    sim.batch_path_searches();
    answer_batched_approaches(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        &sim.map,
        &sim.trigger_runtime,
        sim.path_batch.is_some(),
        &mut sim.approach_threat_memos,
        &mut sim.approach_batch,
        &rules,
        None,
        &[mover],
        &[0],
    );
    assert!(!sim.approach_batch.is_empty());
    // Vacate `first_cell` by clearing blocker's raw occupation bits.
    sim.substrate
        .raw_cell_occupation
        .clear_ground(first_cell.0, first_cell.1, 0xFF);
    let _ = blocker;
    sim.approach_target(mover, &rules, None, &mut FrameEffects::default());
    assert_eq!(
        sim.substrate
            .entities
            .get(mover)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::Cell {
            rx: first_cell.0,
            ry: first_cell.1,
        }),
        "batched approach must recompute and take the vacated first-choice cell"
    );
}

/// Phobos `ApproachTarget.PursuitTarget` (`0x4D57EA`): out of range, the
/// Target object itself, not a ring cell around it, is the destination.
#[test]
fn pursuit_target_sets_the_object_itself_as_the_approach_destination() {
    let rules = tank_rules_with("ApproachTarget.PursuitTarget=yes\n", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D57EA);
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 2, 8, 0, 0, &rules)
        .expect("tank spawns");
    let enemy = sim
        .spawn_object_at_height("TANK", "Russians", 20, 8, 0, 0, &rules)
        .expect("enemy spawns");
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(combat::TargetKind::Entity(enemy)));

    let answer = sim
        .approach_foot_target(tank, &rules, None, &mut FrameEffects::default())
        .expect("Approach runs");

    assert_eq!(answer, Some(NavTargetRef::object(enemy)));
    assert_eq!(
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::object(enemy))
    );
}

/// Phobos `ApproachTarget.StopWhenInRange` (`0x4D5A34`): a really moving
/// mover whose Target is already in range clears its NavCom and locomotor
/// motion, keeps the Target and does not search for a ring cell.
#[test]
fn stop_when_in_range_stops_a_moving_mover_and_keeps_its_target() {
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::DriveLocomotionRuntime;
    use crate::util::fixed_math::SIM_ONE;

    let rules = tank_rules_with("ApproachTarget.StopWhenInRange=yes\n", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5A34);
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 2, 8, 0, 0, &rules)
        .expect("tank spawns");
    let enemy = sim
        .spawn_object_at_height("TANK", "Russians", 4, 8, 0, 0, &rules)
        .expect("enemy spawns");
    let target = combat::TargetKind::Entity(enemy);
    let head = DriveCoord {
        x: 3 * 256 + 128,
        y: 8 * 256 + 128,
        z: 0,
    };
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(target));
    let actor = sim.substrate.entities.get_mut(tank).unwrap();
    actor.foot_speed.set_speed_fraction(SIM_ONE);
    assert!(
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default()
                    .with_destination_for_test(Some(head))
                    .with_head_to_for_test(Some(head))
            ))
    );
    actor
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(10, 8)));

    let answer = sim.approach_foot_target(tank, &rules, None, &mut FrameEffects::default());

    assert_eq!(answer, Ok(None));
    let actor = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(sim.substrate.entities.attack_target_of(tank), Some(target));
    assert_eq!(actor.navigation.nav_com(), None);
    let loco = actor.locomotor.as_ref().unwrap();
    assert_eq!(
        loco.track_destination(crate::sim::movement::track_process::TrackFamily::Drive),
        None,
        "StopMoving clears the destination"
    );
    assert_eq!(
        loco.track_head(crate::sim::movement::track_process::TrackFamily::Drive),
        Some(head),
        "AbortMotion (0x4DF0D0) clears NavCom only; the committed head is native-retained"
    );
}

/// `0x4D5A1A` sends an in-range mover outside the playfield to the NavQueue
/// arm instead of the epilogue, so the stop hook at `0x4D5A34` never runs.
/// A tank at the west end of a high bridge over a river, about to drive onto
/// it with an enemy beyond the far bank as its Target. The original compares
/// its firing cells with the river below the deck, finds none and drops the
/// Target; both recorded clients look from the deck and find one.
#[test]
fn a_recording_keeps_the_target_of_a_tank_driving_onto_a_bridge() {
    use crate::map::bridge_facts::{
        BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION,
    };
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::bridge_state::BridgeRuntimeState;
    use crate::sim::movement::track_process::TrackFamily;

    let river = 9..15u16;
    let search = |client: Option<CncnetClient>, batch: bool| {
        let mut rules = tank_rules();
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D669E);
        let water = (0..32).flat_map(|y| river.clone().map(move |x| (x, y)));
        crate::sim::arena_fixture::flood(&mut sim, &rules, 32, water);
        let mut terrain = sim.map.resolved_terrain.take().unwrap();
        terrain.test_set_high_bridge_set_starts(Some(100), None);
        for (x, y) in (0..32).flat_map(|y| (0..32).map(move |x| (x, y))) {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            let over_water = river.contains(&x);
            cell.level = if over_water { 0 } else { 4 };
            if y != 10 || !(8..16).contains(&x) {
                continue;
            }
            cell.bridge_facts.raw_flags = BRIDGE_FLAG_TRANSITION;
            cell.bridge_transition = true;
            cell.bridge_walkable = true;
            cell.bridge_deck_level = 4;
            if over_water {
                cell.bridge_facts.raw_flags |= BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_DIRECTION_ZERO;
                cell.has_bridge_deck = true;
            } else {
                cell.final_tile_index = 106;
                cell.final_sub_tile = 4;
            }
        }
        let bridges = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 300);
        sim.install_resolved_terrain_for_new_map(terrain);
        sim.map.bridge_state = Some(bridges);
        assert!(sim.rebuild_dynamic_navigation(&rules));

        let mut tank = |owner, x| {
            sim.spawn_object_at_height("TANK", owner, x, 10, 64, 4, &rules)
                .unwrap()
        };
        let (tank, enemy) = (tank("Americans", 8), tank("Russians", 24));
        let entities = &mut sim.substrate.entities;
        let drive = entities.get_mut(tank).unwrap().locomotor.as_mut().unwrap();
        assert!(drive.ensure_installed_track_state());
        let deck = DriveCoord::cell(9, 10, 416);
        assert!(drive.store_track_head(TrackFamily::Drive, Some(deck)));
        assert!(drive.store_track_valid(TrackFamily::Drive, true));
        entities
            .attack_target_mut_for_test(tank)
            .unwrap()
            .set_for_test(Some(combat::TargetKind::Entity(enemy)));
        entities
            .mission_mut_for_test(tank)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        assert!(!entities.status(tank).unwrap().on_bridge());
        if batch {
            sim.batch_path_searches();
            answer_batched_approaches(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                &sim.map,
                &sim.trigger_runtime,
                sim.path_batch.is_some(),
                &mut sim.approach_threat_memos,
                &mut sim.approach_batch,
                &rules,
                None,
                &[tank],
                &[0],
            );
            assert!(!sim.approach_batch.is_empty(), "the batch answers the tank");
        }
        sim.approach_target(tank, &rules, None, &mut FrameEffects::default());
        let target = sim.substrate.entities.attack_target_of(tank);
        let actor = sim.substrate.entities.get(tank).unwrap();
        (target.is_some(), actor.navigation.nav_com())
    };
    for batch in [false, true] {
        assert!(!search(None, batch).0, "batch {batch}");
        for client in [CncnetClient::V9_5_3, CncnetClient::V9_5_4] {
            let (kept, goal) = search(Some(client), batch);
            let far = matches!(goal, Some(NavTargetRef::Cell { rx, .. }) if (15..24).contains(&rx));
            assert!(kept && far, "{client:?}, batch {batch}: {kept}, {goal:?}");
        }
    }
}

#[test]
fn stop_when_in_range_skips_a_mover_outside_the_playfield() {
    let queued = NavTargetRef::cell(10, 8);
    let rules = tank_rules_with("ApproachTarget.StopWhenInRange=yes\n", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5A1A);
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 2, 8, 0, 0, &rules)
        .expect("tank spawns");
    let enemy = sim
        .spawn_object_at_height("TANK", "Russians", 4, 8, 0, 0, &rules)
        .expect("enemy spawns");
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(combat::TargetKind::Entity(enemy)));
    let actor = sim.substrate.entities.get_mut(tank).unwrap();
    actor.navigation.set_nav_queue_for_test(vec![queued]);
    sim.substrate
        .entities
        .status_mut_for_test(tank)
        .unwrap()
        .set_in_playfield_for_test(false);

    let answer = sim
        .approach_foot_target(tank, &rules, None, &mut FrameEffects::default())
        .expect("Approach runs");

    assert_eq!(answer, Some(queued));
    assert_eq!(
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .navigation
            .nav_com(),
        Some(queued)
    );
}

/// Phobos returns from the stop hook without stopping a limbo mover; the
/// native return still follows, so its retained NavCom stays.
#[test]
fn stop_when_in_range_does_not_stop_a_mover_in_limbo() {
    let rules = tank_rules_with("ApproachTarget.StopWhenInRange=yes\n", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5A34);
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 2, 8, 0, 0, &rules)
        .expect("tank spawns");
    let enemy = sim
        .spawn_object_at_height("TANK", "Russians", 4, 8, 0, 0, &rules)
        .expect("enemy spawns");
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(combat::TargetKind::Entity(enemy)));
    let actor = sim.substrate.entities.get_mut(tank).unwrap();
    actor
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(10, 8)));
    sim.substrate
        .entities
        .status_mut_for_test(tank)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);

    let answer = sim.approach_foot_target(tank, &rules, None, &mut FrameEffects::default());

    assert_eq!(answer, Ok(None));
    let actor = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(actor.navigation.nav_com(), Some(NavTargetRef::cell(10, 8)));
}

/// Banks at level 4 on both sides of a river (columns 9 to 14, level 0) with
/// a high bridge along row 10. A TANK stands on the bank cell before the
/// bridge, its Drive head on the first deck cell, and holds an enemy on the
/// far bank as its Target, out of range.
fn tank_entering_a_bridge(fixed: bool) -> (Simulation, RuleSet, u64, u64) {
    use crate::map::bridge_facts::{
        BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION,
    };
    use crate::sim::bridge_state::BridgeRuntimeState;
    use crate::sim::movement::track_process::TrackFamily;

    let mut rules = tank_rules();
    rules.general.fix_original_bugs = fixed;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D63D0);
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        32,
        (0..32).flat_map(|y| (9..15).map(move |x| (x, y))),
    );
    let mut terrain = sim.map.resolved_terrain.take().unwrap();
    terrain.test_set_high_bridge_set_starts(Some(100), None);
    for y in 0..32 {
        for x in 0..32 {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            let river = (9..15).contains(&x);
            cell.level = if river { 0 } else { 4 };
            if y == 10 && (8..16).contains(&x) {
                cell.bridge_facts.raw_flags = BRIDGE_FLAG_TRANSITION;
                cell.bridge_transition = true;
                cell.bridge_walkable = true;
                cell.bridge_deck_level = 4;
                if river {
                    cell.bridge_facts.raw_flags |=
                        BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_DIRECTION_ZERO;
                    cell.has_bridge_deck = true;
                } else {
                    cell.final_tile_index = 106;
                    cell.final_sub_tile = 4;
                }
            }
        }
    }
    let bridges = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 300);
    let [record] = bridges.endpoint_records() else {
        panic!("one bridge: {:?}", bridges.endpoint_records());
    };
    assert!(record.active);
    assert_eq!((record.endpoint_a, record.endpoint_b), ((8, 10), (15, 10)));
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.map.bridge_state = Some(bridges);
    assert!(sim.rebuild_dynamic_navigation(&rules));

    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 8, 10, 64, 4, &rules)
        .expect("tank");
    let enemy = sim
        .spawn_object_at_height("TANK", "Russians", 24, 10, 0, 4, &rules)
        .expect("enemy");
    let deck = DriveCoord::cell(9, 10, 416);
    let actor = sim.substrate.entities.get_mut(tank).unwrap();
    let locomotor = actor.locomotor.as_mut().unwrap();
    assert!(locomotor.ensure_installed_track_state());
    assert!(locomotor.store_track_head(TrackFamily::Drive, Some(deck)));
    assert!(locomotor.store_track_valid(TrackFamily::Drive, true));
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(combat::TargetKind::Entity(enemy)));
    sim.substrate
        .entities
        .mission_mut_for_test(tank)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
    let head = foot_navigation_coordinate(
        &sim.substrate.entities,
        sim.map.resolved_terrain.as_ref(),
        tank,
    )
    .unwrap();
    assert_eq!(coord_cell(head), (9, 10));
    assert!(!sim.substrate.entities.status(tank).unwrap().on_bridge());
    (sim, rules, tank, enemy)
}

/// The search of a tank about to drive onto a bridge. Natively its source
/// zone is the river's (`0x004D63D0`), so it drops the Target; with the fix it
/// is the deck's and the tank takes a firing cell on the far bank.
#[test]
fn a_tank_entering_a_bridge_keeps_its_target_with_the_fix() {
    for (fixed, batch) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut sim, rules, tank, enemy) = tank_entering_a_bridge(fixed);
        if batch {
            sim.batch_path_searches();
            answer_batched_approaches(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                &sim.map,
                &sim.trigger_runtime,
                sim.path_batch.is_some(),
                &mut sim.approach_threat_memos,
                &mut sim.approach_batch,
                &rules,
                None,
                &[tank],
                &[0],
            );
            assert!(!sim.approach_batch.is_empty(), "the batch answers the tank");
        }
        // Only this entry takes a batched answer.
        sim.approach_target(tank, &rules, None, &mut FrameEffects::default());
        let target = sim.substrate.entities.attack_target_of(tank);
        let nav = sim
            .substrate
            .entities
            .get(tank)
            .unwrap()
            .navigation
            .nav_com();
        let what = format!("fixed {fixed}, batch {batch}: {target:?}, {nav:?}");
        if fixed {
            let Some(NavTargetRef::Cell { rx, .. }) = nav else {
                panic!("{what}");
            };
            assert!((15..24).contains(&rx), "{what}");
            assert_eq!(target, Some(combat::TargetKind::Entity(enemy)), "{what}");
        } else {
            assert_eq!(target, None, "{what}");
        }
    }
}

/// A tank ordered to attack chases an enemy that drives away along the far
/// bank. The enemy gets far enough from the firing cell for the tank to search
/// again on its way; a search made while it drives onto the deck loses the
/// enemy, except in the fixed game. Several departures cover the mission's
/// drawn cadence.
#[test]
fn a_tank_chases_a_moving_target_over_a_bridge_with_the_fix() {
    use crate::sim::command::Command;
    let lost = |fixed: bool, departure: u32| {
        let (mut sim, rules, tank, enemy) = tank_entering_a_bridge(fixed);
        for id in [tank, enemy] {
            sim.uninit_with_context(id, crate::sim::world::UninitContext::new(&rules));
        }
        let tank = sim
            .spawn_object_at_height("TANK", "Americans", 3, 10, 64, 4, &rules)
            .expect("tank");
        let enemy = sim
            .spawn_object_at_height("TANK", "Russians", 19, 10, 0, 4, &rules)
            .expect("enemy");
        crate::sim::arena_fixture::discover(&mut sim, enemy);
        assert!(sim.apply_command(
            "Americans",
            &Command::Attack {
                attacker_id: tank,
                target_id: enemy,
            },
            Some(&rules),
        ));
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        for tick in 0..600u32 {
            if tick == departure {
                assert!(sim.apply_command(
                    "Russians",
                    &Command::Move {
                        entity_id: enemy,
                        target_rx: 30,
                        target_ry: 12,
                    },
                    Some(&rules),
                ));
            }
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            if sim.substrate.entities.attack_target_of(tank).is_none() {
                return true;
            }
            // Well onto the deck, out of the bank's reach.
            if sim.substrate.entities.get(tank).unwrap().position.rx() >= 12 {
                return false;
            }
        }
        panic!("the tank never crossed: fixed {fixed}, departure {departure}");
    };
    let departures = [5, 10, 20, 30, 40];
    let count = |fixed| departures.iter().filter(|&&at| lost(fixed, at)).count();
    assert_eq!(
        count(false),
        departures.len(),
        "the original loses the target"
    );
    assert_eq!(count(true), 0, "the fixed game keeps it");
}
