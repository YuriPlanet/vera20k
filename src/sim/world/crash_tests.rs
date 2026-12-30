//! Crash, the Fly fall and its impact, and the crash smoke against the
//! original executable (`tools/spatial_oracle/aircraft_crash.json`).

use super::lifecycle_tests::{insert_entity, install_common_raw_terrain};
use super::{PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation};
use crate::map::entities::EntityCategory;
use crate::rules::{armor::armor_index, ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::components::DriveCoord;
use crate::sim::movement::FacingClass;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::rng::SimRng;
use crate::sim::world::lifecycle::logic_objects::destroy_unfired_projectile;
use crate::sim::world::object_entry::aircraft_can_enter;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_object_admission::construct_projectile;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

/// A supplied impact boundary. C4 hurts the adjacent unarmored observer;
/// Crush hurts none, and both leave the lightly armored falling owner alive
/// until its notice explicitly UnInits it. This makes the first blast visible
/// independently of the common second C4 blast and nested death effects.
fn lifted_impact_scene(kind: &str, overrides: &str) -> (Simulation, RuleSet, u64, u64, u64) {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(
        "[AircraftTypes]\n0=DROP_AIR\n[VehicleTypes]\n0=DROP_UNIT\n1=OBSERVER\n2=HOLDER\n\
         [Warheads]\n0=DropC4\n1=DropCrush\n\
         [DROP_AIR]\nStrength=150\nArmor=light\nSpeed=8\nLandable=yes\n\
         Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\nJumpjetCrash=10\n\
         [DROP_UNIT]\nStrength=150\nArmor=light\nSpeed=5\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [OBSERVER]\nStrength=2000\nArmor=none\nSpeed=5\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [HOLDER]\nStrength=2000\nSpeed=5\nPrimary=DropWeapon\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [CombatDamage]\nDeathWeapon=DropWeapon\nCrushWarhead=DropCrush\nC4Warhead=DropC4\n\
         FallingDamageMultiplier=1\nCurrentStrengthDamage=yes\n\
         [DropWeapon]\nDamage=1\nRange=1\nProjectile=Invisible\nWarhead=DropC4\n\
         [Invisible]\nInviso=yes\n\
         [DropC4]\nCellSpread=1\nPercentAtMax=1\n\
         Verses=100%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [DropCrush]\nCellSpread=1\nPercentAtMax=1\n\
         Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [Clear]\nTrack=100%\nWheel=100%\nHover=100%\n",
    );
    ini.merge(&IniFile::from_str(overrides));
    let rules = RuleSet::from_ini(&ini).unwrap();
    // ReadCombatDamage follows the type readers. Its references alone would
    // allocate unread constructor defaults in this single-pass fixture.
    assert_eq!(
        rules.weapon("DropWeapon").unwrap().projectile.as_deref(),
        Some("Invisible")
    );
    for (name, verses) in [("DropC4", 1.0), ("DropCrush", 0.0)] {
        let warhead = rules.warhead(name).unwrap();
        assert_eq!(warhead.cell_spread_f64, 1.0);
        assert_eq!(warhead.percent_at_max_f64, 1.0);
        // Under Ares the native raw11 read is skipped and the extension owns
        // Verses, so check the interaction a game read either way consults.
        let multiplier = |armor| f64::from_bits(warhead.interaction(armor).multiplier().bits());
        assert_eq!(multiplier(armor_index("none")), verses);
        assert_eq!(multiplier(armor_index("light")), 0.0);
    }
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let falling = sim
        .spawn_object(kind, "Russians", 10, 16, 0, &rules)
        .unwrap();
    let observer = sim
        .spawn_object("OBSERVER", "Russians", 11, 16, 0, &rules)
        .unwrap();
    let holder = sim
        .spawn_object("HOLDER", "Americans", 18, 16, 0, &rules)
        .unwrap();
    assert_eq!(
        rules.combat_damage.death_weapon.as_deref(),
        Some("DropWeapon")
    );
    (sim, rules, falling, observer, holder)
}

/// Replay the original notice's damage/guard inputs through real damage
/// receivers. The native corpus observes the two bullet leaves; this scene
/// supplies an adjacent ground observer outside the elevated second blast,
/// so only the first C4 impact can reduce its health. XY is translated to
/// the arena; native Z, strength, health and multiplier are retained.
#[test]
fn aircraft_lift_notice_damage_matches_original_controls() {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/magnetron_aircraft_lift.json");
    let rows = corpus["impact_controls"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    for row in rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let overrides = format!(
            "[CombatDamage]\nCurrentStrengthDamage={}\nFallingDamageMultiplier={}\n",
            if input["current_strength_damage"].as_bool().unwrap() {
                "yes"
            } else {
                "no"
            },
            input["multiplier"].as_f64().unwrap(),
        );
        let (mut sim, rules, falling, observer, holder) =
            lifted_impact_scene("DROP_AIR", &overrides);
        assert_eq!(
            rules.object("DROP_AIR").unwrap().strength,
            corpus["inputs"]["types"]["ORCA"]["strength"]
        );
        let lifted = input["lifted"].as_bool().unwrap();
        sim.remove_entity_occupancy(falling);
        let (entity, health) = sim.substrate.entities.get_mut_with_health(falling).unwrap();
        health.set_for_test(input["health"].as_i64().unwrap() as i32);
        entity
            .position
            .set_exact_z_leptons_for_test(Some(input["z"].as_i64().unwrap() as i32));
        entity.lift_mut().set_swap_active_for_test(lifted);
        if input["credit"].as_bool().unwrap() {
            entity
                .seldom
                .drop_credit
                .set_manipulated_by_for_test(Some(holder));
        }
        sim.add_entity_occupancy(falling);
        let calls = row["calls"].as_array().unwrap();
        let bullets: Vec<_> = calls
            .iter()
            .filter(|call| call["call"] == "create_bullet")
            .collect();
        assert_eq!(bullets.len(), if lifted { 2 } else { 0 }, "{name}");
        assert!(
            bullets.iter().all(|call| call["warhead"] == "rules_c4"),
            "{name}"
        );
        let ground_damage = bullets
            .first()
            .map_or(0, |call| call["damage"].as_i64().unwrap() as i32);
        assert!(!sim.jumpjet_crash_impact(
            falling,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
        assert_eq!(
            sim.substrate
                .entities
                .health(observer)
                .unwrap()
                .current(),
            2000 - ground_damage,
            "{name}"
        );
        assert_eq!(
            sim.substrate.entities.is_object_alive(falling),
            row["return_value"] == 0,
            "{name}"
        );
        assert!(
            sim.projectiles.is_empty(),
            "{name}: synchronous bullets retire"
        );
    }
}

/// The original54CE26..54CE6A controls keep Aircraft Can_Enter_Cell at0,
/// then differ only in the Wheel passability row. Their supplied cell has no
/// raw occupation, although Imbue has enabled Foot occupation. The native
/// crop omits State5's preceding Mark work. This synthetic Rust scene disables
/// occupation solely to retain that measured empty-cell input across its
/// low-altitude State5 prefix; it does not reproduce the native Foot flag or
/// takeoff/Mark history. At the gate, clear reaches descent and refusal
/// reaches the impact notice instead of silently landing.
#[test]
fn aircraft_drop_landing_uses_original_wheel_controls() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::rules::terrain_rules::SpeedCostProfile;
    use crate::sim::movement::jumpjet_movement::jumpjet_flight::{
        STATE_CRASH, STATE_CRASHED, STATE_DESCEND,
    };
    let corpus = crate::test_fixture::json("tools/spatial_oracle/magnetron_aircraft_lift.json");
    let rows = corpus["landing_controls"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        let input = &row["input"];
        let (mut sim, rules, falling, _, _) = lifted_impact_scene("DROP_AIR", "");
        let speeds = input["speed_rows"].as_array().unwrap();
        assert_eq!(speeds.len(), 9);
        assert!(speeds.iter().all(|speed| speed == &speeds[0]));
        let percent = (speeds[0].as_f64().unwrap() * 100.0) as u8;
        let cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(10, 16)
            .unwrap();
        cell.land_type = input["land_type"].as_u64().unwrap() as u8;
        cell.speed_costs = SpeedCostProfile {
            foot: Some(crate::rules::terrain_rules::test_speed_percent(percent)),
            track: Some(crate::rules::terrain_rules::test_speed_percent(percent)),
            wheel: Some(crate::rules::terrain_rules::test_speed_percent(percent)),
            float: Some(crate::rules::terrain_rules::test_speed_percent(percent)),
            amphibious: Some(crate::rules::terrain_rules::test_speed_percent(percent)),
            float_beach: Some(crate::rules::terrain_rules::test_speed_percent(percent)),
            hover: Some(crate::rules::terrain_rules::test_speed_percent(percent)),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        };
        cell.base_speed_costs = cell.speed_costs.clone();
        assert_eq!(
            aircraft_can_enter(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &sim.session,
                &sim.fog,
                &*sim.team_script_vm,
                sim.map.resolved_terrain.as_ref(),
                falling,
                (10, 16)
            ),
            row["can_enter_cell"]
        );
        sim.remove_entity_occupancy(falling);
        let frame = sim.session.binary_frame();
        sim.substrate
            .entities
            .set_foot_occupation_enabled_for_test(falling, false);
        let entity = sim.substrate.entities.get_mut(falling).unwrap();
        entity.position.set_exact_z_leptons_for_test(Some(5));
        entity.lift_mut().set_swap_active_for_test(true);
        entity
            .seldom
            .drop_credit
            .set_being_manipulated_for_test(true);
        entity.crash.set_crashing_for_test(true);
        let locomotor = entity.locomotor.as_mut().unwrap();
        assert!(locomotor.begin_piggyback_linked(
            LocomotorKind::Jumpjet,
            rules.object("DROP_AIR").unwrap(),
            frame,
            None
        ));
        let runtime = locomotor.jumpjet_runtime_mut().unwrap();
        *runtime = runtime
            .clone()
            .with_phase_for_test(STATE_CRASH)
            .with_moving_for_test(false);
        sim.add_entity_occupancy(falling);
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(10, 16),
            0,
            "the supplied native gate cell has no raw occupation"
        );
        let stats = sim
            .tick_air_movement_with_cell_lists_one(
                falling,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let phase = sim
            .substrate
            .entities
            .get(falling)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .phase();
        let admitted = row["entry"] == 0;
        assert_eq!(row["wheel_clear"], admitted);
        assert_eq!(
            phase,
            if admitted {
                STATE_DESCEND
            } else {
                STATE_CRASHED
            },
            "{}",
            input["name"]
        );
        assert_eq!(stats.impact, !admitted, "{}", input["name"]);
    }
}

/// Original746100 executes both falling constructions and their complete
/// Detonate/Release calls with a supplied Unit receiver. This comparison is
/// deliberately the constructor/observer/destructor boundary; the real TELE
/// drop in locomotor_lift_tests covers the full Unit death and nested effects.
#[test]
fn magnetron_temporary_bullet_state_matches_original_construction() {
    use crate::sim::native_identity::NativeUniqueIdCursor;
    use crate::sim::projectile::{ProjectileCoord, ProjectilePayload, ProjectileTarget};
    use crate::sim::world::UninitContext;
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = fixture.rules;
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/magnetron_drop.json",
    ))
    .unwrap();
    for row in corpus["cases"].as_array().unwrap() {
        assert_eq!(
            row["input"]["health"],
            rules.object("MTNK").unwrap().strength
        );
        let weapon = rules
            .weapon(rules.combat_damage.death_weapon.as_deref().unwrap())
            .unwrap();
        assert_eq!(weapon.projectile.as_deref(), Some("Invisible"));
        assert!(!weapon.bright && weapon.rad_level == 0);
        for (index, expected) in row["bullets"].as_array().unwrap().iter().enumerate() {
            let state = &expected["constructed"];
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
            sim.map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(10, 20)
                .unwrap()
                .level = 6;
            let falling = sim
                .spawn_object("MTNK", "Russians", 10, 20, 0, &rules)
                .unwrap();
            let credit = sim
                .spawn_object("TELE", "Americans", 15, 20, 0, &rules)
                .unwrap();
            let source = if row["input"]["source_self"] == true {
                falling
            } else {
                credit
            };
            sim.session
                .set_binary_frame_for_test(row["input"]["frame"].as_u64().unwrap() as u32);
            sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(
                state["native_id"].as_u64().unwrap() as u32 - 1,
            ));
            let warhead = if index == 0 {
                &rules.bridge_warheads.crush_name
            } else {
                &rules.bridge_warheads.c4_name
            };
            let payload = ProjectilePayload::new(
                rules.object("MTNK").unwrap().strength,
                sim.interner.intern(warhead),
                weapon
                    .projectile
                    .as_deref()
                    .map(|name| sim.interner.intern(name)),
                true,
            );
            let id = construct_projectile(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                &sim.houses,
                sim.session.binary_frame(),
                source,
                ProjectileTarget::Entity(falling),
                payload,
                &rules,
            );
            let bullet = sim.projectiles.get(id).unwrap();
            assert_eq!(bullet.native_unique_id(), state["native_id"]);
            assert_eq!(bullet.position(), ProjectileCoord::new(0, 0, 0));
            assert_eq!(
                serde_json::json!([
                    bullet.position().x,
                    bullet.position().y,
                    bullet.position().z
                ]),
                state["location"]
            );
            assert_eq!(bullet.source_id(), source);
            assert_eq!(bullet.target(), ProjectileTarget::Entity(falling));
            assert_eq!(bullet.payload().base_damage, state["damage"]);
            assert_eq!(
                bullet.payload().damage_multiplier(),
                state["damage_multiplier"]
            );
            assert_eq!(
                sim.interner.resolve(bullet.payload().warhead),
                state["warhead"]
            );
            assert_eq!(
                sim.interner
                    .resolve(bullet.payload().projectile_type().unwrap()),
                state["projectile"]
            );
            assert_eq!(bullet.payload().bright(), state["bright"]);
            assert!(
                bullet.payload().installed_weapon().is_none()
                    && state["installed_weapon"].is_null()
            );
            assert_eq!(
                i32::from(bullet.speed_leptons_per_frame()),
                state["maximum_speed"]
            );
            assert_eq!(bullet.arm_timer().start_frame(), state["timers"][2]);
            assert_eq!(bullet.arm_timer().duration(), state["timers"][3]);
            assert_eq!(bullet.proximity_reference(), ProjectileCoord::new(0, 0, 0));
            assert_eq!(bullet.last_distance_half(), 0);
            assert!(!sim.in_logic_vector(bullet.id()) && state["in_logic"] == false);
            assert!(!bullet.on_bridge() && state["on_bridge"] == false);
            assert_eq!(sim.substrate.display.layer_of(id), None);
            assert!(
                state["object_registered"] == true
                    && state["bullet_registered"] == true
                    && state["expiry_registered"] == true
            );
            if index == 0 {
                sim.notify_pointer_expired(falling, UninitContext::new(&rules));
                let repaired = sim.projectiles.get(id).unwrap();
                assert_eq!(repaired.target(), ProjectileTarget::Cell { rx: 10, ry: 20 });
                assert_eq!(expected["after_detonate"]["target"]["kind"], "cell");
                assert_eq!(
                    repaired.source_id() == crate::sim::combat::RAD_NO_ATTACKER,
                    expected["after_detonate"]["source"].is_null()
                );
            }
            destroy_unfired_projectile(&mut sim.substrate, &sim.projectiles, id);
            sim.apply_call_follow_ups_for_test(&rules);
            assert!(sim.projectiles.get(id).is_none());
            assert!(!sim.substrate.logic.as_slice().contains(&id));
            assert_eq!(sim.substrate.display.layer_of(id), None);
            assert!(
                expected["destroyed"]["object_registered"] == false
                    && expected["destroyed"]["bullet_registered"] == false
                    && expected["destroyed"]["expiry_registered"] == false
            );
        }
    }
}

