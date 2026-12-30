//! Head-on meetings in a narrow place, driven through whole frames.
use super::*;
use crate::map::resolved_terrain::IceTiles;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
use crate::sim::command::Command;
use crate::sim::movement::path_batch::batch_path_searches;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::{
    Simulation, SnapshotProcessState, batch_target_scans, path_grid_snapshot,
    retain_process_state_for_load,
};

const SIZE: u16 = 48;

fn rules(corridor: &str) -> RuleSet {
    rules_with(corridor, "")
}

/// The rules with more keys for the vehicle.
fn rules_with(corridor: &str, keys: &str) -> RuleSet {
    let ini = clear_ground_ini(&format!(
        "[General]\nAStarCorridor={corridor}\n[VehicleTypes]\n0=TANK\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\n\
         [TANK]\nStrength=300\nSpeed=6\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n{keys}"
    ));
    RuleSet::from_ini(&ini).expect("jam rules")
}

/// Two columns of six sent at each other through a passage two cells wide
/// and `depth` cells long. The second column belongs to `other`.
struct Jam {
    sim: Simulation,
    grid: PathGrid,
    west: Vec<u64>,
    east: Vec<u64>,
}

impl Jam {
    fn new(rules: &RuleSet, depth: u16, other: &str) -> Self {
        let mut sim = rival_arena_with_size(rules, 7, SIZE);
        let wall = 24 - depth / 2..24 - depth / 2 + depth;
        flood(
            &mut sim,
            rules,
            SIZE,
            wall.flat_map(|x| {
                (0..SIZE)
                    .filter(|y| !(24..26).contains(y))
                    .map(move |y| (x, y))
            }),
        );
        Self::meet(sim, rules, 0, other)
    }

    /// The same columns on two banks at level 4, with a river ten cells wide
    /// between them and a bridge of one lane along row 24.
    fn over_a_bridge(rules: &RuleSet) -> Self {
        use crate::map::bridge_facts::{
            BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION,
        };
        use crate::sim::bridge_state::BridgeRuntimeState;

        let mut sim = rival_arena_with_size(rules, 7, SIZE);
        let river = 19..29;
        let water = river.clone().flat_map(|x| (0..SIZE).map(move |y| (x, y)));
        flood(&mut sim, rules, SIZE, water);
        let mut terrain = sim.map.resolved_terrain.take().unwrap();
        terrain.test_set_high_bridge_set_starts(Some(100), None);
        for (x, y) in (0..SIZE).flat_map(|x| (0..SIZE).map(move |y| (x, y))) {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            let wet = river.contains(&x);
            cell.level = if wet { 0 } else { 4 };
            if y == 24 && (18..30).contains(&x) {
                cell.bridge_facts.raw_flags = BRIDGE_FLAG_TRANSITION;
                cell.bridge_transition = true;
                cell.bridge_walkable = true;
                cell.bridge_deck_level = 4;
                if wet {
                    cell.bridge_facts.raw_flags |=
                        BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_DIRECTION_ZERO;
                    cell.has_bridge_deck = true;
                } else {
                    cell.final_tile_index = 106;
                    cell.final_sub_tile = 4;
                }
            }
        }
        let bridges = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 300);
        assert_eq!(bridges.endpoint_records().len(), 1);
        sim.install_resolved_terrain_for_new_map(terrain);
        sim.map.bridge_state = Some(bridges);
        assert!(sim.rebuild_dynamic_navigation(rules));
        Self::meet(sim, rules, 4, "Americans")
    }

    /// The first passage with the land north of the road frozen over. The
    /// ice gives way only if the map runs ice.
    fn beside_ice(rules: &RuleSet, runs_ice: bool) -> Self {
        let mut jam = Self::new(rules, 6, "Americans");
        let terrain = jam.sim.map.resolved_terrain.as_mut().unwrap();
        if runs_ice {
            terrain.test_install_bundled_ice_catalog(IceTiles {
                ice: [100, 200, 300],
                water: 20,
                shore: 400,
            });
        }
        for (x, y) in (0..SIZE).flat_map(|x| (0..22).map(move |y| (x, y))) {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            if cell.land_type != LandType::Water.as_index() {
                cell.land_type = LandType::Ice.as_index();
            }
        }
        jam
    }

    /// Send the two columns off on ground at `level`.
    fn meet(mut sim: Simulation, rules: &RuleSet, level: u8, other: &str) -> Self {
        sim.map.overlay_grid = Some(OverlayGrid::new(SIZE, SIZE));
        let grid = path_grid_snapshot(&sim.map.path_grid)
            .map(|grid| (*grid).clone())
            .expect("arena grid");
        batch_path_searches(&mut sim.path_batch);
        batch_target_scans(&mut sim.scan_batch);
        let mut column = |owner: &str, x: u16, goal: u16| {
            let mut ids = Vec::new();
            for i in 0..2 {
                for y in 23..26 {
                    let id = sim
                        .spawn_object_at_height("TANK", owner, x + i, y, 0, level, rules)
                        .expect("spawns");
                    assert!(sim.apply_command(
                        owner,
                        &Command::Move {
                            entity_id: id,
                            target_rx: goal + i,
                            target_ry: y,
                        },
                        Some(rules)
                    ));
                    ids.push(id);
                }
            }
            ids
        };
        let west = column("Americans", 5, 40);
        let east = column(other, 41, 6);
        Self {
            sim,
            grid,
            west,
            east,
        }
    }

    fn run(&mut self, rules: &RuleSet, frames: u32) -> Vec<u64> {
        (0..frames)
            .map(|_| {
                self.sim
                    .advance_tick(&[], Some(rules), Some(&self.grid), None, 67);
                self.sim.state_hash()
            })
            .collect()
    }

    fn crossed(&self) -> usize {
        let x = |id: &u64| self.sim.substrate.entities.get(*id).unwrap().position.rx();
        self.west.iter().filter(|id| x(id) > 30).count()
            + self.east.iter().filter(|id| x(id) < 18).count()
    }

    fn trips(&self) -> &std::collections::BTreeMap<u64, Trip> {
        &self.sim.path_batch.as_ref().unwrap().trips
    }

    fn aside(&self) -> usize {
        self.trips().values().filter(|t| t.aside.is_some()).count()
    }

    /// Order a vehicle to `goal`.
    fn send(&mut self, rules: &RuleSet, id: u64, goal: Point) {
        let command = Command::Move {
            entity_id: id,
            target_rx: goal.0,
            target_ry: goal.1,
        };
        assert!(self.sim.apply_command("Americans", &command, Some(rules)));
    }

    fn at(&self, id: u64) -> Point {
        let position = &self.sim.substrate.entities.get(id).unwrap().position;
        (position.rx(), position.ry())
    }

    /// Run until a vehicle has pulled over.
    fn until_aside(&mut self, rules: &RuleSet) {
        for _ in 0..100 {
            self.run(rules, INTERVAL);
            if self.aside() != 0 {
                return;
            }
        }
        panic!("nobody backed out");
    }
}

