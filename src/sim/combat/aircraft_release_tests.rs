use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;
use crate::sim::mission::leaf::MissionLeafState;
use crate::sim::movement::{FacingClass, locomotor::LocomotorState};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use serde_json::Value;

fn fixture(input: &Value) -> (Simulation, RuleSet) {
    let elite = input["elite_weapon"].as_bool().unwrap_or(false);
    let passenger = input["passenger"].as_bool().unwrap_or(false);
    let firing_force_scatter = input["firing_force_scatter"]
        .as_bool()
        .map(|value| format!("FiringForceScatter={}\n", if value { "yes" } else { "no" }))
        .unwrap_or_default();
    let curley_shuffle = input["curley_shuffle"]
        .as_bool()
        .map(|value| format!("CurleyShuffle={}\n", if value { "yes" } else { "no" }))
        .unwrap_or_default();
    let weapon_extra = input["weapon_extra"]
        .as_str()
        .or_else(|| input["gun_extra"].as_str())
        .unwrap_or("");
    let secondary_weapon = if input["secondary"].as_bool().unwrap_or(false) {
        "Secondary=Gun2\nLandTargeting=2\n"
    } else {
        ""
    };
    let gun2 = if secondary_weapon.is_empty() {
        String::new()
    } else {
        format!(
            "[Gun2]\nDamage=10\nROF=20\nRange=20\nProjectile=Shell\nWarhead=WH\n{}",
            input["secondary_gun_extra"].as_str().unwrap_or("")
        )
    };
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=150\nSpeed=8\nAmmo=2\nROT=5\n\
         Primary=Gun\n{secondary_weapon}{}Fighter={}\n{}{}Locomotor={{4A582746-9839-11d1-B709-00A024DDAFD1}}\n{}\
         [Gun]\nDamage=10\nROF=20\nRange=20\nBurst={}\nOmniFire={}\nProjectile=Shell\nWarhead=WH\n{}{}{}\
         [EliteGun]\nDamage=10\nROF=37\nRange=20\nBurst={}\nProjectile=Shell\nWarhead=WH\n\
         [Shell]\nROT={}\nInviso={}\nAG=yes\nAA=yes\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{}{}{gun2}",
        if elite { "ElitePrimary=EliteGun\n" } else { "" },
        input["fighter"].as_bool().unwrap_or(false),
        curley_shuffle,
        firing_force_scatter,
        if input["missile_spawn"].as_bool().unwrap_or(false) {
            "MissileSpawn=yes\n"
        } else {
            ""
        },
        input["burst"].as_i64().unwrap_or(2),
        input["omni_fire"].as_bool().unwrap_or(false),
        weapon_extra,
        input["speed"]
            .as_i64()
            .map_or(String::new(), |speed| format!("Speed={speed}\n")),
        if input["suicide"].as_bool().unwrap_or(false) {
            "Suicide=yes\n"
        } else {
            ""
        },
        input["elite_burst"].as_i64().unwrap_or(3),
        input["rot"].as_i64().unwrap_or(3),
        input["inviso"].as_bool().unwrap_or(true),
        if passenger {
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n"
        } else {
            ""
        },
        input["extra_ini"].as_str().unwrap_or(""),
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(0);
    let mut entity = GameEntity::test_default(1, "ORCA", "Americans", 10, 10);
    entity.set_category_for_test(EntityCategory::Aircraft);
    entity.mission_leaf = MissionLeafState::aircraft_raw_for_test(0, 1);
    entity.install_ammo_for_test(Some(TechnoAmmo::new(2)));
    entity
        .ammo_mut()
        .unwrap()
        .set_current_for_test(input["ammo"].as_i64().unwrap_or(2) as i32);
    entity
        .veterancy
        .set_rank_for_test((input["veterancy"].as_u64().unwrap_or(0) * 100) as u16);
    entity.barrel_facing = Some(FacingClass::new(0, 5));
    entity.locomotor = Some(LocomotorState::from_object_type(
        rules.object("ORCA").unwrap(),
        0,
    ));
    let staged_role = if passenger {
        let mut cargo = crate::sim::passenger::PassengerCargo::new(8, 0.0);
        cargo.board_forced_chain(&[(2, 1.0)]);
        Some(crate::sim::passenger::PassengerRole::transport(cargo))
    } else {
        None
    };
    if let Some(role) = staged_role {
        sim.substrate.entities.insert_with_passenger_role_for_test(entity, role);
    } else {
        sim.substrate.entities.insert(entity);
    }
    sim.substrate
        .entities
        .mission_mut_for_test(1)
        .unwrap()
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: crate::sim::mission::MissionId::from_raw(1),
            suspended: crate::sim::mission::MissionId::NONE,
            queued: crate::sim::mission::MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 4,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
    *sim.substrate.entities.body_facing_mut_for_test(1).unwrap() = FacingClass::new(0, 5);
    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Cell(10, 9)));
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 2);
    sim.interner = test_interner();
    if passenger {
        // Retail Clear ground and a playfield holding the aircraft's cell
        // (10, 10), where Paradrop places the passenger.
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::test_retail_clear_grid(64, 64),
        );
        sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
            base: 10,
            off_fc: 0,
            off_100: 0,
            off_104: 60,
            off_108: 60,
        }));
        let mut infantry = GameEntity::test_default(2, "E1", "Americans", 10, 10);
        infantry.set_owner_for_test(sim.interner.intern("Americans"));
        infantry.set_type_ref_for_test(sim.interner.intern("E1"));
        infantry.set_category_for_test(EntityCategory::Infantry);
        infantry.set_is_voxel_for_test(false);
        infantry.set_sub_cell_for_test(Some(2));
        sim.substrate.entities.insert_with_passenger_role_for_test(
            infantry,
            crate::sim::passenger::PassengerRole::inside_for_test(1, false),
        );
        set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 3);
    }
    sim.set_logic_order_for_test(vec![1]);
    (sim, rules)
}