/// The native Unit receiver is supplied and makes no RNG draws or effect
/// births. An empty receiver boundary isolates the same two Detonate tails:
/// real constructor -> scatter/light/Anim -> Release, without claiming the
/// full Unit-death callback is represented by an empty cell. The actual TELE
/// integration test above that boundary covers damage, credit and expiry.
// Vanilla goldens: Phobos skips the Inviso scatter (`0x469AC1` ->
// `0x469AF0`) and scatters each animation itself, which shifts the stream.
#[cfg(not(feature = "phobos"))]
#[test]
fn magnetron_temporary_bullet_tails_match_original_rng_lights_and_ids() {
    use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER};
    use crate::sim::native_identity::NativeUniqueIdCursor;
    use crate::sim::projectile::{
        ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
        ProjectileTarget,
    };
    use crate::sim::world::FrameEffects;
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = fixture.rules;
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/magnetron_drop.json",
    ))
    .unwrap();
    // Both native source cases execute identical tails. Source/target expiry
    // differences are compared by the constructor/observer test separately.
    let row = &corpus["cases"][0];
    for input in row["effect_inputs"].as_array().unwrap() {
        rules.bind_anim_frame_count_for_test(
            input["name"].as_str().unwrap(),
            input["frame_count"].as_i64().unwrap() as i32,
        );
    }
    let mut sim = Simulation::with_seed(31);
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    for cell in sim
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cells_mut_for_test()
    {
        cell.level = 6;
    }
    sim.session
        .set_binary_frame_for_test(row["input"]["frame"].as_u64().unwrap() as u32);
    sim.main_rng =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
    sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
    sim.mapgen_rng =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["mapgen"].as_str().unwrap());
    sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(
        row["native_id_before"].as_u64().unwrap() as u32,
    ));
    let native_lights: Vec<_> = row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "combat_light")
        .collect();
    let native_anims: Vec<_> = row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "anim_ctor")
        .collect();
    for (index, expected) in row["bullets"].as_array().unwrap().iter().enumerate() {
        let state = &expected["constructed"];
        let payload = ProjectilePayload::new(
            state["damage"].as_i64().unwrap() as i32,
            sim.interner.intern(state["warhead"].as_str().unwrap()),
            Some(sim.interner.intern(state["projectile"].as_str().unwrap())),
            state["bright"].as_bool().unwrap(),
        );
        let target = ProjectileTarget::Cell { rx: 10, ry: 20 };
        let id = construct_projectile(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &sim.houses,
            sim.session.binary_frame(),
            RAD_NO_ATTACKER,
            target,
            payload,
            &rules,
        );
        assert_eq!(
            sim.projectiles.get(id).unwrap().native_unique_id(),
            state["native_id"]
        );
        let impact = ProjectileCoord::new(
            expected["impact"][0].as_i64().unwrap() as i32,
            expected["impact"][1].as_i64().unwrap() as i32,
            expected["impact"][2].as_i64().unwrap() as i32,
        );
        sim.commit_projectile_detonations(
            &rules,
            None,
            &[ProjectileDetonation {
                projectile_id: id,
                source_id: RAD_NO_ATTACKER,
                target,
                impact,
                payload,
                reason: ProjectileDetonationReason::DeathWeapon,
            }],
            &mut FrameEffects::default(),
        );
        assert_eq!(sim.combat_light_requests.len(), index + 1);
        let CombatLightRequest::Impact {
            target_id,
            damage,
            warhead_ref,
            coord,
            force_create,
            flags,
        } = &sim.combat_light_requests[index]
        else {
            panic!("native impact light");
        };
        let light = native_lights[index];
        assert_eq!(*target_id, None);
        assert_eq!(*damage, light["damage"]);
        assert_eq!(sim.interner.resolve(*warhead_ref), light["warhead"]);
        assert_eq!(
            serde_json::json!([coord.x, coord.y, coord.z]),
            light["location"]
        );
        assert_eq!(*force_create, light["force"] == 1);
        assert_eq!(*flags, light["flags"]);
        let anim = sim
            .substrate
            .anims
            .iter()
            .find(|(_, anim)| {
                anim.native_unique_id() as u64 == native_anims[index]["native_id"].as_u64().unwrap()
            })
            .map(|(_, anim)| anim)
            .expect("interleaved native Anim allocation");
        assert_eq!(
            sim.interner.resolve(anim.type_id()),
            native_anims[index]["name"]
        );
        assert_eq!(
            serde_json::json!([
                anim.world_coord().x,
                anim.world_coord().y,
                anim.world_coord().z
            ]),
            native_anims[index]["location"]
        );
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            expected["rng_after"]["scenario"]
        );
        destroy_unfired_projectile(&mut sim.substrate, &sim.projectiles, id);
        sim.apply_call_follow_ups_for_test(&rules);
        assert!(sim.projectiles.get(id).is_none());
    }
    assert_eq!(sim.substrate.anims.len(), native_anims.len());
    assert_eq!(
        sim.native_unique_ids.as_ref().unwrap().current_raw(),
        row["native_id_after"]
    );
    assert_eq!(sim.main_rng.native_state_hex(), row["rng_after"]["main"]);
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        row["rng_after"]["scenario"]
    );
    assert_eq!(
        sim.mapgen_rng.native_state_hex(),
        row["rng_after"]["mapgen"]
    );
}

