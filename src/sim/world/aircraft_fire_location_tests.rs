use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::vision::OwnerVisibility;
use crate::sim::world::aircraft_move::aircraft_find_attack_cell;
use crate::sim::world::fly_landing::foot_land_zone_clear;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_next_stable_object_id_for_test;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_playfield_bounds_for_test;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_playfield_size_height_for_test;
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

fn xyz(input: &Value, key: &str, default: [i32; 3]) -> [i32; 3] {
    input[key].as_array().map_or(default, |a| {
        std::array::from_fn(|n| a[n].as_i64().unwrap() as i32)
    })
}

fn insert(
    sim: &mut Simulation,
    id: u64,
    name: &str,
    category: EntityCategory,
    point: [i32; 3],
    marked: bool,
) {
    let owner = sim.interner.intern("AIRCRAFT_OWNER");
    let kind = sim.interner.intern(name);
    let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
        id,
        (point[0] / 256) as u16,
        (point[1] / 256) as u16,
        0,
        0,
        owner,
        crate::sim::combat::Health::new(100),
        kind,
        category,
        0,
        5,
        true,
    );
    entity
        .position
        .set_sub_x_for_test(SimFixed::from_num(point[0] % 256));
    entity
        .position
        .set_sub_y_for_test(SimFixed::from_num(point[1] % 256));
    entity.position.set_exact_z_leptons_for_test(Some(point[2]));
    sim.substrate.entities.insert_pair((entity, hot));
    let status = sim.substrate.entities.status_mut_for_test(id).unwrap();
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_cell_marked_for_test(marked);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id().max(id + 1));
}

fn fixture(input: &Value) -> (Simulation, RuleSet) {
    fixture_with_art(input, &IniFile::empty())
}