/// Dispatches aircraft 1 once; a strike fires inside its dispatch.
/// Returns the FireAt events the strike emitted.
fn dispatch(sim: &mut Simulation, rules: &RuleSet) -> Vec<SimFireEvent> {
    let before = sim.fire_events.len();
    crate::sim::aircraft::dispatch_mission(
        sim,
        1,
        rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
    );
    let mut events = sim.fire_events.take_for_test();
    let fired = events.split_off(before);
    sim.fire_events.emit_all(events);
    fired
}

#[test]
#[ignore = "slow; CI runs it"]
fn aircraft_release_control_matches_316_original_mission_suffixes() {
    // Native witness replaces FireAt with a NULL-return callback. Here actual
    // shared emission runs; only loop count, pending ammo and suffix are parity
    // assertions. Projectile math and GetROF are outside that native witness.
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_attack_release.json",
    ))
    .unwrap();
    let rows = corpus["releases"].as_array().unwrap();
    assert_eq!(rows.len(), 316);
    for row in rows {
        let (mut sim, rules) = fixture(&row["input"]);
        let result = dispatch(&mut sim, &rules);
        let (entity, entity_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
        assert!(entity.ammo().unwrap().release_pending(), "{row}");
        assert_eq!(
            entity.ammo().unwrap().current(),
            row["input"]["ammo"].as_i64().unwrap() as i32,
            "{row}"
        );
        let Some(sub_state) = crate::sim::aircraft::attack_state(entity, entity_hot.mission())
        else {
            panic!("{row}")
        };
        assert_eq!(sub_state as u64, row["state"].as_u64().unwrap(), "{row}");
        assert_eq!(
            entity_hot.mission().dispatch_timer().delay() as i64,
            row["delay"].as_i64().unwrap(),
            "{row}"
        );
        assert_eq!(
            entity.mission_leaf.as_aircraft().unwrap().action_latch() != 0,
            row["latch_6d2"].as_bool().unwrap(),
            "{row}"
        );
        let calls = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["call"] == "fire")
            .count();
        assert_eq!(result.len(), calls, "{row}");
        assert_eq!(entity.seldom.weapon_burst.index(), 0, "{row}");
    }
}