#[test]
fn head_on_columns_back_out_and_both_get_through() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Americans");
    jam.until_aside(&rules);
    jam.run(&rules, 1500);
    assert_eq!(jam.crossed(), 12);
}

/// The front of both columns stops on the deck, so vehicles up there have to
/// back out along it.
#[test]
fn columns_that_meet_on_a_bridge_back_out_and_both_get_through() {
    let rules = rules("yes");
    let mut jam = Jam::over_a_bridge(&rules);
    let mut backed_off = false;
    for _ in 0..200 {
        jam.run(&rules, INTERVAL);
        backed_off |= jam
            .trips()
            .iter()
            .any(|(&id, trip)| trip.aside.is_some() && jam.sim.substrate.entities.on_bridge(id));
        if jam.crossed() == 12 {
            break;
        }
    }
    assert!(backed_off, "nobody left the deck");
    assert_eq!(jam.crossed(), 12);
}

/// Clicking again is the natural answer to a jam. It must not lose the
/// vehicles up on the deck, or start everyone's wait afresh.
#[test]
fn a_repeated_order_on_a_bridge_keeps_the_wait_and_still_clears_the_jam() {
    let rules = rules("yes");
    let mut jam = Jam::over_a_bridge(&rules);
    let stuck = |jam: &Jam| {
        let now = jam.sim.session.binary_frame();
        jam.trips()
            .iter()
            .filter(|(id, trip)| {
                jam.sim.substrate.entities.on_bridge(**id)
                    && now.wrapping_sub(trip.since) >= PATIENCE * 3 / 4
                    && distance(jam.at(**id), trip.at) <= SHUFFLE
            })
            .map(|(&id, trip)| (id, trip.goal, trip.since))
            .collect::<Vec<_>>()
    };
    let before = (0..100)
        .find_map(|_| {
            jam.run(&rules, INTERVAL);
            Some(stuck(&jam)).filter(|stuck| stuck.len() >= 2)
        })
        .expect("a jam on the deck");
    for id in [jam.west.clone(), jam.east.clone()].concat() {
        if let Some(goal) = jam.trips().get(&id).map(|trip| trip.goal) {
            jam.send(&rules, id, goal);
        }
    }
    assert_eq!(stuck(&jam), before);
    jam.run(&rules, 3000);
    assert_eq!(jam.crossed(), 12);
}