fn fixture_with_art(input: &Value, art: &IniFile) -> (Simulation, RuleSet) {
    let passengers = input["passengers"].as_array().cloned().unwrap_or_default();
    let mut definitions = String::new();
    let mut registered = String::new();
    for (n, passenger) in passengers.iter().enumerate() {
        registered.push_str(&format!("{}=PAX{n}\n", n + 3));
        definitions.push_str(&format!(
            "[PAX{n}]\nStrength=100\nWeaponCount=2\nTurretCount={}\n",
            passenger["turrets"].as_i64().unwrap_or(0)
        ));
        let mut weapons = String::new();
        for (key, prefix) in [("ranges", ""), ("elite_ranges", "Elite")] {
            let values = passenger[key].as_array().cloned().unwrap_or_else(|| {
                if key == "ranges" {
                    vec![json!(1024)]
                } else {
                    vec![]
                }
            });
            for (slot, value) in values.iter().enumerate() {
                if let Some(range) = value.as_i64() {
                    let name = format!("PAX{n}{prefix}{slot}");
                    let key = if passenger["turrets"].as_i64().unwrap_or(0) > 0 {
                        format!("{prefix}Weapon{}", slot + 1)
                    } else {
                        format!(
                            "{prefix}{}",
                            if slot == 0 { "Primary" } else { "Secondary" }
                        )
                    };
                    definitions.push_str(&format!("{key}={name}\n"));
                    weapons.push_str(&format!(
                        "[{name}]\nDamage=1\nRange={}\n",
                        range as f64 / 256.0
                    ));
                }
            }
        }
        definitions.push_str(&weapons);
    }
    // The oracle supplies a zero-filled Type packet rather than constructing
    // TechnoTypeClass. Match its flat Fly matrix instead of INI defaults.
    let ini = format!(
        "[General]\nFlightLevel=1500\n[AircraftTypes]\n0=TEST\n[VehicleTypes]\n0=TARGET\n1=DEST\n2=BLOCKER\n{registered}\
         [BuildingTypes]\n0=BUILDING\n[BUILDING]\nFoundation=1x1\n\
         [TEST]\nStrength=100\nSpeed=8\nAmmo=2\nLandable=yes\nLocomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         PitchAngle=0\nPitchSpeed=0\nRollAngle=0\n\
         Primary={}\n{}AirportBound={}\nCarryall={}\nSpawned={}\nOpenTopped={}\nFighter={}\n\
         [TARGET]\nStrength=100\n[DEST]\nStrength=100\n\
         [BLOCKER]\nStrength=100\nSpawned={}\nSpawns=TEST\nSpawnsNumber=1\n\
         [PRIMARY]\nDamage=1\nRange={}\nProjectile=PROJECTILE\n\
         [ELITE]\nDamage=1\nRange={}\nProjectile=PROJECTILE\n\
         [PROJECTILE]\nROT={}\nInviso={}\n{definitions}",
        if input["weapon"].as_bool().unwrap_or(true) {
            "PRIMARY"
        } else {
            "none"
        },
        if input["elite_weapon"].as_bool().unwrap_or(true) {
            "ElitePrimary=ELITE\n"
        } else {
            ""
        },
        input["airport_bound"].as_bool().unwrap_or(false),
        input["carryall"].as_bool().unwrap_or(false),
        input["spawned"].as_bool().unwrap_or(false),
        input["open_topped"].as_bool().unwrap_or(false),
        input["fighter"].as_bool().unwrap_or(false),
        input["blocker_spawned"].as_bool().unwrap_or(false),
        input["range"].as_i64().unwrap_or(1536) as f64 / 256.0,
        input["elite_range"].as_i64().unwrap_or(2304) as f64 / 256.0,
        input["rot"].as_i64().unwrap_or(3),
        input["inviso"].as_bool().unwrap_or(false),
    );
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&ini), art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(art));
    let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap_or(31));
    sim.session.set_map_width_for_test(128);
    sim.session.set_map_height_for_test(128);
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
            input["game_mode"].as_u64().unwrap_or(1) != 0,
        ),
    );
    let local = input["local"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![json!(0), json!(0), json!(64), json!(64)]);
    sim.playfield_bounds = Some(
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
            64,
            local[0].as_i64().unwrap() as i32,
            local[1].as_i64().unwrap() as i32,
            local[2].as_i64().unwrap() as i32,
            local[3].as_i64().unwrap() as i32,
        ),
    );
    super::super::lifecycle_tests::install_common_raw_terrain(&mut sim, 128, 128, 0, None);
    insert(
        &mut sim,
        1,
        "TEST",
        EntityCategory::Aircraft,
        xyz(input, "aircraft", [10368, 16512, 500]),
        input["include_self"].as_bool().unwrap_or(true),
    );
    // Native TARGET/DEST are not members of the supplied Foot vector. Their
    // physical centers remain readable; unmarked entries give the same search
    // scan here. include_self=false is likewise a membership contrast only,
    // not a claim that a live object's native registry has this history.
    let foot = input["target_flags"].as_i64().unwrap_or(5) & 4 != 0;
    insert(
        &mut sim,
        2,
        if foot { "TARGET" } else { "BUILDING" },
        if foot {
            EntityCategory::Unit
        } else {
            EntityCategory::Structure
        },
        xyz(input, "target", [16512, 16512, 0]),
        false,
    );
    insert(
        &mut sim,
        3,
        "DEST",
        EntityCategory::Unit,
        xyz(input, "destination", [20608, 16512, 0]),
        false,
    );
    if input["target_has_destination"].as_bool().unwrap_or(false) {
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Object { id: 3 }));
    }
    let owner = sim.substrate.entities.get_mut(1).unwrap();
    owner
        .veterancy
        .set_rank_for_test((input["veterancy"].as_u64().unwrap_or(0) * 100) as u16);
    if input["flag_3d4"].as_bool().unwrap_or(false) {
        owner.seldom.mission_only.mark();
    }
    if input["carryall_target"].as_bool().unwrap_or(false) {
        owner
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Object { id: 4 }));
    }
    if input.get("blocker").is_some() {
        insert(
            &mut sim,
            4,
            "BLOCKER",
            EntityCategory::Unit,
            xyz(input, "blocker", [1, 1, 0]),
            true,
        );
        if input["blocker_spawn_manager"].as_bool().unwrap_or(false) {
            let manager = crate::sim::spawn_manager::init_spawn_manager(
                rules.object("BLOCKER").unwrap(),
                &rules,
                &mut sim.interner,
                100,
            );
            assert!(manager.is_some());
            sim.substrate.spawn_managers.install(4, *manager.unwrap());
        }
        if input.get("blocker_cells").is_some() {
            // Let Mark(DOWN) publish the native packet's explicit ground-list
            // member; insert() already supplied the independent marked byte.
            sim.substrate
                .entities
                .status_mut_for_test(4)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(false);
            sim.add_entity_occupancy(4);
        }
    }
    if let Some(reservations) = input["reserved"].as_array() {
        for (n, cell) in reservations.iter().enumerate() {
            let id = 10 + n as u64;
            insert(
                &mut sim,
                id,
                "TARGET",
                EntityCategory::Unit,
                [1, 1, 0],
                input["reservation_marked"].as_bool().unwrap_or(true),
            );
            let (e, status) = sim.substrate.entities.get_mut_with_status_for_test(id).unwrap();
            status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(input["reservation_limbo"].as_bool().unwrap_or(false));
            e.navigation.set_nav_com_for_test(Some(NavTargetRef::cell(
                cell[0].as_u64().unwrap() as u16,
                cell[1].as_u64().unwrap() as u16,
            )));
        }
    }
    let mut cargo = PassengerCargo::new(100, 0.0);
    for (n, passenger) in passengers.iter().enumerate().rev() {
        let id = 500 + n as u64;
        insert(
            &mut sim,
            id,
            &format!("PAX{n}"),
            EntityCategory::Unit,
            [1, 1, 0],
            true,
        );
        let (e, status) = sim.substrate.entities.get_mut_with_status_for_test(id).unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
        e.veterancy
            .set_rank_for_test((passenger["veterancy"].as_u64().unwrap_or(0) * 100) as u16);
        e.set_gunner_selection_for_test(passenger["current"].as_i64().unwrap_or(0) as i32, -1);
        cargo.board_forced_chain(&[(id, 1.0)]);
    }
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::transport(cargo));
    // The original global Cell flags belong to CurrentHouse, even when the
    // searching aircraft belongs to a different house. No UI cache is built.
    let viewer = sim.interner.intern("CURRENT_HOUSE");
    sim.session.set_current_house_for_test(Some(viewer));
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            viewer, 0, None, true, 0, 1,
        ));
    let mut view = serde_json::to_value(OwnerVisibility::new(128, 128)).unwrap();
    for cell in view["ground_flags"].as_array_mut().unwrap() {
        *cell = json!(if input["visible"].as_bool().unwrap_or(true) {
            16
        } else {
            0
        });
    }
    for (key, flag) in [
        ("hidden", 0),
        ("revealed", input["reveal_bits"].as_u64().unwrap_or(16)),
    ] {
        if let Some(cells) = input[key].as_array() {
            for cell in cells {
                let index =
                    cell[1].as_u64().unwrap() as usize * 128 + cell[0].as_u64().unwrap() as usize;
                view["ground_flags"][index] = json!(flag);
            }
        }
    }
    sim.fog
        .by_owner_mut_for_test()
        .insert(viewer, serde_json::from_value(view).unwrap());
    (sim, rules)
}