#[test]
fn aircraft_request_preserves_rearm_and_state3_does_not_fire_early() {
    let (mut sim, rules) = fixture(&serde_json::json!({"burst":2,"fighter":true}));
    sim.substrate
        .entities
        .mission_mut_for_test(1)
        .unwrap()
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Attack),
            3,
        );
    assert!(dispatch(&mut sim, &rules).is_empty());
    let frame = sim.session.binary_frame() as i32;
    sim.substrate
        .entities
        .rearm_timer_mut_for_test(1)
        .unwrap()
        .set_for_test(crate::sim::timer::CdTimer::started(frame, 4));
    assert!(dispatch(&mut sim, &rules).is_empty());
    // The request leaves the object's own reload running.
    assert_eq!(
        sim.substrate
            .entities
            .rearm_timer(1)
            .unwrap()
            .remaining(frame),
        4
    );
    assert!(
        !sim.substrate
            .entities
            .get(1)
            .unwrap()
            .ammo()
            .unwrap()
            .release_pending()
    );
}

#[test]
fn aircraft_release_snapshot_retains_burst_pending_and_mission_delay() {
    use crate::sim::snapshot::GameSnapshot;
    let (mut sim, rules) = fixture(&serde_json::json!({"burst":3,"fighter":true}));
    let before = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .weapon_burst
        .complete_shot(3);
    assert_ne!(before, sim.state_hash());
    assert_eq!(dispatch(&mut sim, &rules).len(), 3);
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .weapon_burst
            .index(),
        1
    );
    let saved = GameSnapshot::save(&sim, 0, 0, "admitted aircraft burst", 0);
    let mut restored = GameSnapshot::load(&saved).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    // Snapshot's existing RNG-load policy initializes seed0; this test checks
    // retained release state and its no-RNG next entry, not that other policy.
    restored.scenario_rng = sim.scenario_rng.clone();
    assert_eq!(restored.state_hash(), sim.state_hash());
    for world in [&mut sim, &mut restored] {
        world.session.set_binary_frame_for_test(20);
        crate::sim::aircraft::dispatch_mission(
            world,
            1,
            &rules,
            &mut crate::sim::world::ObjectAiCtx::default(),
        );
        let entity = world.substrate.entities.get(1).unwrap();
        assert_eq!(entity.seldom.weapon_burst.index(), 1);
        assert_eq!(entity.ammo().unwrap().current(), 1);
        assert!(!entity.ammo().unwrap().release_pending());
    }
    assert_eq!(restored.state_hash(), sim.state_hash());
}