#[test]
fn vehicles_that_idle_on_area_guard_take_their_order_up_again() {
    let rules = rules_with(
        "yes",
        "DefaultToGuardArea=yes\nPrimary=Gun\n[Gun]\nDamage=10\nROF=20\nRange=4\n\
         Projectile=Shell\nWarhead=HE\n[Shell]\nROT=0\n[HE]\nCellSpread=0\n",
    );
    let mut jam = Jam::new(&rules, 6, "Americans");
    let goals: Vec<_> = jam.trips().iter().map(|(&id, t)| (id, t.goal)).collect();
    let guarding = |jam: &Jam| {
        jam.trips().iter().any(|(&id, trip)| {
            let entities = &jam.sim.substrate.entities;
            trip.aside.is_some()
                && entities.mission(id).unwrap().current().known() == Some(MissionType::AreaGuard)
                && entities.get(id).unwrap().archive_target().is_some()
        })
    };
    assert!(
        (0..100).any(|_| {
            jam.run(&rules, INTERVAL);
            guarding(&jam)
        }),
        "nobody idled on Area Guard beside the road"
    );
    jam.run(&rules, 1500);
    // Nor do they go back to guard the spot they waited at.
    for _ in 0..4 {
        assert_eq!(jam.crossed(), 12);
        for &(id, goal) in &goals {
            assert!(distance(jam.at(id), goal) <= PARKING);
        }
        jam.run(&rules, 200);
    }
}

/// Only time spent in a jam counts, not time spent idle.
#[test]
fn an_order_to_an_idle_vehicle_starts_a_fresh_wait() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Americans");
    jam.run(&rules, 30);
    let id = jam.west[0];
    let order = jam.trips()[&id].clone();
    // The order again, on a vehicle that made no headway since frame 0.
    let repeat = |jam: &mut Jam| {
        let trip = Trip {
            at: jam.at(id),
            since: 0,
            ..order.clone()
        };
        let batch = jam.sim.path_batch.as_mut().unwrap();
        batch.trips.insert(id, trip);
        jam.send(&rules, id, order.goal);
        jam.trips()[&id].since
    };
    assert_eq!(repeat(&mut jam), 0);
    let stop = Command::Stop { entity_id: id };
    assert!(jam.sim.apply_command("Americans", &stop, Some(&rules)));
    jam.run(&rules, 60);
    let now = jam.sim.session.binary_frame();
    assert_eq!(repeat(&mut jam), now);
}

/// A miner on its way to a refinery is bound for the building itself.
#[test]
fn a_column_makes_room_for_a_stuck_one_bound_for_an_object() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Americans");
    jam.run(&rules, 180);
    let post = jam
        .sim
        .spawn_object_at_height("E1", "Americans", 3, 24, 0, 0, &rules)
        .expect("spawns");
    for id in jam.east.clone() {
        jam.sim.path_batch.as_mut().unwrap().cancel_arrival(id);
        let actor = jam.sim.substrate.entities.get_mut(id).unwrap();
        actor
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::object(post)));
    }
    jam.until_aside(&rules);
}

#[test]
fn a_miner_never_leaves_the_road_to_wait() {
    let rules = rules_with("yes", "Harvester=yes\n");
    let mut jam = Jam::new(&rules, 6, "Americans");
    for _ in 0..60 {
        jam.run(&rules, INTERVAL);
        assert!(jam.trips().is_empty());
    }
}

/// Attack-moving vehicles do not back out themselves, but the others make
/// room for them once they have stood still too.
#[test]
fn a_column_makes_room_for_a_stuck_one_on_another_order() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Americans");
    for id in jam.east.clone() {
        let goal = jam.trips()[&id].goal;
        let command = Command::AttackMove {
            entity_id: id,
            target: None,
            destination: Some(crate::sim::combat::TargetKind::Cell(goal.0, goal.1)),
        };
        assert!(jam.sim.apply_command("Americans", &command, Some(&rules)));
        assert!(!jam.trips().contains_key(&id));
    }
    jam.until_aside(&rules);
    let now = jam.sim.session.binary_frame();
    let standing = &jam.sim.path_batch.as_ref().unwrap().standing;
    assert!(
        standing
            .values()
            .any(|stand| now.wrapping_sub(stand.since) >= PATIENCE)
    );
    jam.run(&rules, 1500);
    assert_eq!(jam.crossed(), 12);
}