pub(super) fn reengagement_fixture(input: &Value) -> (Simulation, RuleSet) {
    reengagement_fixture_with_art(input, &IniFile::empty())
}

pub(super) fn reengagement_fixture_with_art(input: &Value, art: &IniFile) -> (Simulation, RuleSet) {
    use crate::sim::ammo::TechnoAmmo;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionLeafState};
    use crate::sim::movement::locomotor::LocomotorState;
    let mut case = input.clone();
    case["open_topped"] = json!(input["open_transport"].as_bool().unwrap_or(false));
    let (mut sim, mut rules) = fixture_with_art(&case, art);
    rules.general.blockage_path_delay_ticks = 11;
    rules.mission_control =
        crate::rules::mission_data::MissionControl::from_ini(&IniFile::from_str(&format!(
            "[Attack]\nRate={}\n",
            input["rate"].as_f64().unwrap_or(0.016)
        )));
    sim.session.set_binary_frame_for_test(100);
    if input["open_transport"].as_bool().unwrap_or(false) {
        insert(
            &mut sim,
            4,
            "TEST",
            EntityCategory::Aircraft,
            [1, 1, 0],
            false,
        );
    }
    // Native target's virtual +4C resolves through its supplied Fly receiver.
    sim.substrate.entities.get_mut(2).unwrap().locomotor = Some(LocomotorState::from_object_type(
        rules.object("TEST").unwrap(),
        0,
    ));
    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(
            (!input["null_target"].as_bool().unwrap_or(false))
                .then(|| crate::sim::combat::TargetKind::Entity(2)),
        );
    let (entity, mission) = sim.substrate.entities.get_mut_with_mission(1).unwrap();
    mission.apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: MissionId::from_raw(1),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 1,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(100),
        });
    entity.mission_leaf = MissionLeafState::aircraft_raw_for_test(1, 1);
    let mut ammo = TechnoAmmo::new(2);
    ammo.set_current_for_test(input["ammo"].as_i64().unwrap_or(2) as i32);
    if input["pending"].as_bool().unwrap_or(false) {
        ammo.begin_release();
    }
    entity.install_ammo_for_test(Some(ammo));
    entity
        .navigation
        .set_nav_com_aux_for_test(Some(NavTargetRef::Object { id: 2 }));
    entity.navigation.set_nav_com_for_test(
        input["old_nav"]
            .as_bool()
            .unwrap_or(false)
            .then(|| NavTargetRef::cell(32, 32)),
    );
    let mut lift = crate::sim::locomotor_lift_state::LocomotorLift::default();
    lift.set_swap_active_for_test(input["swap"].as_bool().unwrap_or(false));
    if input["open_transport"].as_bool().unwrap_or(false) {
        entity.set_passenger_role_for_test(PassengerRole::inside_for_test(4, true));
    }
    if input["bunker"].as_bool().unwrap_or(false) {
        entity
            .bunker
            .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(2));
    }
    let path = entity.navigation.path_runtime_mut();
    path.set_movement_timer_for_test(crate::sim::timer::CdTimer::from_raw(7, 23));
    path.set_blocked_timer_for_test(crate::sim::timer::CdTimer::from_raw(9, 29));
    path.set_retries_left_for_test(19);
    path.set_path_blocked_for_test(true);
    let mut loco = LocomotorState::from_object_type(rules.object("TEST").unwrap(), 0);
    loco.set_powered_for_test(input["powered"].as_bool().unwrap_or(true));
    loco.set_fly_target_height(37);
    loco.fly_runtime_mut().unwrap().retain_destination(
        DriveCoord {
            x: 8192,
            y: 8192,
            z: 1500,
        },
        None,
        || unreachable!(),
    );
    entity.locomotor = Some(loco);
    sim.substrate.entities.set_lift_for_test(1, lift);
    sim.set_logic_order_for_test(vec![1]);
    (sim, rules)
}