#[test]
fn aircraft_release_runs_through_advance_tick() {
    let (mut sim, rules) = fixture(&serde_json::json!({"burst":2,"fighter":true}));
    sim.set_logic_order_for_test(vec![1]);
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(sim.fire_events.len(), 2);
    let (entity, entity_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    assert!(entity.ammo().unwrap().release_pending());
    assert_eq!(entity.ammo().unwrap().current(), 2);
    assert_eq!(
        crate::sim::aircraft::attack_state(entity, entity_hot.mission()),
        Some(1)
    );
}

/// A Fighter out of range (`0x00418544` then `0x0041874E`): state 4's
/// refusal sends it to state 5 on the next frame, and state 5, not close,
/// back to state 1 after the Attack Rate and one Scenario draw. No shot.
#[test]
fn a_fighter_out_of_range_cycles_back_to_its_search() {
    let (mut sim, rules) = fixture(&serde_json::json!({"burst": 1, "fighter": true}));
    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Cell(10, 60)));
    assert!(dispatch(&mut sim, &rules).is_empty());
    let (entity, entity_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    assert_eq!(
        crate::sim::aircraft::attack_state(entity, entity_hot.mission()),
        Some(5)
    );
    assert_eq!(entity_hot.mission().dispatch_timer().delay(), 1);

    let before = sim.scenario_rng.clone();
    sim.session.set_binary_frame_for_test(1);
    assert!(dispatch(&mut sim, &rules).is_empty());
    let (entity, entity_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    assert_eq!(
        crate::sim::aircraft::attack_state(entity, entity_hot.mission()),
        Some(1)
    );
    let mut expected = before;
    let rate = rules
        .mission_control
        .rate_frames(crate::sim::mission::MissionType::Attack);
    assert_eq!(
        entity_hot.mission().dispatch_timer().delay(),
        rate + expected.next_range_i32_inclusive(0, 2)
    );
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
}

/// The first bullet a strike releases.
fn first_bullet(sim: &mut Simulation, rules: &RuleSet) -> crate::sim::projectile::Projectile {
    for frame in 0..60u32 {
        sim.session.set_binary_frame_for_test(frame);
        dispatch(sim, rules);
        if let Some((_, bullet)) = sim.projectiles.iter().next() {
            return bullet.clone();
        }
    }
    panic!("the strike releases no bullet");
}

/// `AircraftClass::Fire_At`'s ROT 1 course (`0x004160CF..0x00416318`): a
/// strafer's bomb leaves at weapon 0's speed (`+0xA8`, `Speed=30` read as 76
/// leptons a frame), aimed from the aircraft at its target, the cell north
/// of it. TechnoClass::FireAt alone launches a ROT 1 bullet at speed 1.
#[test]
fn a_strafers_bomb_leaves_at_its_weapon_speed_toward_the_target() {
    let (mut sim, rules) = fixture(&serde_json::json!({
        "burst": 1, "rot": 1, "inviso": false, "ammo": 1, "speed": 30
    }));
    let weapon_speed = rules.weapon("Gun").unwrap().speed;
    assert_eq!(weapon_speed, 76);
    let bomb = first_bullet(&mut sim, &rules);
    let [x, y, z] = bomb
        .velocity()
        .native()
        .map(|axis| f64::from_bits(axis.bits()));
    let speed = (x * x + y * y + z * z).sqrt();
    assert!((speed - 76.0).abs() < 0.5, "at 76: ({x}, {y}, {z})");
    assert!(
        y < -75.0 && x.abs() < 1.0,
        "north, at the target: ({x}, {y}, {z})"
    );
}

/// A `ROT=0` bomb leaves at its aircraft's flying speed (`0x00415F4E`). With
/// Phobos (`0x415F5C`) that includes the bonuses the aircraft flies with, here
/// a speed crate's.
#[test]
fn a_level_bomb_leaves_at_the_paid_flying_speed_with_phobos() {
    for (phobos, crate_factor, expected) in
        [(false, 1.5, 20.0), (true, 1.0, 20.0), (true, 1.5, 30.0)]
    {
        let (mut sim, mut rules) = fixture(&serde_json::json!({
            "burst": 1, "rot": 0, "inviso": false, "ammo": 1, "speed": 30
        }));
        rules.set_phobos_for_test(phobos);
        let plane = sim.substrate.entities.get_mut(1).unwrap();
        let locomotor = plane.locomotor.as_mut().unwrap();
        // Speed=8 is 20 leptons a frame.
        locomotor.set_current_fly_speed_for_test(crate::util::fixed_math::SimFixed::from_num(1));
        assert!(plane.foot_speed.accept_speed_crate(
            crate::util::native_x87::NativeF64Bits::from_bits(f64::to_bits(crate_factor))
        ));
        let [x, y, _] = first_bullet(&mut sim, &rules)
            .velocity()
            .native()
            .map(|axis| f64::from_bits(axis.bits()));
        let speed = x.hypot(y);
        assert!(
            (speed - expected).abs() < 0.5,
            "Phobos={phobos} crate {crate_factor}: {speed} of {expected}"
        );
    }
}

/// `0x00415EEE..0x00415F05`: an aircraft carrying a passenger drops it
/// (`Drop_Payload`) where it would fire, and its strike carries on as after
/// a shot. VERA used to hold such an aircraft in state 4 with no shot.
#[test]
fn an_aircraft_carrying_a_passenger_drops_it_instead_of_firing() {
    let (mut sim, rules) = fixture(&serde_json::json!({"burst": 1, "passenger": true}));
    let result = dispatch(&mut sim, &rules);
    assert!(result.is_empty(), "no shot");
    assert!(sim.projectiles.is_empty(), "no bullet");
    let (aircraft, aircraft_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    assert!(sim
        .substrate
        .entities
        .passenger_role(1)
        .cargo()
        .unwrap()
        .is_empty());
    assert_eq!(
        crate::sim::aircraft::attack_state(aircraft, aircraft_hot.mission()),
        Some(5)
    );
    assert!(
        !sim.substrate.entities.passenger_role(2).is_inside_transport(),
        "dropped"
    );
}

/// Phobos `AircraftClass_Fire_KickOutPassengers @ 0x00415EEE`: a weapon or
/// global `[General] AircraftWeapon.KickOutPassengers=no` keeps the aircraft's
/// passenger aboard and lets Fire_At run the shot; an explicit weapon value
/// overrides the global default in either direction, and `[General] Phobos=no`
/// keeps the stock drop whatever the keys say.
#[test]
fn kick_out_passengers_key_controls_the_passenger_branch() {
    for (phobos, global, weapon, expect_kick) in [
        ("yes", "no", None, false),
        ("yes", "no", Some("yes"), true),
        ("yes", "yes", Some("no"), false),
        ("yes", "yes", None, true),
        ("no", "no", Some("no"), true),
    ] {
        let (mut sim, rules) = fixture(&serde_json::json!({
            "burst": 1,
            "passenger": true,
            "extra_ini": format!(
                "[General]\nPhobos={phobos}\nAircraftWeapon.KickOutPassengers={global}\n"
            ),
            "weapon_extra": weapon.map_or(String::new(), |value| {
                format!("KickOutPassengers={value}\n")
            }),
        }));
        assert_eq!(
            rules.weapon("Gun").unwrap().kick_out_passengers(
                phobos == "yes",
                rules.general.aircraft_weapon_kick_out_passengers
            ),
            expect_kick,
            "phobos={phobos} global={global} weapon={weapon:?}"
        );
        let result = dispatch(&mut sim, &rules);
        let empty = sim
            .substrate
            .entities
            .passenger_role(1)
            .cargo()
            .unwrap()
            .is_empty();
        assert_eq!(
            empty, expect_kick,
            "phobos={phobos} global={global} weapon={weapon:?}"
        );
        assert_eq!(
            result.is_empty(),
            expect_kick,
            "fires iff the passenger stays: phobos={phobos} global={global} weapon={weapon:?}"
        );
        assert_eq!(
            sim.substrate.entities.passenger_role(2).is_inside_transport(),
            !expect_kick,
            "the infantry leaves only with Drop_Payload"
        );
    }
}

/// Phobos hook `0x415EEE` reads `GetWeapon(weaponIdx)` for the weapon index
/// the shot selected, not a second selection: `LandTargeting=2` makes
/// `SelectWeapon(Target)` pick the secondary (`Gun2`, index 1) against the
/// cell target, so only `Gun2`'s `KickOutPassengers=` decides while the
/// primary's opposite value is ignored.
#[test]
fn kick_out_passengers_reads_the_weapon_the_shot_selected() {
    let run = |secondary_gun_extra: &str, gun_extra: &str| -> (bool, i32, String) {
        let (mut sim, rules) = fixture(&serde_json::json!({
            "burst": 1,
            "passenger": true,
            "secondary": true,
            "gun_extra": gun_extra,
            "secondary_gun_extra": secondary_gun_extra,
            "extra_ini": "[General]\nPhobos=yes\n",
        }));
        // Retail Clear tile 0 falls in the test grid's WaterSet window at
        // base 0; move the base off it so the cell target counts as land.
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .set_projectile_water_set_base(1000);
        let result = dispatch(&mut sim, &rules);
        let kept = !sim
            .substrate
            .entities
            .passenger_role(1)
            .cargo()
            .unwrap()
            .is_empty();
        let (index, weapon) = result.first().map_or((-1, String::new()), |event| {
            (
                event.weapon_index,
                sim.interner.resolve(event.weapon_id).to_owned(),
            )
        });
        (kept, index, weapon)
    };
    let (kept, index, weapon) = run("KickOutPassengers=no\n", "");
    assert!(
        kept && index == 1 && weapon.eq_ignore_ascii_case("Gun2"),
        "secondary Gun2 fired and its no kept the passenger: ({kept}, {index}, {weapon})"
    );
    let (kept, index, weapon) = run("", "KickOutPassengers=no\n");
    assert!(
        !kept && index == -1 && weapon.is_empty(),
        "primary Gun's no is not the shot weapon; the aircraft still drops: ({kept}, {index}, {weapon})"
    );
}

/// `0x00418506`: state 4 reads Ammo again after the release, so a fighter
/// whose last Ammo went with its passenger (Drop_Payload spends one) leaves
/// for state 10 instead of coming round again.
#[test]
fn a_fighter_that_drops_its_last_ammo_with_a_passenger_leaves() {
    let (mut sim, rules) = fixture(&serde_json::json!({
        "burst": 1,
        "passenger": true,
        "fighter": true,
        "ammo": 1,
    }));
    dispatch(&mut sim, &rules);
    let (aircraft, aircraft_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    assert!(
        sim.substrate
            .entities
            .passenger_role(1)
            .cargo()
            .unwrap()
            .is_empty(),
        "dropped"
    );
    assert_eq!(aircraft.ammo().unwrap().current(), 0);
    assert_eq!(
        crate::sim::aircraft::attack_state(aircraft, aircraft_hot.mission()),
        Some(10)
    );
}

/// `0x0041631F..0x00416595`: a shot by a human player's aircraft flying at
/// 1500 leptons over shrouded flat ground. IsShrouded (`0x00586360`) asks
/// the Cell its height raises the Location onto, 7 cells up the map, and
/// RevealArea maps `AttackingAircraftSightRange=` cells around that raised
/// centre on that player's map, not around the ground under the aircraft.
/// A computer's shot maps nothing.
#[test]
fn a_human_aircraft_shooting_over_shroud_maps_the_cells_around_it() {
    for human in [false, true] {
        let (mut sim, mut rules) = fixture(&serde_json::json!({"burst": 1}));
        rules.general.attacking_aircraft_sight_range = 2;
        sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(
            64,
            64,
            crate::map::resolved_terrain::test_flat_cell,
        ));
        sim.fog.set_width_for_test(64);
        sim.fog.set_height_for_test(64);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        let americans = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                americans, 0, None, human, 0, 10,
            ));
        let result = dispatch(&mut sim, &rules);
        assert_eq!(result.len(), 1, "one shot");
        let mapped = |rx, ry| sim.fog.is_ground_unshrouded(americans, rx, ry);
        assert_eq!(mapped(3, 3), human, "the raised centre, human {human}");
        assert_eq!(mapped(5, 3), human, "radius 2, human {human}");
        assert!(!mapped(6, 3), "radius 2, human {human}");
        assert!(!mapped(10, 10), "not the ground under it, human {human}");
    }
}