/// The oracle's aircraft stands at the centre of cell (52, 52).
const START: i32 = 52 * 256 + 128;

fn oracle() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/aircraft_crash.json")
}

fn int(input: &serde_json::Value, name: &str, default: i64) -> i64 {
    input[name].as_i64().unwrap_or(default)
}

/// The oracle's sound indices, as named sounds: the type's land/water cues
/// (12, 33) and the `[AudioVisual]` fallbacks (71, 70).
fn sound_name(index: i64) -> &'static str {
    match index {
        12 => "TypeLand",
        33 => "TypeWater",
        70 => "RulesWater",
        71 => "RulesLand",
        other => panic!("unmapped oracle sound index {other}"),
    }
}

fn rules_for(input: &serde_json::Value, category: EntityCategory) -> RuleSet {
    let (registry, locomotor) = match category {
        EntityCategory::Aircraft => (
            "[AircraftTypes]\n0=TEST\n[VehicleTypes]\n0=VICTIM",
            "4A582746",
        ),
        EntityCategory::Unit => ("[VehicleTypes]\n0=VICTIM\n1=TEST", "4A582741"),
        _ => unreachable!("crash fixture needs an aircraft or a ground vehicle"),
    };
    let mut sounds = String::new();
    let land = int(input, "land_sound", 12);
    if land != -1 {
        sounds += &format!("ImpactLandSound={}\n", sound_name(land));
    }
    let water = int(input, "water_sound", -1);
    if water != -1 {
        sounds += &format!("ImpactWaterSound={}\n", sound_name(water));
    }
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nFlightLevel=1500\n\
         [AudioVisual]\nConditionRed=0.25\nImpactLandSound=RulesLand\nImpactWaterSound=RulesWater\n\
         {registry}\n[Animations]\n0=SGRYSMK1\n\
         [TEST]\nStrength={}\nSpeed={}\nLandable=yes\nPrimary=CrashGun\n\
         Locomotor={{{locomotor}-9839-11D1-B709-00A024DDAFD1}}\n{sounds}{}\n\
         [VICTIM]\nStrength=1000\nArmor=none\n\
         [CrashGun]\nDamage=150\nWarhead=CrashWH\n\
         [CrashWH]\nCellSpread=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Clear]\nTrack=100%\n",
        int(input, "strength", 150),
        int(input, "ini_speed", 14),
        input["type_extra"].as_str().unwrap_or(""),
    )))
    .unwrap();
    // The oracle records Crash's Stun without running it. VERA's runs, and
    // its Fly Stop_Moving asks Find_Attack_Cell for the cell under the
    // aircraft; Track-passable Clear land is taken without a Scenario draw
    // (aircraft_move's rows), so the stream compares past it.
    // aircraft_crash.py supplies Rules+1708=0.25. Native ReadAudioVisual
    // 0066B337..0066B35E owns this key; the constructor default is 0.5.
    assert_eq!(
        rules.general.condition_red, 0.25,
        "oracle fixture threshold"
    );
    let mut art =
        crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str("[SGRYSMK1]\nRate=100\n"));
    art.bind_anim_frame_count_for_test("SGRYSMK1", 20);
    rules.replace_art_registry_for_test(art);
    rules
}