// Compare the entire world except for the temporary shared destination.
// Stock loads clear it even if the next attack leaves navigation untouched.
fn assert_stock_aircraft_state(live: &Simulation, restored: &Simulation) {
    let mut expected = live.clone();
    let nav = &mut expected.substrate.entities.get_mut(1).unwrap().navigation;
    nav.clear_nav_com_aux();
    let loaded_nav = &restored.substrate.entities.get(1).unwrap().navigation;
    assert_eq!(loaded_nav.nav_com_aux(), None);
    assert_eq!(expected.state_hash(), restored.state_hash());
}

pub(super) fn check_aircraft_dispatch(
    live: &mut Simulation,
    row: &Value,
    dispatch: impl Fn(&mut Simulation),
) {
    let saved = GameSnapshot::save(live, 0, 0, "aircraft dispatch", 0);
    let mut restored = GameSnapshot::load(&saved).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    // Use the same random stream to isolate the mission and navigation state.
    restored.scenario_rng = live.scenario_rng.clone();

    let nav = &live.substrate.entities.get(1).unwrap().navigation;
    assert_eq!(nav.nav_com_aux(), Some(NavTargetRef::Object { id: 2 }));
    assert_stock_aircraft_state(live, &restored);

    dispatch(live);
    assert_reengagement(live, row, row["aux"].as_bool().unwrap());
    dispatch(&mut restored);
    assert_reengagement(&mut restored, row, false);
    assert_stock_aircraft_state(live, &restored);
}