/// `0x0041659E..0x004165AC`: a missile on the kamikaze tracker (`+0x6CA`,
/// set by its Push) that fires is removed (UnInit) after the shot.
#[test]
fn a_kamikaze_missile_is_removed_after_its_shot() {
    let (mut sim, rules) = fixture(&serde_json::json!({"burst": 1, "missile_spawn": true}));
    sim.kamikaze_push(
        1,
        None,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(sim.kamikaze.contains(1));
    let result = dispatch(&mut sim, &rules);
    assert_eq!(result.len(), 1, "it fires");
    assert!(!sim.substrate.entities.is_object_alive(1), "UnInit");
    assert!(sim.substrate.pending_delete.contains_object(&1));
}

/// The state-4 strike fixture: an ORCA whose target is a cell occupied by a
/// computer tank north of it. `firing_force_scatter` writes the AircraftType's
/// key; the type otherwise inherits the stock true.
fn strike_at_occupied_target_cell(firing_force_scatter: bool) -> (Simulation, RuleSet, u64) {
    use crate::sim::mission::{MissionId, MissionType};
    let (mut sim, rules) = fixture(&serde_json::json!({
        "burst": 1,
        "firing_force_scatter": firing_force_scatter,
        "extra_ini": "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=200\nSpeed=6\n\
                      SpeedType=Track\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    }));
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let russians = sim.interner.intern("Russians");
    let mut house = crate::sim::house_state::HouseState::new(russians, 0, None, false, 0, 10);
    house.set_current_iq_for_test(5);
    sim.houses.register(house);
    let tank = sim
        .spawn_object("MTNK", "Russians", 10, 9, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .mission_mut_for_test(tank)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    (sim, rules, tank)
}

/// Mission_Attack's strike: after the state-4 burst, Scatter_Objects on the
/// target's cell (Map[Target vt+0x48]) from the aircraft's Location, forced
/// and not no-kidding. A computer tank on the struck cell, north of the
/// aircraft, heads further north with a queued Move.
#[test]
fn an_aircraft_strike_scatters_the_target_cell_away_from_the_aircraft() {
    use crate::sim::mission::{MissionId, MissionType};
    let (mut sim, rules, tank) = strike_at_occupied_target_cell(true);
    let result = dispatch(&mut sim, &rules);
    assert_eq!(result.len(), 1, "one shot");
    let (tank, tank_hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
    assert!(
        matches!(
            tank.navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::Cell { ry: 8, .. })
        ),
        "{:?}",
        tank.navigation.nav_com()
    );
    assert_eq!(
        tank_hot.mission().queued(),
        MissionId::from_known(MissionType::Move)
    );
}

/// Phobos `FiringForceScatter=no` skips the Scatter_Objects call after the
/// same shot. The tank stays on Guard with no destination instead of taking
/// the queued Move the stock path gives it.
#[test]
fn firing_force_scatter_no_leaves_the_target_cell_alone() {
    use crate::sim::mission::MissionId;
    let (mut sim, rules, tank) = strike_at_occupied_target_cell(false);
    assert!(
        !rules.firing_force_scatter_for(rules.object("ORCA").unwrap()),
        "the type key disables the forced Scatter"
    );
    let result = dispatch(&mut sim, &rules);
    assert_eq!(result.len(), 1, "the shot still happens");
    let tank = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(
        tank.navigation.nav_com(),
        None,
        "no Scatter destination was written"
    );
    assert_eq!(
        sim.substrate
            .entities
            .mission(tank.stable_id())
            .unwrap()
            .queued(),
        MissionId::NONE
    );
}

/// The double shot through the production dispatch: a Harrier-like Fighter
/// with one round in state 5, its target in range, as when state 4 saw it out
/// of range one frame earlier (`0x00418544`). State 5 fires (`0x004186B6`)
/// and goes to state 1 (CurleyShuffle, as retail). Natively the shot charges
/// nothing, so state 1's entry spends nothing and the Harrier keeps its round
/// for a second shot. Under Fix Original Gameplay Bugs the shot charges its
/// round and state 1's entry spends it (`0x00418031`).
#[test]
fn fix_original_bugs_charges_a_fighters_follow_up_shot() {
    for fix in [false, true] {
        let (mut sim, rules) = fixture(&serde_json::json!({
            "burst": 1,
            "fighter": true,
            "ammo": 1,
            "extra_ini": format!("[General]\nCurleyShuffle=yes\nFixOriginalBugs={}\n", if fix { "yes" } else { "no" }),
        }));
        assert_eq!(rules.charges_follow_up_aircraft_shot(), fix);
        sim.substrate
            .entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_handler_state(5);
        assert_eq!(
            dispatch(&mut sim, &rules).len(),
            1,
            "fix={fix}: state 5 fires"
        );
        let (entity, entity_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
        assert_eq!(
            crate::sim::aircraft::attack_state(entity, entity_hot.mission()),
            Some(1)
        );
        assert_eq!(entity.ammo().unwrap().current(), 1, "fix={fix}");
        assert_eq!(entity.ammo().unwrap().release_pending(), fix);

        let delay = entity_hot.mission().dispatch_timer().delay();
        sim.session.set_binary_frame_for_test(delay as u32);
        assert!(dispatch(&mut sim, &rules).is_empty());
        let (entity, entity_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
        assert!(!entity.ammo().unwrap().release_pending());
        // This map-less fixture finds no firing position, so the Harrier
        // with its round also ends its search (state 10); Ammo tells the
        // two apart.
        assert_eq!(
            crate::sim::aircraft::attack_state(entity, entity_hot.mission()),
            Some(10)
        );
        assert_eq!(
            entity.ammo().unwrap().current(),
            if fix { 0 } else { 1 },
            "fix={fix}"
        );
    }
}

/// State 5 (`0x004186B6`) fires and branches on
/// `AircraftTypeExt::CurleyShuffle.Get(RulesClass::Instance->CurleyShuffle)`.
/// The type's nullable key wins, an absent key inherits the global, and
/// `Phobos=no` keeps the global answer.
#[test]
fn per_aircraft_curley_shuffle_decides_the_state_five_branch() {
    for (type_value, global, shuffle) in [
        (None, true, true),
        (None, false, false),
        (Some(false), true, false),
        (Some(true), false, true),
    ] {
        let (mut sim, rules) = fixture(&serde_json::json!({
            "fighter": true,
            "ammo": 1,
            "curley_shuffle": type_value,
            "extra_ini": format!(
                "[General]\nCurleyShuffle={}\n",
                if global { "yes" } else { "no" }
            ),
        }));
        assert_eq!(
            rules.curley_shuffle_for(rules.object("ORCA").unwrap()),
            shuffle,
            "type={type_value:?}, global={global}"
        );
        sim.substrate
            .entities
            .mission_mut(1)
            .unwrap()
            .set_handler_state(5);
        assert_eq!(dispatch(&mut sim, &rules).len(), 1);
        assert_eq!(
            crate::sim::aircraft::attack_state(
                sim.substrate.entities.get(1).unwrap(),
                sim.substrate.entities.mission(1).unwrap()
            ),
            Some(if shuffle { 1 } else { 4 }),
            "type={type_value:?}, global={global}"
        );
    }

    let (mut sim, rules) = fixture(&serde_json::json!({
        "fighter": true,
        "ammo": 1,
        "curley_shuffle": false,
        "extra_ini": "[General]\nPhobos=no\nCurleyShuffle=yes\n",
    }));
    assert!(!rules.phobos());
    assert!(
        rules.curley_shuffle_for(rules.object("ORCA").unwrap()),
        "Phobos=no makes the type key inert"
    );
    sim.substrate
        .entities
        .mission_mut(1)
        .unwrap()
        .set_handler_state(5);
    assert_eq!(dispatch(&mut sim, &rules).len(), 1);
    assert_eq!(
        crate::sim::aircraft::attack_state(
            sim.substrate.entities.get(1).unwrap(),
            sim.substrate.entities.mission(1).unwrap()
        ),
        Some(1)
    );
}