#[test]
fn only_a_vehicle_that_has_stood_still_counts_as_stuck() {
    let first = Stand::next(None, (10, 10), 100);
    assert_eq!(first.since, 100);
    let shuffled = Stand::next(Some(&first), (12, 9), 300);
    assert_eq!(shuffled, first);
    let moved = Stand::next(Some(&shuffled), (13, 10), 315);
    assert_eq!((moved.at, moved.since), ((13, 10), 315));
}

/// A goal somebody stands on is replaced by a free cell near it.
#[test]
fn a_vehicle_bound_for_an_occupied_cell_is_still_watched() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Americans");
    // The columns set out from the cells the others are bound for.
    jam.run(&rules, 120);
    for (id, trip) in jam.trips().clone() {
        jam.sim
            .spawn_object_at_height("E1", "Americans", trip.goal.0, trip.goal.1, 0, 0, &rules)
            .expect("spawns");
        jam.send(&rules, id, trip.goal);
    }
    jam.until_aside(&rules);
    let redirected = jam.trips().iter().any(|(&id, trip)| {
        let actor = jam.sim.substrate.entities.get(id).unwrap();
        let goal = NavTargetRef::cell(trip.goal.0, trip.goal.1);
        trip.aside.is_none() && trip.under_way(actor) && actor.navigation.nav_com() != Some(goal)
    });
    assert!(redirected, "every goal was free");
    jam.run(&rules, 1500);
    assert_eq!(jam.crossed(), 12);
}

#[test]
fn a_new_order_replaces_the_wait_and_the_old_goal() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Americans");
    jam.until_aside(&rules);
    let aside = |jam: &Jam| {
        let (&id, trip) = jam.trips().iter().find(|(_, t)| t.aside.is_some()).unwrap();
        (id, trip.goal)
    };
    let (id, old) = aside(&jam);
    // Back the way it came, away from everyone.
    let new = (if old.0 > 24 { 4 } else { 43 }, 42);
    jam.send(&rules, id, new);
    let trip = jam.trips().get(&id).expect("a long move");
    assert_eq!((trip.goal, trip.aside, trip.tries), (new, None, 0));
    jam.run(&rules, 1500);
    assert_eq!(jam.at(id), new);
}

#[test]
fn only_the_slot_of_the_order_itself_is_kept() {
    let owner = InternedId::from_index(0);
    let slot = |goal| formation_arrival::Arrival::new(owner, goal, 0, 900);
    let mut trip = Trip {
        owner,
        goal: (40, 24),
        at: (10, 24),
        since: 0,
        tries: 1,
        jammed: true,
        aside: None,
        slot: Some(slot((40, 24))),
    };
    let mut arrivals = BTreeMap::from([(7, slot((8, 28)))]);
    let kept = trip.take_slot(7, &mut arrivals).expect("its own slot");
    assert_eq!(kept.goal(), (40, 24));
    assert!(arrivals.is_empty());
    arrivals.insert(7, slot((8, 28)));
    assert!(trip.take_slot(7, &mut arrivals).is_none());
    arrivals.insert(7, slot((41, 24)));
    assert!(trip.take_slot(7, &mut arrivals).is_some());
}

#[test]
fn nobody_pulls_over_onto_ice_that_can_give_way() {
    let rules = rules("yes");
    let places = |runs_ice| {
        let mut jam = Jam::beside_ice(&rules, runs_ice);
        let mut places = BTreeSet::new();
        for _ in 0..200 {
            jam.run(&rules, INTERVAL);
            places.extend(jam.trips().values().filter_map(|trip| trip.aside));
        }
        assert_eq!(jam.crossed(), 12);
        places
    };
    // Without the danger both sides of the road serve.
    assert!(places(false).iter().any(|place| place.1 < 22));
    let safe = places(true);
    assert!(!safe.is_empty() && safe.iter().all(|place| place.1 >= 22));
}

#[test]
fn original_movement_never_backs_out() {
    let rules = rules("no");
    let mut jam = Jam::new(&rules, 6, "Americans");
    for _ in 0..60 {
        jam.run(&rules, INTERVAL);
        assert!(jam.trips().is_empty());
    }
}