fn assert_reengagement(sim: &mut Simulation, row: &Value, expected_aux: bool) {
    let (entity, hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    let nav = match entity.navigation.nav_com() {
        Some(NavTargetRef::Cell { rx, ry }) => json!([rx, ry]),
        Some(NavTargetRef::Object { id: 2 }) => json!("target"),
        None => Value::Null,
        other => panic!("unexpected NavCom: {other:?}"),
    };
    let Some(sub_state) = crate::sim::aircraft::attack_state(entity, hot.mission()) else {
        panic!("Attack must remain active");
    };
    let fly = entity.locomotor.as_ref().unwrap().fly_runtime().unwrap();
    let point = fly.destination();
    let path = entity.navigation.path_runtime();
    let fields = json!({
        "state": sub_state,
        "delay": hot.mission().dispatch_timer().delay(),
        "nav": nav,
        "ammo": entity.ammo().unwrap().current(),
        "pending": entity.ammo().unwrap().release_pending(),
        "latch": entity.mission_leaf.as_aircraft().unwrap().action_latch() != 0,
        "destination": [point.x, point.y, point.z], "moving": fly.moving(),
        "height": fly.target_height(),
        "movement_timer": [path.movement_timer().start_frame(), path.movement_timer().duration()],
        "blocked_timer": [path.blocked_timer().start_frame(), path.blocked_timer().duration()],
        "retry": path.retries_left(), "blocked": path.path_blocked(),
    });
    assert_eq!(
        entity.navigation.nav_com_aux(),
        expected_aux.then_some(NavTargetRef::Object { id: 2 }),
        "{} aux",
        row["input"]
    );
    for (key, value) in fields.as_object().unwrap() {
        assert_eq!(value, &row[key], "{} {key}", row["input"]);
    }
    assert_eq!(hot.mission().dispatch_timer().start_frame(), 100);
    assert_eq!(
        sim.scenario_rng.next_u32(),
        row["next_random"].as_u64().unwrap() as u32
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn aircraft_reengagement_matches_original_through_production_dispatch() {
    let rows: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_reengagement.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 16);
    for row in rows {
        let (mut sim, rules) = reengagement_fixture(&row["input"]);
        check_aircraft_dispatch(&mut sim, &row, |world| {
            crate::sim::aircraft::dispatch_mission(
                world,
                1,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
            let hash = world.state_hash();
            // A second same-frame call must respect the native returned delay.
            crate::sim::aircraft::dispatch_mission(
                world,
                1,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
            assert_eq!(world.state_hash(), hash);
        });
    }
}

#[test]
fn aircraft_reengagement_reserves_in_logic_order_and_ignores_inactive_objects() {
    let rows: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_reengagement.json",
    ))
    .unwrap();
    let base = rows.iter().find(|r| r["input"]["name"] == "base").unwrap();
    let run = |order: Vec<u64>| {
        let (mut sim, rules) = reengagement_fixture(&base["input"]);
        for id in [7, 9] {
            let (orig, hot) = sim.substrate.entities.get_with_hot(1).unwrap();
            let mut other = orig.clone();
            other.set_stable_id_for_test(id);
            sim.substrate.entities.insert_pair((other, hot));
        }
        set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 10);
        sim.set_logic_order_for_test(order.clone());
        for id in sim.substrate.logic.snapshot() {
            crate::sim::aircraft::dispatch_mission(
                &mut sim,
                id,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
        }
        let (first, first_hot) = sim.substrate.entities.get_with_hot(order[0]).unwrap();
        assert_eq!(selected(first.navigation.nav_com()), base["nav"]);
        assert_eq!(
            first_hot.mission().dispatch_timer().delay(),
            base["delay"].as_i64().unwrap() as i32
        );
        let (second, second_hot) = sim.substrate.entities.get_with_hot(order[1]).unwrap();
        assert!(second.navigation.nav_com().is_some());
        assert_ne!(
            first.navigation.nav_com(),
            second.navigation.nav_com(),
            "later search observes the first live reservation"
        );
        let (inactive, inactive_hot) = sim.substrate.entities.get_with_hot(9).unwrap();
        assert_eq!(inactive_hot.mission().handler_state(), 1);
        assert_eq!(inactive_hot.mission().dispatch_timer().delay(), 0);
        assert_eq!(inactive.navigation.nav_com(), None);
        (
            first.navigation.nav_com(),
            second.navigation.nav_com(),
            second_hot.mission().dispatch_timer().delay(),
            sim.scenario_rng.logical_state(),
        )
    };
    // Stable-ID order is identical; reversing only Logic order changes which
    // aircraft receives the native first result and its Scenario RNG draws.
    assert_eq!(run(vec![7, 1]), run(vec![1, 7]));
}

fn selected(value: Option<NavTargetRef>) -> Value {
    match value {
        None => Value::Null,
        Some(NavTargetRef::Cell { rx, ry }) => json!([rx as i16, ry as i16]),
        Some(NavTargetRef::Object { id: 2 }) => json!("target"),
        other => panic!("unexpected returned identity {other:?}"),
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn fire_location_live_inputs_and_rng_match_original_search() {
    let rows: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_fire_location.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 63);
    for row in rows {
        let (mut sim, rules) = fixture(&row["input"]);
        let e = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            combat_weapon::weapon_range(
                e,
                rules.object("TEST").unwrap(),
                0,
                &sim.substrate.entities,
                &rules,
                &sim.interner
            ) as i64,
            row["weapon_range"].as_i64().unwrap(),
            "{} range",
            row["input"]
        );
        let target = (!row["input"]["null_target"].as_bool().unwrap_or(false))
            .then_some(NavTargetRef::Object { id: 2 });
        let before = sim.scenario_rng.logical_state();
        let result = aircraft_find_fire_location(
            sim.playfield_bounds(),
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.fog,
            sim.map.resolved_terrain.as_ref(),
            1,
            target,
            &rules,
        );
        assert_eq!(selected(result), row["result"], "{}", row["input"]);
        assert_eq!(
            before != sim.scenario_rng.logical_state(),
            row["rng_changed"].as_bool().unwrap(),
            "{}",
            row["input"]
        );
        assert_eq!(
            sim.scenario_rng.next_u32() as u64,
            row["next_random"].as_u64().unwrap(),
            "{}",
            row["input"]
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn fire_location_reads_restored_reservations_cargo_and_current_house() {
    let rows: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_fire_location.json",
    ))
    .unwrap();
    for name in [
        "reserved_live",
        "reserved_unmarked",
        "reserved_limbo",
        "target_destination",
        "cargo_turret_slot",
        "cargo_elite",
        "only_inner_ring",
        "carryall_skips_its_unit",
    ] {
        let row = rows.iter().find(|r| r["input"]["name"] == name).unwrap();
        let (mut sim, rules) = fixture(&row["input"]);
        let bytes = GameSnapshot::save(&sim, 0, 0, "aircraft fire location", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        // Save loading intentionally reinitializes Scenario RNG. Supply the
        // same continuation stream to isolate persistence of search inputs.
        restored.scenario_rng = sim.scenario_rng.clone();
        for world in [&mut sim, &mut restored] {
            assert_eq!(
                selected(aircraft_find_fire_location(
                    world.playfield_bounds(),
                    &world.substrate.occupancy,
                    &world.substrate.entities,
                    &world.substrate.spawn_managers,
                    &world.substrate.voxel_anims,
                    &world.interner,
                    &world.terrain_objects,
                    &world.session,
                    &mut world.scenario_rng,
                    &world.fog,
                    world.map.resolved_terrain.as_ref(),
                    1,
                    Some(NavTargetRef::Object { id: 2 }),
                    &rules
                )),
                row["result"],
                "{name}"
            );
            assert_eq!(
                world.scenario_rng.next_u32() as u64,
                row["next_random"].as_u64().unwrap(),
                "{name}"
            );
        }
        assert_eq!(sim.state_hash(), restored.state_hash(), "{name}");
    }
}

/// A live object's Cell NavCom holds its cell against a landing aircraft
/// (`0x00419BF1`): the cell is not free for landing, and a cell nobody
/// holds stays free.
#[test]
fn a_live_objects_cell_nav_com_holds_its_cell_against_a_landing_aircraft() {
    let input = json!({"name": "reserved_holds_its_cell", "reserved": [[59, 64]]});
    let (sim, rules) = fixture(&input);
    assert!(
        !aircraft_cell_free_for_landing(
            sim.playfield_bounds(),
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            1,
            (59, 64),
            true,
            &rules,
            &mut None
        ),
        "the cell a live object's NavCom holds is not free for landing"
    );
    assert!(
        aircraft_cell_free_for_landing(
            sim.playfield_bounds(),
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            1,
            (59, 62),
            true,
            &rules,
            &mut None
        ),
        "a cell nobody holds stays free"
    );
}

/// Unit737E43 restores a fatally hit surface ship, then737F7A unmarks it.
/// Aircraft419C13..419C22 ignores that hull even while it remains alive.
/// The supplied sea has one structural bridge: its deck admits Track landing
/// checks while the hull sinks underneath. Types/read order are stock Hills/Battle.
#[test]
fn retail_hornet_launch_move_ignores_an_unmarked_sinking_aegis() {
    use crate::map::resolved_terrain::test_grid;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, TargetKind};
    use crate::sim::house_state::HouseState;
    use crate::sim::world::{FrameEffects, ObjectAiCtx};

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let aircraft = rules.object("HORNET").unwrap();
    assert!(aircraft.spawned && !aircraft.airport_bound && !aircraft.carryall);
    let hull = rules.object("AEGIS").unwrap();
    assert!(hull.naval && !hull.organic && hull.spawns.is_none());
    assert_eq!(hull.weight, 4.0);

    let mut sim = Simulation::with_seed(91);
    sim.session.set_map_width_for_test(128);
    sim.session.set_map_height_for_test(128);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let mut terrain = test_grid(128, 128, |x, y| {
        let mut cell = super::super::lifecycle_tests::common_raw_terrain_cell(
            x,
            y,
            0,
            y == 64 && (58..=60).contains(&x),
        );
        cell.land_type = LandType::Water.as_index();
        cell.base_land_type = cell.land_type;
        cell.speed_costs = rules.terrain_rules.row(LandType::Water).speed_costs;
        cell.base_speed_costs = cell.speed_costs;
        cell.ground_walk_blocked = true;
        cell
    });
    terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain,
    );
    set_playfield_bounds_for_test(
        &mut sim.playfield_bounds,
        Some(crate::map::playfield::PlayfieldBounds::from_normalized_local_size(64, 0, 0, 64, 64)),
    );
    set_playfield_size_height_for_test(&mut sim.playfield_size_height, Some(64));
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, index as i32, None, true, 0, 10));
    }
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    let carrier = sim
        .spawn_object("CARRIER", "Americans", 59, 65, 0, &rules)
        .unwrap();
    let hornet = sim
        .substrate
        .spawn_manager(carrier)
        .as_ref()
        .unwrap()
        .slots()[0]
        .spawn()
        .unwrap();
    assert_eq!(
        sim.substrate
            .spawn_manager(carrier)
            .as_ref()
            .unwrap()
            .slots()
            .len(),
        3
    );
    let ship = sim
        .spawn_object("AEGIS", "Russians", 59, 64, 0, &rules)
        .unwrap();
    let enemy = sim
        .spawn_object("AEGIS", "Russians", 63, 65, 0, &rules)
        .unwrap();
    let (carrier_entity, carrier_status) = sim.substrate.entities.get_with_status(carrier).unwrap();
    assert!(
        !crate::sim::combat::in_range::is_on_bridge_for_firing(
            carrier_entity,
            carrier_status.on_bridge(),
            sim.map.resolved_terrain.as_ref().unwrap(),
        ),
        "the adjacent deck must not suppress the Spawner weapon"
    );
    // The Spawner weapon's existing target writer, then the manager's real
    // constructor timer, launch and queued Move. Spawned craft cannot take
    // ordinary player Move orders (Techno700C40). Three slots keep the first
    // Hornet on Move; a one-slot DEST switches it to Attack in this same visit.
    sim.substrate.update_spawn_manager(carrier, |manager| {
        manager.set_target(Some(TargetKind::Entity(enemy)));
    });
    for frame in [20, 30] {
        sim.session.set_binary_frame_for_test(frame);
        crate::sim::spawn_manager::spawn_manager_ai(
            &mut sim,
            &rules,
            carrier,
            &mut FrameEffects::default(),
        );
    }
    let target = Some(NavTargetRef::cell(59, 64));
    let (actor, actor_hot) = sim.substrate.entities.get_with_hot(hornet).unwrap();
    assert!(!actor_hot.status().in_limbo());
    assert_eq!(actor.navigation.nav_com(), target, "launch Adjacent(0)");
    assert_eq!(
        actor_hot.mission().queued().known(),
        Some(crate::sim::mission::MissionType::Move)
    );
    if actor_hot.mission().current().known() != Some(crate::sim::mission::MissionType::Move) {
        assert!(mission_ready_to_commence(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.miners,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            hornet,
            &rules
        ));
        assert!(
            sim.substrate
                .mission_commence_exact(hornet, sim.session.binary_frame())
                .unwrap()
        );
    }
    assert_eq!(
        sim.substrate
            .entities
            .mission(hornet)
            .unwrap()
            .handler_state(),
        0
    );
    let (ship_entity, ship_status) = sim.substrate.entities.get_with_status(ship).unwrap();
    assert!(ship_status.cell_marked());
    assert!(!ship_status.on_bridge());
    assert!(
        sim.substrate
            .spawn_manager(ship_entity.stable_id())
            .is_none()
    );
    assert!(!aircraft_cell_free_for_landing(
        sim.playfield_bounds(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        hornet,
        (59, 64),
        false,
        &rules,
        &mut None
    ));

    let warhead = sim.interner.intern(&rules.bridge_warheads.c4_name);
    let hit = EntityDamageEvent::direct_receiver(
        ship,
        100_000,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(&rules, None, &[hit], &mut FrameEffects::default());
    let (retained, retained_core) = sim.substrate.entities.get_with_core(ship).unwrap();
    assert!(retained.sinking().is_active());
    assert_eq!(retained_core.health().current(), 1);
    assert!(retained_core.status().is_object_alive() && !retained_core.status().in_limbo());
    assert!(!retained_core.status().cell_marked());
    assert!(!sim.substrate.pending_delete.contains_object(&ship));
    assert!(aircraft_cell_free_for_landing(
        sim.playfield_bounds(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        hornet,
        (59, 64),
        false,
        &rules,
        &mut None
    ));
    assert!(
        foot_land_zone_clear(
            sim.playfield_bounds(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.zone_grid.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            hornet,
            target.unwrap(),
            &rules,
            None
        ),
        "empty bridge deck"
    );
    let before = sim.scenario_rng.logical_state();
    assert_eq!(
        aircraft_find_attack_cell(
            sim.playfield_bounds(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            sim.object_placement_scope.depth(),
            &mut sim.scenario_rng,
            &*sim.team_script_vm,
            sim.map.zone_grid.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            hornet,
            target,
            &rules
        ),
        target
    );
    assert_eq!(sim.scenario_rng.logical_state(), before, "no ring search");

    crate::sim::aircraft::dispatch_mission(&mut sim, hornet, &rules, &mut ObjectAiCtx::default());
    let (actor, actor_hot) = sim.substrate.entities.get_with_hot(hornet).unwrap();
    assert_eq!(
        actor_hot.mission().current().known(),
        Some(crate::sim::mission::MissionType::Move)
    );
    assert_eq!(actor_hot.mission().handler_state(), 1);
    assert_eq!(actor.navigation.nav_com(), target);
}