/// One aircraft in the oracle's airborne state over a flat 70x70 map whose
/// MapSize is 64x64 (the oracle's `In_Bounds` diamond).
fn fixture(input: &serde_json::Value) -> (Simulation, RuleSet) {
    crash_fixture(input, EntityCategory::Aircraft)
}

fn crash_fixture(input: &serde_json::Value, category: EntityCategory) -> (Simulation, RuleSet) {
    let mut rules = rules_for(input, category);
    // The existing native crash component supplies an admitted voxel body;
    // this headless fixture does not execute an asset loader.
    rules.supply_loaded_voxel_for_test("TEST");
    let mut sim = Simulation::with_seed(0);
    let level = int(input, "level", 0) as u8;
    install_common_raw_terrain(&mut sim, 70, 70, level, None);
    {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        for ry in 44..68 {
            for rx in 44..68 {
                let cell = terrain.cell_mut_for_test(rx, ry).unwrap();
                cell.land_type = int(input, "land_type", 0) as u8;
                if input["bridge"].as_bool() == Some(true) {
                    cell.bridge_facts.raw_flags |= 0x100;
                }
            }
        }
    }
    sim.playfield_bounds = Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 64,
        off_fc: 0,
        off_100: 0,
        off_104: 64,
        off_108: 64,
    });
    sim.playfield_size_height = Some(64);
    sim.session
        .set_binary_frame_for_test(int(input, "frame", 1000) as u32);
    sim.scenario_rng = SimRng::new(int(input, "seed", 1) as u64);
    assert_eq!(sim.substrate.allocate_stable_id(), 1);
    insert_entity(&mut sim, 1, category);
    sim.substrate.entities.get_mut(1).unwrap().locomotor = Some(LocomotorState::from_object_type(
        rules.object("TEST").unwrap(),
        0,
    ));
    assert!(matches!(
        sim.try_reveal_entity(
            1,
            RevealRequest {
                position: RevealPosition::new(
                    52,
                    52,
                    level,
                    None,
                    SimFixed::from_num(128),
                    SimFixed::from_num(128)
                ),
                placement: PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            }
        ),
        RevealOutcome::Revealed { .. }
    ));
    sim.remove_entity_occupancy(1);
    let xyz = input["xyz"].as_array().map_or([START, START, 1500], |a| {
        [0, 1, 2].map(|i| a[i].as_i64().unwrap() as i32)
    });
    assert_eq!((xyz[0], xyz[1]), (START, START));
    let frame = sim.session.binary_frame();
    let mut facing = FacingClass::new(
        int(input, "facing", 0x4000) as u16,
        int(input, "rot", 5) as i32,
    );
    if let Some(turn_to) = input["turn_to"].as_i64() {
        facing.set(turn_to as u16, frame - int(input, "turn_age", 0) as u32);
    }
    *sim.substrate.entities.body_facing_mut_for_test(1).unwrap() = facing;
    let (entity, health) = sim.substrate.entities.get_mut_with_health(1).unwrap();
    entity.position.set_exact_z_leptons_for_test(Some(xyz[2]));
    health.set_for_test(int(input, "health", 0) as i32);
    entity
        .crash
        .set_crashing_for_test(int(input, "crashing", 1) != 0);
    if category.is_aircraft() {
        let loco = entity.locomotor.as_mut().unwrap();
        loco.set_fly_target_height(int(input, "target_height", 1500) as i32);
        loco.fly_runtime_mut()
            .unwrap()
            .set_current_speed_for_test(
                SimFixed::from_bits(int(input, "speed_bits", 65536) as i32),
            );
        if int(input, "moving", 1) != 0 {
            let destination = input["destination"].as_array().map_or(
                DriveCoord {
                    x: 64 * 256,
                    y: 52 * 256,
                    z: 1500,
                },
                |a| DriveCoord {
                    x: a[0].as_i64().unwrap() as i32,
                    y: a[1].as_i64().unwrap() as i32,
                    z: a[2].as_i64().unwrap() as i32,
                },
            );
            loco.fly_runtime_mut()
                .unwrap()
                .retain_destination(destination, None, || 0);
        }
    }
    sim.add_entity_occupancy(1);
    (sim, rules)
}