#[test]
fn drivers_stand_their_ground_against_an_enemy_column() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Russians");
    for _ in 0..60 {
        jam.run(&rules, INTERVAL);
        assert_eq!(jam.aside(), 0);
    }
}

#[test]
fn a_driver_shut_in_on_its_way_off_the_road_still_counts_as_traffic() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Americans");
    jam.until_aside(&rules);
    let (id, at) = {
        let (&id, trip) = jam
            .trips()
            .iter()
            .find(|(_, trip)| trip.aside.is_some())
            .unwrap();
        (id, trip.at)
    };
    // Its place is out of reach and its order to go there has run out.
    let far = (at.0, at.1 + 9);
    let batch = jam.sim.path_batch.as_mut().unwrap();
    batch.trips.get_mut(&id).unwrap().aside = Some(far);
    let actor = jam.sim.substrate.entities.get_mut(id).unwrap();
    actor.navigation.set_nav_com_for_test(None);
    jam.run(&rules, INTERVAL);
    assert_ne!(jam.trips()[&id].aside, Some(far));
}

#[test]
fn a_stop_ends_the_wait() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Americans");
    jam.until_aside(&rules);
    let id = *jam
        .trips()
        .iter()
        .find(|(_, trip)| trip.aside.is_some())
        .unwrap()
        .0;
    assert!(
        jam.sim
            .apply_command("Americans", &Command::Stop { entity_id: id }, Some(&rules))
    );
    assert!(!jam.trips().contains_key(&id));
    jam.run(&rules, 300);
    let actor = jam.sim.substrate.entities.get(id).unwrap();
    assert_eq!(actor.navigation.nav_com(), None);
}

/// The game after a save and a load.
fn reloaded(jam: &Jam, rules: &RuleSet) -> Jam {
    let bytes = GameSnapshot::save(&jam.sim, 0, 0, "jam", 0);
    let mut sim = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.session,
        &mut sim.main_rng,
        &mut sim.mapgen_rng,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        SnapshotProcessState::Live(&jam.sim),
    );
    sim.restore_after_snapshot_load().unwrap();
    sim.rebuild_caches_after_load(
        jam.sim.map.resolved_terrain.as_ref().unwrap().clone(),
        jam.sim.terrain_speed_config().clone(),
        rules,
    );
    sim.restore_map_authority_after_snapshot_load(rules, &OverlayTypeRegistry::empty(), None)
        .unwrap();
    sim.resolve_type_handles(rules);
    Jam {
        sim,
        grid: jam.grid.clone(),
        west: jam.west.clone(),
        east: jam.east.clone(),
    }
}

#[test]
fn a_save_made_while_vehicles_are_pulled_over_still_clears_the_jam() {
    let rules = rules("yes");
    let mut jam = Jam::new(&rules, 6, "Americans");
    jam.until_aside(&rules);
    let searches = |jam: &Jam| {
        jam.sim
            .state_hash_owners()
            .into_iter()
            .find(|(part, _)| *part == "batching")
    };
    let mut loaded = reloaded(&jam, &rules);
    assert_eq!(loaded.aside(), jam.aside());
    assert!(searches(&jam).is_some());
    assert_eq!(searches(&loaded), searches(&jam));
    // Players who load the same save stay in step.
    let mut peer = reloaded(&jam, &rules);
    assert_eq!(loaded.run(&rules, 1500), peer.run(&rules, 1500));
    assert_eq!(loaded.crossed(), 12);
}

#[test]
fn backing_out_does_not_depend_on_the_thread_count() {
    let rules = rules("yes");
    let run = |threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("a worker pool")
            .install(|| {
                let mut jam = Jam::new(&rules, 6, "Americans");
                let hashes = jam.run(&rules, 900);
                assert!(jam.trips().values().any(|trip| trip.tries > 0));
                hashes
            })
    };
    assert_eq!(run(1), run(4));
}

#[test]
fn exactly_one_of_two_opposing_drivers_yields() {
    let driver = |id, at, goal| Driver {
        id,
        owner: InternedId::from_index(0),
        at,
        on_bridge: false,
        goal,
        stuck: true,
    };
    for (dx, dy) in DIRECTION_DELTAS {
        let far = |sign: i32| ((50 + sign * 20 * dx) as u16, (50 + sign * 20 * dy) as u16);
        let a = driver(1, far(-1), far(1));
        let b = driver(2, far(1), far(-1));
        assert_ne!(yields(&a, &b), yields(&b, &a), "along {dx},{dy}");
    }
}