/// Live NULL Crash4DEC51 calls RecordKill once before zeroing Health4DEC72.
/// Dead-Fly impact4CD89B calls UnInit5F65F0, which has no second kill callback.
/// The native live_seed5 row records the first call; retirement must not add a
/// compatibility fallback loss after the shared immediate accounting owner.
#[test]
fn live_null_crash_books_one_loss_through_impact_and_retirement() {
    let native = oracle();
    let row = native["crash"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "live_seed5")
        .unwrap();
    let mut input = row["input"].clone();
    input["crashing"] = serde_json::json!(0);
    let (mut sim, rules) = fixture(&input);
    let owner = sim.substrate.entities.get(1).unwrap().owner();
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let callbacks = row["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|call| call["call"] == "record_kill")
        .count() as u32;
    assert_eq!(callbacks, 1);
    assert!(sim.foot_crash(
        1,
        None,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(sim.houses[&owner].stats().units_lost(), callbacks);

    let mut reached_impact = false;
    for _ in 0..128 {
        let session = &mut sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        if sim
            .tick_air_movement_with_cell_lists_one(
                1,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap()
            .impact
        {
            sim.fly_crash_impact(
                1,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            reached_impact = true;
            break;
        }
    }
    assert!(
        reached_impact,
        "the ordinary dead-Fly movement reaches ground"
    );
    assert!(!sim.substrate.entities.is_active(1));
    assert_eq!(
        sim.houses[&owner].stats().units_lost(),
        callbacks,
        "impact UnInit does not add a second loss"
    );
    sim.process_pending_delete_with(
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
        1,
        false,
    );
    assert!(!sim.substrate.entities.contains(1));
    assert_eq!(sim.houses[&owner].stats().units_lost(), callbacks);
}

/// Phobos `CrashSpin.Multiplier` (hook `0x4DECBB`,
/// `Ext/Techno/Hooks.Misc.cpp:978-999`): positive values scale the two visual
/// rates before the f32 store chop; the RNG stream and impact path stay the
/// same. The retail 1.0 default leaves the rates untouched.
#[test]
fn crash_spin_multiplier_scales_the_written_rates_only() {
    let call = |extra: &str| {
        let (mut sim, rules) = fixture(&serde_json::json!({
            "health": 150,
            "crashing": 0,
            "seed": 7,
            "type_extra": extra,
        }));
        let owner = sim.substrate.entities.get(1).unwrap().owner();
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        assert!(sim.foot_crash(
            1,
            None,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        let state = sim.substrate.entities.rocking(1).expect("Crash writes the spin");
        (
            state.vel_sideways().to_num::<f32>(),
            state.vel_forwards().to_num::<f32>(),
            sim.scenario_rng.native_state_hex(),
            rules.phobos(),
        )
    };

    let retail = call("");
    let scaled = call("CrashSpin.Multiplier=2\n");

    assert!(!retail.3, "the retail type does not open Phobos");
    assert!(scaled.3, "the type key alone opens Phobos");
    assert_eq!(
        retail.2, scaled.2,
        "the multiplier must not spend another Scenario draw"
    );
    assert_eq!(
        scaled.0,
        retail.0 * 2.0,
        "sideways rate doubles before the f32 store: {} -> {}",
        retail.0,
        scaled.0
    );
    assert_eq!(
        scaled.1,
        retail.1 * 2.0,
        "forward rate doubles before the f32 store: {} -> {}",
        retail.1,
        scaled.1
    );
}

/// The multiplier folds into the whole double product before the store chop
/// (`Ext/Techno/Hooks.Misc.cpp:982-997`), so a factor of two is exact in both
/// rates, floor included; this does not rely on `SimFixed` re-scaling.
#[test]
fn the_crash_spin_multiplier_folds_before_the_f32_store() {
    let two = NativeF64Bits::from_bits(f64::from(2.0_f32).to_bits());
    let one = NativeF64Bits::from_bits(f64::from(1.0_f32).to_bits());
    let sideways = NativeF64Bits::from_bits(0x3fc3_3333_3333_3333);
    let tenth = NativeF64Bits::from_bits(0x3fb9_9999_9999_999a);
    for draw in [1, 0x1234_5678, 0x7fff_fffe] {
        for (spread, floor) in [(sideways, Some(tenth)), (tenth, None)] {
            let scaled =
                f32::from_bits(super::crash::spin_rate_bits(draw, spread, floor, Some(two)).bits());
            let stock =
                f32::from_bits(super::crash::spin_rate_bits(draw, spread, floor, Some(one)).bits());
            assert_eq!(scaled, stock * 2.0, "draw {draw:#x}");
        }
    }
}

/// The multiplier is a Fly-only consumer: a ground crash on a type that also
/// carries the key keeps the retail spin rates.
#[test]
fn crash_spin_multiplier_does_not_scale_a_ground_crash() {
    let call = |extra: &str| {
        let (mut sim, rules) = crash_fixture(
            &serde_json::json!({
                "health": 150,
                "crashing": 0,
                "seed": 7,
                "type_extra": extra,
            }),
            EntityCategory::Unit,
        );
        let owner = sim.substrate.entities.get(1).unwrap().owner();
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        assert!(sim.foot_crash(
            1,
            None,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        let state = sim.substrate.entities.rocking(1).expect("Crash writes the spin");
        (
            state.vel_sideways().to_num::<f32>(),
            state.vel_forwards().to_num::<f32>(),
        )
    };

    let retail = call("");
    let scaled = call("CrashSpin.Multiplier=2\n");
    assert_eq!(scaled, retail, "a non-Fly crash ignores the multiplier");
}

/// A value `<= 0` replaces the whole spin block: neither the three Scenario
/// draws nor the `RockingState` happen, matching `0x4DECBB`'s `SkipGameCode`.
#[test]
fn crash_spin_multiplier_at_or_below_zero_skips_the_spin_and_draws() {
    for multiplier in ["0.0", "-1.0"] {
        let (mut sim, rules) = fixture(&serde_json::json!({
            "health": 150,
            "crashing": 0,
            "seed": 7,
            "type_extra": format!("CrashSpin.Multiplier={multiplier}\n"),
        }));
        let owner = sim.substrate.entities.get(1).unwrap().owner();
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        let before = sim.scenario_rng.state();
        assert!(sim.foot_crash(
            1,
            None,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        assert!(
            sim.substrate.entities.rocking(1).is_none(),
            "{multiplier} skips the spin state"
        );
        assert_eq!(
            sim.scenario_rng.state(),
            before,
            "{multiplier} skips all three Scenario draws"
        );
    }
}

/// Two retail-like Jumpjets shot down in the air: `ZEP` as the Kirov, `DISK`
/// as the Floating Disc, the only retail type with `TiltCrashJumpjet=yes`.
fn jumpjet_crash_rules(phobos: bool) -> RuleSet {
    let jumpjet = "Strength=300\nArmor=light\nSpeed=8\nROT=5\nSight=8\nCrashable=yes\n\
         JumpJet=yes\nBalloonHover=yes\nJumpjetSpeed=20\nJumpjetClimb=20\n\
         JumpjetHeight=1000\nJumpjetCrash=20\nMovementZone=Fly\nSpeedType=Winged\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n";
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[VehicleTypes]\n0=ZEP\n1=DISK\n[ZEP]\n{jumpjet}[DISK]\n{jumpjet}TiltCrashJumpjet=yes\n\
         [Warheads]\n0=WH\n[WH]\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .unwrap();
    for kind in ["ZEP", "DISK"] {
        rules.supply_loaded_voxel_for_test(kind);
    }
    rules.set_phobos_for_test(phobos);
    rules
}

/// Phobos draws whatever angles a Jumpjet has, so it stops the crash spin of a
/// type without `TiltCrashJumpjet=` instead. The original turns the angles of
/// every type and draws only the Floating Disc's.
#[test]
fn phobos_keeps_a_falling_jumpjet_level_unless_its_type_tilts() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::path_grid_snapshot;

    for (phobos, kind, spins) in [
        (false, "ZEP", true),
        (false, "DISK", true),
        (true, "ZEP", false),
        (true, "DISK", true),
    ] {
        let label = format!("{kind} phobos={phobos}");
        let rules = jumpjet_crash_rules(phobos);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        let id = sim
            .spawn_object(kind, "Americans", 10, 10, 64, &rules)
            .expect("spawn");
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        let mut step = |sim: &mut Simulation, orders: &[CommandEnvelope]| {
            let grid = path_grid_snapshot(&sim.map.path_grid);
            assert!(
                sim.advance_tick(orders, Some(&rules), grid.as_deref(), None, 67)
                    .frame_committed
            );
        };
        let height = |sim: &Simulation| {
            let entity = sim.substrate.entities.get(id).unwrap();
            crate::sim::movement::ground_pose::position_world_coord(&entity.position).z
        };
        let order = CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::Move {
                entity_id: id,
                target_rx: 20,
                target_ry: 10,
            },
        );
        step(&mut sim, &[order]);
        for _ in 0..200 {
            if height(&sim) > 800 {
                break;
            }
            step(&mut sim, &[]);
        }
        assert!(height(&sim) > 800, "{label}: airborne");
        assert_eq!(sim.substrate.entities.rocking_angles_native(id), [0.0; 2]);

        let warhead = sim.interner.intern("WH");
        sim.commit_direct_damage_receiver(
            &rules,
            None,
            crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                1000,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                warhead,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: false,
                    arg6: false,
                },
            ),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            sim.substrate.entities.get(id).unwrap().crash.is_crashing(),
            "{label}"
        );
        let mut tilts = Vec::new();
        for _ in 0..600 {
            step(&mut sim, &[]);
            if !sim
                .substrate
                .entities
                .status(id)
                .is_some_and(|status| status.is_object_alive())
            {
                break;
            }
            tilts.push(sim.substrate.entities.rocking_angles_native(id));
        }
        assert!(
            (10..600).contains(&tilts.len()),
            "{label}: it falls and lands"
        );
        assert_eq!(
            tilts.iter().any(|&angles| angles != [0.0; 2]),
            spins,
            "{label}: {tilts:?}"
        );
    }
}

/// The check at `0x0070B649` alone: it asks for the crash, the locomotor and
/// the type key.
#[test]
fn phobos_stops_only_a_crashing_jumpjets_spin() {
    use crate::rules::locomotor_type::LocomotorKind;

    let rules = jumpjet_crash_rules(true);
    for (kind, locomotor, crashing, stops) in [
        ("ZEP", LocomotorKind::Jumpjet, true, true),
        ("DISK", LocomotorKind::Jumpjet, true, false),
        ("ZEP", LocomotorKind::Jumpjet, false, false),
        ("ZEP", LocomotorKind::Fly, true, false),
    ] {
        let mut entity =
            crate::sim::game_entity::GameEntity::test_default(1, kind, "Americans", 10, 10);
        entity.locomotor = Some(LocomotorState::for_test_kind(locomotor));
        entity.crash.set_crashing_for_test(crashing);
        assert_eq!(
            crate::sim::rocking::phobos_stops_crash_spin(&entity, rules.object(kind).unwrap()),
            stops,
            "{kind} {locomotor:?} crashing={crashing}"
        );
    }
}

/// A save in mid-fall restores the latch, its seen edge, the fall counter and
/// the spin: the loaded and the continuing worlds fall frame for frame to the
/// same impact.
#[test]
fn a_crash_saved_in_mid_fall_lands_like_the_original() {
    use crate::sim::combat::combat_aoe::AreaDamageReceiver;
    use crate::sim::snapshot::GameSnapshot;
    let (mut sim, rules) = fixture(&serde_json::json!({"health": 150, "crashing": 0}));
    let soviets = sim.interner.intern("Soviets");
    let warhead = sim.interner.intern("CrashWH");
    let hit = crate::sim::combat::EntityDamageEvent::area(
        1,
        200,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        Some(soviets),
        warhead,
    );
    sim.commit_noncombat_aoe_receivers(
        &rules,
        None,
        &[AreaDamageReceiver::Entity(hit)],
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(sim.substrate.entities.get(1).unwrap().crash.is_crashing());
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    let tick = |sim: &mut Simulation| {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    };
    for _ in 0..10 {
        tick(&mut sim);
    }
    assert!(sim.substrate.entities.get(1).unwrap().crash.seen());

    sim.scenario_rng = SimRng::new(0);
    let bytes = GameSnapshot::save(&sim, 0, 0, "crash in mid-fall", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    restored.map.resolved_terrain = sim.map.resolved_terrain.clone();
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.state_hash(), sim.state_hash());

    let alive = |sim: &Simulation| sim.substrate.entities.is_object_alive(1);
    let mut frames = 0;
    while alive(&sim) {
        frames += 1;
        assert!(frames < 60, "the fall reaches the ground");
        tick(&mut sim);
        tick(&mut restored);
        assert_eq!(restored.state_hash(), sim.state_hash(), "frame {frames}");
        assert_eq!(alive(&restored), alive(&sim));
    }
}

/// `0x004DAD10..0x004DAD59`: the crash edge plays `VoiceCrashing=` for an
/// owner `HouseClass::IsHumanPlayer @ 0x0050B6F0` admits, which in campaign
/// includes a `PlayerControl=` house that is not `IsHuman` (`0x0050B703`), as
/// an unfiltered positional `PlayAt @ 0x007509E0`.
#[test]
fn campaign_player_controlled_house_hears_voice_crashing() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=150\nVoiceCrashing=OrcaFalls\n",
    ))
    .unwrap();
    let mut orca = crate::sim::game_entity::GameEntity::test_default_of_category(
        1,
        "ORCA",
        "Americans",
        10,
        10,
        EntityCategory::Aircraft,
    );
    orca.crash.set_crashing_for_test(true);
    let mut sim = Simulation::with_seed(0);
    sim.interner = crate::sim::intern::test_interner();
    let mut house = crate::sim::house_state::HouseState::new(orca.owner(), 0, None, false, 0, 10);
    house.set_player_control_for_test(true);
    sim.houses.register(house);
    sim.substrate.entities.insert(orca);
    Simulation::crash_edge_sounds(
        &sim.interner,
        &mut sim.substrate,
        &mut sim.sound_events,
        &sim.session,
        &sim.houses,
        1,
        &rules,
    );
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        super::SimSoundEvent::VocAt { sound_id, audible_to: None, .. } if sound_id.name_in(&rules) == "OrcaFalls"
    )));
}

/// A Fly wreck past the map's `Size=` diamond: the fall block drops it only
/// over a cell `MapClass::In_Bounds` admits (`0x004CD748`), so natively it
/// never reaches the ground and stays, still crashing, for good. Under Fix
/// Original Gameplay Bugs (`RuleSet::lands_off_map_fly_wreck`) it meets its
/// impact at once and is removed; over the map it falls the same frames
/// either way.
#[test]
fn fix_original_bugs_lands_a_fly_wreck_off_the_map() {
    use crate::sim::combat::combat_aoe::AreaDamageReceiver;
    let frames_to_land = |fix: bool, off_map: bool| {
        let (mut sim, mut rules) =
            fixture(&serde_json::json!({"health": 150, "crashing": 0, "moving": 0}));
        rules.general.fix_original_bugs = fix;
        let soviets = sim.interner.intern("Soviets");
        let warhead = sim.interner.intern("CrashWH");
        let hit = crate::sim::combat::EntityDamageEvent::area(
            1,
            200,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            Some(soviets),
            warhead,
        );
        sim.commit_noncombat_aoe_receivers(
            &rules,
            None,
            &[AreaDamageReceiver::Entity(hit)],
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(sim.substrate.entities.get(1).unwrap().crash.is_crashing());
        if off_map {
            // The diamond's far diagonal x + y = 64 + 2 * 10 = 84 is short of
            // the wreck's cell (52, 52).
            sim.playfield_size_height = Some(10);
            assert!(!sim.map_cell_in_bounds((52, 52)));
        }
        let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
        for frame in 1..=600 {
            sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            if !sim
                .substrate
                .entities
                .hot_of(1)
                .is_some_and(|hot| hot.status().lifecycle().object_alive())
            {
                return Some(frame);
            }
        }
        assert!(sim.substrate.entities.get(1).unwrap().crash.is_crashing());
        None
    };
    let on_map = frames_to_land(false, false).expect("a wreck over the map lands");
    assert_eq!(frames_to_land(true, false), Some(on_map));
    assert_eq!(
        frames_to_land(false, true),
        None,
        "off: the original's wreck stays"
    );
    let off_map = frames_to_land(true, true).expect("on: the wreck off the map lands");
    assert!(off_map <= 2, "on: lands at once, frame {off_map}");
}

/// A Fly wreck inside `Size=` but outside `LocalSize=`: the original lets it
/// fall to the ground, and so does a recording of the 9.5.3 client. The 9.5.4
/// client removes it at once, though only outside the playable area.
#[test]
fn a_recording_lands_a_fly_wreck_outside_the_playfield_as_its_client_did() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::combat::combat_aoe::AreaDamageReceiver;
    let frames_to_land = |client: Option<CncnetClient>, outside: bool, off_map: bool| {
        let (mut sim, mut rules) =
            fixture(&serde_json::json!({"health": 150, "crashing": 0, "moving": 0}));
        // As a recording plays; only off the map does Phobos matter here.
        rules.set_phobos_for_test(client.is_some() || off_map);
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let soviets = sim.interner.intern("Soviets");
        let warhead = sim.interner.intern("CrashWH");
        let hit = crate::sim::combat::EntityDamageEvent::area(
            1,
            200,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            Some(soviets),
            warhead,
        );
        sim.commit_noncombat_aoe_receivers(
            &rules,
            None,
            &[AreaDamageReceiver::Entity(hit)],
            &mut crate::sim::world::FrameEffects::default(),
        );
        if outside {
            // The playable area now ends short of the wreck's cell (52, 52).
            sim.playfield_bounds.as_mut().unwrap().off_108 = 10;
        }
        if off_map {
            sim.playfield_size_height = Some(10);
        }
        assert_eq!(sim.map_cell_in_bounds((52, 52)), !off_map);
        let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
        (1..=600).find(|_| {
            sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            !sim.substrate
                .entities
                .hot_of(1)
                .is_some_and(|hot| hot.status().lifecycle().object_alive())
        })
    };
    let falls = frames_to_land(None, false, false).expect("a wreck over the map lands");
    assert!(falls > 2);
    for client in [None, Some(CncnetClient::V9_5_3)] {
        assert_eq!(
            frames_to_land(client, true, false),
            Some(falls),
            "{client:?}"
        );
    }
    let new = Some(CncnetClient::V9_5_4);
    assert_eq!(frames_to_land(new, false, false), Some(falls));
    let outside = frames_to_land(new, true, false).expect("removed outside the playable area");
    assert!(outside <= 2, "at once, not on frame {outside}");
    // Past `Size=` Phobos removes it, but the 9.5.3 client's Phobos did not.
    let off_map = [None, Some(CncnetClient::V9_5_3), new]
        .map(|client| frames_to_land(client, true, true).map(|frame| frame <= 2));
    assert_eq!(off_map, [Some(true), None, Some(true)]);
}

/// A recording counts the bullet of a crashed aircraft's death weapon and,
/// with Phobos, draws the two numbers of its next cluster.
#[test]
fn a_recordings_crash_weapon_counts_its_bullet_and_draws_as_phobos() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::native_identity::NativeUniqueIdCursor;
    for phobos in [false, true] {
        for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
            let (mut sim, mut rules) = fixture(&serde_json::json!({
                "type_extra": "DeathWeapon=Boom\n[Boom]\nDamage=150\nWarhead=CrashWH\n\
                               Projectile=Shell\n[Shell]\nAG=yes\n",
            }));
            rules.set_phobos_for_test(phobos);
            rules.set_recording_for_test(client.map(RecordingRules::new));
            sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(900));
            let mut drawn = sim.scenario_rng.clone();
            sim.fly_crash_impact(
                1,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let bullets = u32::from(client.is_some());
            assert_eq!(
                sim.native_identity_cursor(),
                Some(900 + bullets),
                "{phobos} {client:?}"
            );
            if phobos && client.is_some() {
                drawn.next_range_i32_inclusive(0x100, 0x200);
                drawn.next_u32();
            }
            assert_eq!(
                sim.scenario_rng.logical_state(),
                drawn.logical_state(),
                "{phobos} {client:?}"
            );
        }
    }
}
