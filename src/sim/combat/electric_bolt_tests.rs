//! Executed FireAt6FF57D -> Spawn6FD570 -> Create6FD460 -> Init4C2A60
//! comparisons. The native birth corpus executes Building GetFLH/target
//! getters; its Spark constructor boundary is checked against the separate
//! original full constructor/Logic controls in the same corpus.

use super::electric_bolt::{self, ElectricBoltBirth};
use super::{TargetKind, WeaponSlot};
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{RetailBattleRules, retail_battle_rules_for_map};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::present_effect_anims;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::particles::spawn::spawn_effect_particle_system;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::rng_views;
use crate::sim::world::{DelayedFire, LifecycleOutput, PendingBuildingFire, Simulation, TickLane};
use serde_json::{Value, json};

fn native() -> &'static Value {
    static CORPUS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    CORPUS.get_or_init(|| {
        serde_json::from_str(crate::test_fixture::text(
            "tools/procedural_drawing_oracle/electric_bolt.json",
        ))
        .unwrap()
    })
}

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn xyz(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| int(&value[axis]))
}

fn coord(value: &Value) -> ProjectileCoord {
    let [x, y, z] = xyz(value);
    ProjectileCoord::new(x, y, z)
}

fn ordinary_birth() -> &'static Value {
    native()["birth_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["input"]["name"] == "ordinary")
        .unwrap()
}

fn ordinary_spark() -> &'static Value {
    native()["spark_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["input"]["name"] == "ordinary_detail2")
        .unwrap()
}

fn restore_rng(sim: &mut Simulation, expected: &Value) {
    sim.main_rng = SimRng::from_native_state_hex_for_test(expected["main"].as_str().unwrap());
    sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(expected["scenario"].as_str().unwrap());
    sim.mapgen_rng = SimRng::from_native_state_hex_for_test(expected["mapgen"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, expected: &Value, name: &str) {
    assert_eq!(
        sim.main_rng.native_state_hex(),
        expected["main"].as_str().unwrap(),
        "{name} full Main state"
    );
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        expected["scenario"].as_str().unwrap(),
        "{name} full Scenario state"
    );
    assert_eq!(
        sim.mapgen_rng.native_state_hex(),
        expected["mapgen"].as_str().unwrap(),
        "{name} full MapGen state"
    );
}

/// Preserve the physical layered Battle input, then supply only the native
/// fixture's explicit field controls through the same production readers.
fn controlled_rules(retail: &RetailBattleRules, input: &Value) -> RuleSet {
    let mut ini = (*retail.processed_rules).clone();
    let mut art = (*retail.fixed_art).clone();
    let mut controls = format!(
        "[CoilBolt]\nIsLaser={}\nIsElectricBolt={}\nIsAlternateColor={}\n\
         [TESLA]\nTurretCount={}\n",
        input["is_laser"].as_bool().unwrap(),
        input["is_electric_bolt"].as_bool().unwrap(),
        input["alternate"].as_bool().unwrap(),
        int(&input["selector_turret_count"]),
    );
    if input["secondary_weapon_present"] == true {
        controls.push_str(&format!(
            "WeaponCount=2\nWeapon1=CoilBolt\nWeapon2=OPCoilBolt\n\
             [OPCoilBolt]\nIsAlternateColor={}\n",
            input["secondary_alternate"].as_bool().unwrap()
        ));
        let [f1, l1, h1] = xyz(&input["primary_flh"]);
        let [f2, l2, h2] = xyz(&input["secondary_flh"]);
        art.merge(&IniFile::from_str(&format!(
            "[NATSLA]\nWeapon1FLH={f1},{l1},{h1}\nWeapon2FLH={f2},{l2},{h2}\n"
        )));
    } else {
        controls.push_str("Secondary=none\n");
    }
    ini.merge(&IniFile::from_str(&controls));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
    rules
}

fn scene(rules: &RuleSet, input: &Value) -> (Simulation, u64, u64) {
    let mut sim = Simulation::new();
    for (index, name) in ["Russians", "Americans"].into_iter().enumerate() {
        let owner = sim.intern(name);
        sim.houses
            .register(HouseState::new(owner, index as u8, None, true, 0, 10));
    }
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        64,
    ));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let mut place = |kind, owner, at: &Value| {
        let [x, y, z] = xyz(at);
        let id = sim
            .spawn_object(kind, owner, (x / 256) as u16, (y / 256) as u16, 0, rules)
            .unwrap();
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.position.put_world_xy([x, y]);
        entity.position.set_exact_z_leptons_for_test(Some(z));
        id
    };
    let source = place("TESLA", "Russians", &input["location"]);
    let target = place("GAPOWR", "Americans", &input["target_building"]["location"]);
    sim.resolve_type_handles(rules);
    sim.session
        .set_binary_frame_for_test(int(&input["birth_frame"]) as u32);
    sim.power_states.map_mut_for_test().clear();
    if input["retained_target"].as_bool().unwrap() {
        assert!(super::install_entity_attack_target_for_test(
            &mut sim.substrate.entities,
            source,
            target,
        ));
    }
    sim.substrate
        .entities
        .get_mut(source)
        .unwrap()
        .set_gunner_selection_for_test(int(&input["current_weapon_number"]), 0);
    sim.lifecycle_outputs.clear_for_test();
    (sim, source, target)
}

fn assert_source(actual: ProjectileCoord, expected: ProjectileCoord, name: &str) {
    assert_eq!(actual, expected, "{name} native GetFLH source");
}

fn assert_birth(actual: ElectricBoltBirth, expected: &Value, frame: i32, name: &str) {
    assert_eq!(actual.frame, frame, "{name} birth frame");
    assert_source(actual.from, coord(&expected["source"]), name);
    assert_eq!(
        actual.to,
        coord(&expected["target"]),
        "{name} foundation target"
    );
    assert_eq!(
        actual.z_adjust,
        int(&expected["z_adjust"]),
        "{name} Z adjustment"
    );
    assert_eq!(
        actual.phase,
        int(&expected["phase"]),
        "{name} initial Main phase"
    );
    assert_eq!(
        actual.alternate_color,
        expected["alternate"] == true,
        "{name} color"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn direct_bolt_uses_explicit_weapon_source_and_existing_rng_constructor() {
    let Some(retail) = retail_battle_rules_for_map("XMP03T4.MAP") else {
        return;
    };
    let row = ordinary_birth();
    let mut input = row["input"].clone();
    // Direct native6FD460 does not apply FireAt's IsLaser suppression or
    // reselect a different weapon; the caller already admitted this effect.
    input["is_laser"] = Value::Bool(true);
    let rules = controlled_rules(&retail, &input);
    let (mut sim, source, target) = scene(&rules, &input);
    restore_rng(&mut sim, &row["rng_before"]);
    let spark = ordinary_spark();
    let initial_id = spark["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["pc"] == "0x62dc50")
        .unwrap()["native_id_before"]
        .as_u64()
        .unwrap() as u32;
    sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(initial_id));
    let expected = &row["bolts"][0];
    let from = coord(&expected["source"]);
    electric_bolt::create(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.main_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.effect_anims,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        sim.session.binary_frame(),
        &rules,
        source,
        crate::sim::projectile::ProjectileTarget::Entity(target),
        rules.weapon("CoilBolt").unwrap(),
        from,
        None,
    );
    let births: Vec<_> = sim
        .lifecycle_outputs
        .iter()
        .filter_map(|output| match output {
            LifecycleOutput::ElectricBoltCreated(birth) => Some(*birth),
            _ => None,
        })
        .collect();
    assert_eq!(births.len(), 1);
    assert_eq!(births[0].from, from);
    assert_birth(births[0], expected, int(&input["birth_frame"]), "direct");
    assert_rng(&sim, &row["rng_after"], "direct");
    let systems: Vec<_> = sim.particle_systems().iter().collect();
    assert_eq!(systems.len(), 1);
    assert_eq!(
        systems[0].1.native_unique_id(),
        int(&spark["birth"]["state"]["systems"][0]["native_id"])
    );
    assert_eq!(systems[0].1.coords().to_array(), xyz(&expected["target"]));
}

fn retail_with_bound_animation_assets() -> Option<(
    RetailBattleRules,
    crate::assets::asset_manager::AssetManager,
)> {
    let mut retail = retail_battle_rules_for_map("XMP03T4.MAP")?;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let mut roots = crate::rules::effect_asset_catalog::anim_class_roots(&retail.rules);
    roots.extend(retail.rules.art().building_anim_roots());
    roots.extend(
        retail
            .rules
            .general
            .damage_fire_types
            .iter()
            .map(|anim| anim.name.clone()),
    );
    retail
        .rules
        .bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    Some((retail, assets))
}

/// Building fatal UnInit -> Conceal5F4D30 -> Mark(REMOVE) releases its
/// occupied cells before the next Logic object can query navigation. This
/// regression checks the derived path view, not a new native damage golden.
#[test]
fn fatal_coil_bolt_releases_navigation_before_the_next_logic_reader() {
    let Some((retail, _assets)) = retail_with_bound_animation_assets() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, source, target) = scene(rules, &ordinary_birth()["input"]);
    // Match production loading: native death can create a crew type that was
    // not present among this small fixture's initial buildings.
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let (victim, victim_health) = sim.substrate.entities.get_mut_with_health(target).unwrap();
    victim_health.set_for_test(1);
    let anchor = (victim.position.rx(), victim.position.ry());
    assert!(sim.rebuild_dynamic_navigation(rules));
    let blocked_before = path_grid_snapshot(&sim.map.path_grid).unwrap();
    let cells: Vec<_> = crate::sim::production::building_base_foundation_cells(
        anchor.0,
        anchor.1,
        &rules.object("GAPOWR").unwrap().foundation,
    )
    .into_iter()
    .filter(|&(x, y)| !blocked_before.is_walkable(x, y))
    .collect();
    assert!(!cells.is_empty(), "the live GAPOWR blocks its foundation");
    sim.commit_fire_visit(
        super::world_fire::FireVisit::Building {
            id: source,
            shot: super::BuildingShot::Mission {
                weapon: 0,
                target: TargetKind::Entity(target),
            },
        },
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let bullet = *sim.projectiles.iter().next().unwrap().0;
    assert!(sim.object_ai_visit_one(bullet, Some(rules), &mut Default::default()));
    let (victim, victim_status) = sim.substrate.entities.get_with_status(target).unwrap();
    assert!(
        !victim_status.cell_marked(),
        "fatal receiver already unmarked"
    );
    assert!(
        !victim.seldom.in_logic_vector.is_member(),
        "fatal receiver already left Logic"
    );
    for &(x, y) in &cells {
        assert!(
            sim.path_grid().unwrap().is_walkable(x, y),
            "next same-frame path reader still sees destroyed GAPOWR at {x},{y}"
        );
        assert!(
            !blocked_before.is_walkable(x, y),
            "old borrowed view is immutable"
        );
    }
    for _ in 0..2 {
        sim.advance_app_frame(
            &[],
            rules,
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        for &(x, y) in &cells {
            assert!(sim.path_grid().unwrap().is_walkable(x, y));
        }
    }
}

// Ares simulates this Spark system itself (hooks 0x62DF05, 0x62FD60) and
// builds no ParticleClass children.
#[test]
fn delayed_building_fire_skips_spark_after_bullet_compaction_until_the_next_pass() {
    let Some((retail, assets)) = retail_with_bound_animation_assets() else {
        return;
    };
    let rules = &retail.rules;
    let schedule = native()["live_logic_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["input"]["name"] == "inviso_bullet_before_spark_occupied_gapowr")
        .unwrap();
    let impact_types = schedule["impact_type_inputs"].as_array().unwrap();
    for impact in impact_types {
        let name = impact["name"].as_str().unwrap();
        assert!(rules.art().scheduler_anim_types().contains(name));
        let shape = &impact["shape"];
        let loaded = assets
            .load_file_from_mix(shape["file"].as_str().unwrap())
            .expect("native impact SHP is available to the production binder");
        assert_eq!(loaded.bytes.len() as u64, shape["bytes"].as_u64().unwrap());
        assert_eq!(
            crate::util::sha256::sha256_hex(&loaded.bytes),
            shape["sha256"].as_str().unwrap()
        );
    }
    let row = ordinary_birth();
    let (mut sim, source, target) = scene(rules, &row["input"]);
    restore_rng(&mut sim, &row["rng_before"]);
    let now = sim.session.binary_frame() as i32;
    let (entity, mut hot) = sim
        .substrate
        .entities
        .hot_slot_mut_for_test(source)
        .unwrap();
    entity
        .building
        .pending_building_fire
        .set_for_test(Some(PendingBuildingFire::new(
            1,
            DelayedFire::Weapon(WeaponSlot::Primary),
        )));
    hot.rearm_timer_mut().set_for_test(CdTimer::started(100, 0));
    entity.mission_leaf.set_building_ready_latch(1);
    hot.mission_mut().apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Attack),
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: now as u32,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::from_raw(now, 100),
    });
    let frame = sim
        .advance_app_frame(
            &[],
            rules,
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let births: Vec<_> = frame
        .lifecycle_outputs
        .iter()
        .filter_map(|output| match output {
            LifecycleOutput::ElectricBoltCreated(birth) => Some(*birth),
            _ => None,
        })
        .collect();
    assert_eq!(births.len(), 1, "one actual delayed CoilBolt shot");
    // Full FireAt includes its preceding report/ROF consumers; their RNG is
    // outside the isolated Init seed boundary. The shared GetFLH is exact.
    assert_source(births[0].from, coord(&row["bolts"][0]["source"]), "delayed");
    assert_eq!(births[0].to, coord(&row["bolts"][0]["target"]));
    assert_eq!(births[0].z_adjust, int(&row["bolts"][0]["z_adjust"]));
    let spark_type = rules
        .ps_type_id_by_name(rules.combat_damage.default_spark_system.as_deref().unwrap())
        .unwrap();
    let systems: Vec<_> = sim
        .particle_systems()
        .iter()
        .filter(|(_, system)| system.type_id() == spark_type)
        .collect();
    assert_eq!(systems.len(), 1);
    let system = systems[0].1;
    let system_id = system.stable_id();
    // The native predecessor component supplies Bullet -> Spark construction,
    // then runs the original live loop. Bullet retirement compacts Spark into
    // the visited slot; the unadjusted cursor skips it on this firing pass.
    let firing_pass = &schedule["first_logic_visit"]["state"];
    let skipped = &firing_pass["systems"][0];
    assert_eq!(system.lifetime(), int(&skipped["lifetime"]));
    assert_eq!(
        system.spark_spawn_frames(),
        int(&skipped["spark_spawn_frames"])
    );
    assert_eq!(system.done_spawning(), skipped["time_to_die"] == true);
    assert_eq!(
        system.particles().len(),
        int(&skipped["particle_count"]) as usize
    );
    assert_eq!(skipped, &schedule["birth"]["state"]["systems"][0]);
    let spark_lights = |output: &crate::sim::world::SimFrameOutput| {
        output
            .combat_lights
            .iter()
            .filter_map(|request| match request {
                super::CombatLightRequest::Spark { coord, base_size } => {
                    Some(json!({"position": [coord.x, coord.y, coord.z], "size": base_size}))
                }
                super::CombatLightRequest::Impact { .. } => None,
                super::CombatLightRequest::ShieldHitFlash { .. } => None,
            })
            .collect::<Vec<_>>()
    };
    let native_lights = |state: &Value| {
        state["lights"]
            .as_array()
            .unwrap()
            .iter()
            .map(|light| json!({"position": light["position"], "size": light["size"]}))
            .collect::<Vec<_>>()
    };
    assert_eq!(spark_lights(&frame), native_lights(firing_pass));
    assert_eq!(firing_pass["bullet"]["logic"], false);
    assert!(
        sim.projectiles.is_empty(),
        "Inviso Bullet retired in its live slot"
    );
    assert!(
        sim.anims().any(|(_, anim)| {
            impact_types
                .iter()
                .any(|impact| impact["name"] == sim.resolve(anim.type_id()))
        }),
        "the same impact constructed a physically bound animation"
    );
    assert_eq!(json!(system.coords().to_array()), row["bolts"][0]["target"]);
    let order = sim.live_object_order_snapshot();
    assert!(
        order.iter().position(|&id| id == source).unwrap()
            < order
                .iter()
                .position(|&id| id == system.stable_id())
                .unwrap()
    );
    assert!(
        sim.substrate.entities.health(target).unwrap().current()
            < rules.object("GAPOWR").unwrap().strength
    );
    assert!(
        sim.substrate
            .entities
            .get(source)
            .unwrap()
            .building
            .pending_building_fire
            .pending()
            .is_none()
    );

    let firing_frame = sim.session.binary_frame();
    let identity_before_ai = native_identity_cursor(sim.native_unique_ids.as_ref()).unwrap();
    sim.clear_lifecycle_test_events_for_test();
    let next = sim
        .advance_app_frame(
            &[],
            rules,
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert!(
        !next
            .lifecycle_outputs
            .iter()
            .any(|output| { matches!(output, LifecycleOutput::ElectricBoltCreated(_)) })
    );
    let native_frame_step = int(&schedule["second_logic_visit"]["binary_frame"])
        - int(&schedule["first_logic_visit"]["binary_frame"]);
    assert_eq!(
        sim.session.binary_frame() - firing_frame,
        native_frame_step as u32
    );
    let first_ai = &schedule["second_logic_visit"]["state"];
    let retired = &first_ai["systems"][0];
    assert_eq!(retired["time_to_die"], true);
    assert_eq!(retired["particle_count"], 0);
    assert_eq!(retired["alive"], false);
    assert_eq!(retired["logic"], false);
    assert!(
        first_ai["pending_native_ids"]
            .as_array()
            .unwrap()
            .contains(&retired["native_id"])
    );
    assert!(
        schedule["after_second_pass_deferred_drain"]["state"]["pending_native_ids"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Original62C6E0's occupied-GAPOWR control deletes every first-AI
    // child on contact. The done, empty system then retires in62FD60;
    // its light was emitted earlier in62EC53 and survives that cleanup.
    assert_eq!(spark_lights(&next), native_lights(first_ai));
    assert!(
        !spark_lights(&next).is_empty(),
        "first actual Spark AI emitted its light"
    );
    assert!(
        native_identity_cursor(sim.native_unique_ids.as_ref()).unwrap() > identity_before_ai,
        "the first AI constructed children before collision cleanup"
    );
    assert!(sim.particle_systems().get(system_id).is_none());
    assert!(!sim.live_object_order_snapshot().contains(&system_id));
    let events = sim.lifecycle_test_events_for_test();
    let queued = events
        .iter()
        .position(|event| {
            matches!(
                event,
                crate::sim::world::LifecycleTestEvent::PendingDeleteQueued { stable_id }
                    if *stable_id == system_id
            )
        })
        .unwrap();
    let finalized = events
        .iter()
        .position(|event| {
            matches!(
                event,
                crate::sim::world::LifecycleTestEvent::FinalizedCommon { stable_id }
                    if *stable_id == system_id
            )
        })
        .unwrap();
    assert!(queued < finalized);
    assert!(events[queued + 1..finalized].iter().any(|event| matches!(
        event,
        crate::sim::world::LifecycleTestEvent::PendingDeleteDrainStarted
    )));
    // Full Building FireAt and this damage receiver consume additional RNG.
    // The native component supplies cell lists after an empty-receiver impact;
    // this comparison establishes cadence/cleanup, not whole-shot RNG or counts.
}

/// Real NATSLA_B lifetime can move the live-loop cursor past the newly born
/// Inviso Bullet. Original charge_logic_cases executes both sides of that
/// boundary; the production receiver additionally restores the Active slot
/// through Building451B40 and applies the actual GAPOWR damage/contact gates.
#[test]
fn natural_charge_expiry_preserves_native_bullet_and_spark_visit_order() {
    let Some((retail, _assets)) = retail_with_bound_animation_assets() else {
        return;
    };
    let rules = &retail.rules;
    let birth = ordinary_birth();
    for case in native()["charge_logic_cases"].as_array().unwrap() {
        let name = case["input"]["name"].as_str().unwrap();
        let (mut sim, source, target) = scene(rules, &birth["input"]);
        let start = int(&case["input"]["charge_birth_frame"]);
        sim.session.set_binary_frame_for_test(0);
        // The native component supplies an already operational Building.
        // Reach that state through the ordinary House/Building owners before
        // creating its charge, including the damaged-slot transition.
        sim.spawn_object("GAPOWR", "Russians", 32, 40, 0, rules)
            .unwrap();
        let damaged = case["input"]["damaged_charge"] == true;
        let (source_entity, mut source_hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(source)
            .unwrap();
        if damaged {
            // Supplied damaged receiver; the shared slot owner selects its ART.
            source_hot
                .health_mut()
                .set_for_test(rules.object("TESLA").unwrap().strength / 4);
        }
        source_hot
            .mission_mut()
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Sleep),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::from_raw(0, 1000),
            });
        source_entity.mission_leaf.set_building_ready_latch(1);
        for _ in 0..start {
            sim.advance_app_frame(
                &[],
                rules,
                67,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        }
        clear_building_anim_slot(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.fog,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            sim.map.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            source,
            3,
        );
        let charge = set_building_anim_slot(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            source,
            10,
            damaged,
            false,
            0,
            rules,
        )
        .expect("physical Tesla charge animation is bound");
        for visit in case["charge_warmup"].as_array().unwrap() {
            assert_eq!(
                sim.session.binary_frame(),
                int(&visit["frame"]) as u32,
                "{name}"
            );
            sim.advance_app_frame(
                &[],
                rules,
                67,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
            let actual = sim.anim(charge).unwrap_or_else(|| {
                panic!("{name} charge retired during warmup at {}", visit["frame"])
            });
            let expected = &visit["state"];
            assert_eq!(
                actual.runtime().current_frame,
                int(&expected["frame"]),
                "{name}"
            );
            assert_eq!(
                actual.runtime().first_ai_guard,
                expected["first_ai_guard"] == true,
                "{name}"
            );
            assert_eq!(
                actual.runtime().frame_timer.start_frame(),
                int(&expected["timer_start"]),
                "{name}"
            );
            assert_eq!(
                actual.runtime().frame_timer.duration(),
                int(&expected["timer_duration"]),
                "{name}"
            );
        }
        assert_eq!(
            sim.session.binary_frame(),
            int(&case["input"]["frame"]) as u32,
            "{name}"
        );
        let frame = sim.session.binary_frame() as i32;
        let (entity, rearm_timer) = sim
            .substrate
            .entities
            .get_mut_with_rearm_timer(source)
            .unwrap();
        entity
            .building
            .pending_building_fire
            .set_for_test(Some(PendingBuildingFire::new(
                1,
                DelayedFire::Weapon(WeaponSlot::Primary),
            )));
        rearm_timer.set_for_test(CdTimer::started(frame, 0));
        let health_before = sim.substrate.entities.health(target).unwrap().current();
        let mut previous_light_count = 0;
        for (visit_index, key) in ["first_logic_visit", "second_logic_visit"]
            .into_iter()
            .enumerate()
        {
            let frame = sim
                .advance_app_frame(
                    &[],
                    rules,
                    67,
                    TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            let expected = &case[key]["state"];
            let births = frame
                .lifecycle_outputs
                .iter()
                .filter(|output| matches!(output, LifecycleOutput::ElectricBoltCreated(_)))
                .count();
            assert_eq!(
                births,
                usize::from(visit_index == 0),
                "{name} one delayed shot"
            );
            let bullet_alive = expected["bullet"]["logic"] == true;
            assert_eq!(
                !sim.projectiles.is_empty(),
                bullet_alive,
                "{name} {key} Bullet visit"
            );
            assert_eq!(
                sim.substrate.entities.health(target).unwrap().current() == health_before,
                bullet_alive,
                "{name} {key} damage follows the actual Bullet visit"
            );
            let light_count = expected["lights"].as_array().unwrap().len();
            let lights: Vec<_> = frame
                .combat_lights
                .iter()
                .filter_map(|request| match request {
                    super::CombatLightRequest::Spark { coord, base_size } => Some(json!({
                        "position": [coord.x, coord.y, coord.z], "size": base_size,
                    })),
                    super::CombatLightRequest::Impact { .. } => None,
                    super::CombatLightRequest::ShieldHitFlash { .. } => None,
                })
                .collect();
            let native_lights: Vec<_> = expected["lights"].as_array().unwrap()
                [previous_light_count..]
                .iter()
                .map(|light| json!({"position": light["position"], "size": light["size"]}))
                .collect();
            assert_eq!(
                lights, native_lights,
                "{name} {key} first Spark AI creates its light"
            );
            previous_light_count = light_count;
            assert_eq!(
                sim.anim(charge).is_some(),
                expected["charge_anim"]["logic"] == true,
                "{name} {key} charge remains until native expiry"
            );
        }
        if case["second_logic_visit"]["state"]["charge_anim"]["logic"] == true {
            assert!(
                sim.substrate
                    .entities
                    .get(source)
                    .unwrap()
                    .building_art
                    .anim_slots()[3]
                    .is_none(),
                "{name} a live SpecialAnim has not restored Active"
            );
            continue;
        }
        // Existing building_slot_replacement.expiry's delayed_fire_normal
        // executes this separate native listener, absent in charge_logic_cases.
        let idle = sim
            .substrate
            .entities
            .get(source)
            .unwrap()
            .building_art
            .anim_slots()[3]
            .expect("normal delayed-fire completion restores the Active slot");
        assert_eq!(
            sim.resolve(sim.anim(idle).unwrap().type_id()),
            "NATSLA_A",
            "{name}"
        );
    }
}

/// SpawnElectricBoltEffect (`0x006FD5E2..0x006FD606`) names a live Unit
/// firer as its bolt's owner with the selected weapon index, and the tactical
/// pass's owner read (`0x004C2830`) answers the same FLH the bolt started at
/// until the Unit moves, then its new one; a gone Unit answers nothing.
#[test]
fn a_tesla_tank_bolt_names_its_firer_and_follows_its_flh() {
    let Some(retail) = retail_battle_rules_for_map("Hills.mmx") else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6FD570);
    let tank = sim
        .spawn_object("TTNK", "Russians", 10, 10, 0, &rules)
        .expect("TTNK spawns");
    let target = sim
        .spawn_object("MTNK", "Americans", 13, 10, 0, &rules)
        .expect("MTNK spawns");
    electric_bolt::fired(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.main_rng,
        &mut sim.native_unique_ids,
        &sim.house_alliances,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.effect_anims,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        sim.map.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        sim.session.binary_frame(),
        &rules,
        tank,
        TargetKind::Entity(target),
        rules.weapon("TankBolt").unwrap(),
    );
    let birth = sim
        .lifecycle_outputs
        .iter()
        .find_map(|output| match output {
            LifecycleOutput::ElectricBoltCreated(birth) => Some(*birth),
            _ => None,
        })
        .expect("TankBolt builds a bolt");
    let owner = birth.owner.expect("the Unit owns its bolt");
    assert_eq!(
        owner,
        electric_bolt::ElectricBoltOwner {
            unit: tank,
            weapon_index: 0,
            burst_index: 0,
        }
    );
    assert_eq!(
        electric_bolt::owner_source(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &rules,
            owner
        ),
        Some(birth.from)
    );

    let entity = sim.substrate.entities.get_mut(tank).unwrap();
    entity.position.set_rx_for_test(11);
    let moved = electric_bolt::owner_source(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        owner,
    )
    .expect("tank present");
    assert_eq!(moved.x, birth.from.x + 256, "the source follows the tank");

    sim.uninit_with_rules(tank, &rules);
    sim.substrate.entities.remove(tank);
    assert_eq!(
        electric_bolt::owner_source(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &rules,
            owner
        ),
        None
    );
}

/// A presentation spark changes nothing the simulation hashes and takes no
/// Scenario draw: a world that made one ends each frame as its twin that
/// did not, while the system's own stream bursts its sparks.
#[test]
fn a_presentation_spark_changes_no_state_hash_and_takes_no_scenario_draw() {
    let Some(retail) = retail_battle_rules_for_map("Hills.mmx") else {
        return;
    };
    let rules = retail.rules;
    let world = || {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5EED);
        // A spark's collision reads the overlay grid every map has
        // (`SparkCollisionWorld`); without one it retires on its first visit.
        sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
        present_effect_anims(&mut sim.effect_anims);
        sim.spawn_object("MTNK", "Americans", 13, 10, 0, &rules)
            .unwrap();
        sim
    };
    let (mut sparked, mut plain) = (world(), world());
    spawn_effect_particle_system(
        &mut sparked.substrate,
        &sparked.interner,
        &mut sparked.terrain_objects,
        &mut sparked.native_unique_ids,
        &mut sparked.lifecycle_test_events,
        &mut sparked.projectiles,
        &mut sparked.waves,
        &sparked.effect_anims,
        sparked.map.resolved_terrain.as_ref(),
        &sparked.map.shared_cell_dummy,
        sparked.map.smudge_grid.as_ref(),
        &mut sparked.alpha_shapes,
        rules.ps_type_id_by_name("SparkSys").unwrap(),
        glam::IVec3::new(13 * 256 + 128, 10 * 256 + 128, 0),
        None,
        None,
        glam::IVec3::ZERO,
        None,
        &rules,
    );
    let mut sparks = 0usize;
    for _ in 0..3 {
        assert_eq!(sparked.state_hash(), plain.state_hash());
        assert_eq!(
            rng_views(
                &sparked.scenario_rng,
                &sparked.main_rng,
                &sparked.mapgen_rng
            )
            .scenario,
            rng_views(&plain.scenario_rng, &plain.main_rng, &plain.mapgen_rng).scenario
        );
        for sim in [&mut sparked, &mut plain] {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
        }
        sparks = sparks.max(
            sparked
                .particle_systems()
                .presented_systems()
                .map(|(_, system)| system.particles().len())
                .sum(),
        );
    }
    assert_eq!(sparked.state_hash(), plain.state_hash());
    assert!(sparks > 0, "the presentation system ran");
}

/// Ares TechnoClass_FireEBolt (Ares.dll 10056350) and EBolt_Fire_Particles
/// (100562C0): a 6FD460 bolt carries its weapon's Bolt.Color1..3 and spawns
/// Bolt.ParticleSystem instead of DefaultSparkSystem; `none` spawns nothing.
#[test]
fn ares_bolt_keys_choose_colors_and_spark_system() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n0=ZAPPER\n1=MARK\n[ZAPPER]\nPrimary=ZAP\nSecondary=OFF\n[MARK]\n\
         [CombatDamage]\nDefaultSparkSystem=SPARKSYS\n\
         [ParticleSystems]\n0=SPARKSYS\n1=BOLTSYS\n[SPARKSYS]\n[BOLTSYS]\n\
         [ZAP]\nIsElectricBolt=yes\nBolt.Color2=1,2,3\nBolt.ParticleSystem=BOLTSYS\n\
         [OFF]\nIsElectricBolt=yes\nBolt.ParticleSystem=none\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 11);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let source = sim
        .spawn_object("ZAPPER", "Americans", 16, 16, 64, &rules)
        .unwrap();
    let target = sim
        .spawn_object("MARK", "Russians", 18, 16, 0, &rules)
        .unwrap();
    let mut fire = |weapon: &str| {
        sim.lifecycle_outputs.clear_for_test();
        let before = sim.particle_systems().len();
        electric_bolt::create(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.main_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_outputs,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.effect_anims,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.map.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            sim.session.binary_frame(),
            &rules,
            source,
            crate::sim::projectile::ProjectileTarget::Entity(target),
            rules.weapon(weapon).unwrap(),
            ProjectileCoord::new(4096, 4096, 0),
            None,
        );
        let [LifecycleOutput::ElectricBoltCreated(birth)] = sim.lifecycle_outputs.as_slice() else {
            panic!("one bolt");
        };
        let colors = birth.colors;
        let spawned: Vec<_> = sim
            .particle_systems()
            .iter()
            .skip(before)
            .map(|(_, system)| system.type_id())
            .collect();
        (colors, spawned)
    };
    assert_eq!(
        fire("ZAP"),
        (
            [None, Some([1, 2, 3]), None],
            vec![rules.ps_type_id_by_name("BOLTSYS").unwrap()]
        )
    );
    assert_eq!(fire("OFF"), ([None; 3], Vec::new()));
}

fn fire_bolt_and_take_birth(
    sim: &mut Simulation,
    rules: &RuleSet,
    source: u64,
    target: u64,
    weapon: &str,
) -> ElectricBoltBirth {
    sim.lifecycle_outputs.clear_for_test();
    electric_bolt::fired(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.main_rng,
        &mut sim.native_unique_ids,
        &sim.house_alliances,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.effect_anims,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        sim.map.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        sim.session.binary_frame(),
        rules,
        source,
        TargetKind::Entity(target),
        rules.weapon(weapon).unwrap(),
    );
    sim.lifecycle_outputs
        .iter()
        .find_map(|output| match output {
            LifecycleOutput::ElectricBoltCreated(birth) => Some(*birth),
            _ => None,
        })
        .expect("the firing weapon creates an electric bolt")
}

fn phobos_patch_retail(patch: &str) -> Option<crate::rules::retail_ini_fixture::RetailBattleRules> {
    crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&IniFile::from_str(patch))
}

/// Phobos `Ext/WeaponType/Body.cpp:90-102,131-132` and
/// `Ext/Rules/Body.cpp:281-282` through production: the weapon's Disable,
/// Arcs, Duration and FollowFLH plus `[AudioVisual]` EBoltZAdjust reach the
/// created bolt; FollowFLH=no leaves a Unit's bolt unowned, while stock keeps
/// the default lifetime, arcs and the single-bolt `+0x6DC` slot.
#[test]
fn phobos_bolt_visual_keys_reach_the_creation_birth() {
    let Some(retail) = phobos_patch_retail(
        "[General]\nPhobos=yes\n\
         [AudioVisual]\nEBoltZAdjust=7\nEBoltZAdjust.ClampInitialDepthForBuilding=no\n\
         [TankBolt]\nBolt.Disable1=yes\nBolt.Arcs=2\nBolt.Duration=5\nBolt.FollowFLH=no\n",
    ) else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xE1301);
    let tank = sim
        .spawn_object("TTNK", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Americans", 13, 10, 0, &rules)
        .unwrap();
    let birth = fire_bolt_and_take_birth(&mut sim, &rules, tank, target, "TankBolt");
    assert_eq!(birth.disable, [true, false, false]);
    assert_eq!(birth.arcs, 2);
    assert_eq!(birth.lifetime, 16, "1 << (clamp(Duration=5, 1, 31) - 1)");
    assert_eq!(
        birth.z_adjust, 7,
        "Unit initial depth 0 + global EBoltZAdjust"
    );
    assert!(
        !birth.one_owner_per_techno,
        "Phobos tracks a TechnoExt list"
    );
    assert_eq!(
        birth.owner, None,
        "Bolt.FollowFLH=no leaves the bolt static"
    );

    let Some(stock) = phobos_patch_retail("[General]\nPhobos=no\n") else {
        return;
    };
    let stock_rules = stock.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&stock_rules, 0xE1302);
    let tank = sim
        .spawn_object("TTNK", "Russians", 10, 10, 0, &stock_rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Americans", 13, 10, 0, &stock_rules)
        .unwrap();
    let birth = fire_bolt_and_take_birth(&mut sim, &stock_rules, tank, target, "TankBolt");
    assert_eq!(birth.disable, [false; 3]);
    assert_eq!(birth.arcs, 8);
    assert_eq!(birth.lifetime, 0x10000);
    assert!(birth.one_owner_per_techno);
    assert!(birth.owner.is_some(), "stock always links a live Unit");
}

/// Phobos `_SetOwner` (`Ext/EBolt/Hooks.cpp:106-145`): `Bolt.FollowFLH`
/// defaults to true only for Unit (vehicles) and can enable a Building;
/// stock only ever links a live Unit.
#[test]
fn phobos_follow_flh_defaults_to_units_and_can_enable_buildings() {
    let birth_for = |patch: &str| -> Option<(ElectricBoltBirth, bool)> {
        let retail = phobos_patch_retail(patch)?;
        let rules = retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xE1303);
        let coil = sim
            .spawn_object("TESLA", "Russians", 10, 10, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("MTNK", "Americans", 13, 10, 0, &rules)
            .unwrap();
        let birth = fire_bolt_and_take_birth(&mut sim, &rules, coil, target, "CoilBolt");
        let follows = birth.owner.is_some_and(|owner| {
            assert_eq!(owner.unit, coil);
            assert_eq!(owner.weapon_index, 0);
            electric_bolt::owner_source(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &rules,
                owner,
            ) == Some(birth.from)
        });
        Some((birth, follows))
    };
    let Some((default_building, _)) = birth_for("[General]\nPhobos=yes\n") else {
        return;
    };
    assert_eq!(
        default_building.owner, None,
        "a Building defaults to FollowFLH=false"
    );
    let Some((enabled_building, follows)) =
        birth_for("[General]\nPhobos=yes\n[CoilBolt]\nBolt.FollowFLH=yes\n")
    else {
        return;
    };
    assert!(
        enabled_building.owner.is_some(),
        "Bolt.FollowFLH=yes enables a Building"
    );
    assert!(follows, "the Building's bolt reads its owner's FLH");
    let Some((stock_building, _)) =
        birth_for("[General]\nPhobos=no\n[CoilBolt]\nBolt.FollowFLH=yes\n")
    else {
        return;
    };
    assert_eq!(
        stock_building.owner, None,
        "stock links only a Unit, never a Building"
    );
}

fn take_effect_birth(
    sim: &mut Simulation,
    rules: &RuleSet,
    weapon: &str,
    owner_is_building: bool,
) -> ElectricBoltBirth {
    sim.lifecycle_outputs.clear_for_test();
    electric_bolt::create_effect(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.main_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.effect_anims,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        sim.session.binary_frame(),
        rules,
        ProjectileCoord::new(1280, 1280, 0),
        ProjectileCoord::new(1536, 1280, 0),
        rules.weapon(weapon).unwrap(),
        None,
        owner_is_building,
    );
    sim.lifecycle_outputs
        .iter()
        .find_map(|output| match output {
            LifecycleOutput::ElectricBoltCreated(birth) => Some(*birth),
            _ => None,
        })
        .expect("create_effect emits a bolt")
}

/// Phobos `Ext/EBolt/Hooks.cpp:189-218` and `Ext/Bullet/Body.cpp:257-280`:
/// a Building's positive initial depth is clamped only while the clamp switch
/// holds, EBoltZAdjust is added afterwards (weapon overrides `[AudioVisual]`),
/// and a simulated airburst bolt clamps its own positive EBoltZAdjust.
#[test]
fn phobos_ebolt_z_adjust_clamps_building_depth_and_airburst_bolts() {
    let patch = "[General]\nPhobos=yes\n\
        [AudioVisual]\nEBoltZAdjust=5\nEBoltZAdjust.ClampInitialDepthForBuilding=yes\n\
        [CoilBolt]\nEBoltZAdjust=3\n\
        [TankBolt]\nBolt.Disable2=yes\nBolt.Arcs=1\nBolt.Duration=3\n";
    let Some(retail) = phobos_patch_retail(patch) else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xE1304);
    let coil = sim
        .spawn_object("TESLA", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let loc = crate::sim::movement::ground_pose::object_location(
        sim.substrate.entities.get(coil).unwrap(),
        false,
        sim.map.resolved_terrain.as_ref(),
    );
    let base = crate::sim::movement::ground_pose::building_render_order_parts(loc, false, false).0;
    let from = ProjectileCoord::new(loc.x, loc.y.wrapping_add(1024), loc.z);
    let project_y = |x, y, z| crate::util::lepton::absolute_leptons_to_screen(x, y, z).1 as i32;
    let delta = project_y(from.x, from.y, from.z).wrapping_sub(project_y(base.x, base.y, base.z));
    assert!(
        delta > 0,
        "the chosen muzzle must project below the building"
    );

    let create_building_bolt =
        |sim: &mut Simulation, rules: &RuleSet, coil: u64, from: ProjectileCoord| {
            sim.lifecycle_outputs.clear_for_test();
            electric_bolt::create(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                &mut sim.main_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.effect_anims,
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                sim.map.smudge_grid.as_ref(),
                &mut sim.alpha_shapes,
                sim.session.binary_frame(),
                rules,
                coil,
                crate::sim::projectile::ProjectileTarget::Cell { rx: 15, ry: 15 },
                rules.weapon("CoilBolt").unwrap(),
                from,
                None,
            );
            sim.lifecycle_outputs
                .iter()
                .find_map(|output| match output {
                    LifecycleOutput::ElectricBoltCreated(birth) => Some(*birth),
                    _ => None,
                })
                .expect("create emits a bolt")
        };

    // Clamp on: positive initial depth becomes 0, then weapon EBoltZAdjust=3.
    let clamped = create_building_bolt(&mut sim, &rules, coil, from);
    assert_eq!(clamped.z_adjust, 3);

    // Simulated airburst bolt: Building owner clamps its positive EBoltZAdjust
    // (weapon 3 or global 5) to 0, while a non-Building owner keeps it.
    assert_eq!(
        take_effect_birth(&mut sim, &rules, "CoilBolt", true).z_adjust,
        0
    );
    assert_eq!(
        take_effect_birth(&mut sim, &rules, "CoilBolt", false).z_adjust,
        3
    );
    let child = take_effect_birth(&mut sim, &rules, "TankBolt", false);
    assert_eq!(
        child.z_adjust, 5,
        "no weapon override uses global EBoltZAdjust"
    );
    assert_eq!(child.disable, [false, true, false]);
    assert_eq!(child.arcs, 1);
    assert_eq!(child.lifetime, 4, "1 << (clamp(Duration=3, 1, 31) - 1)");

    // Clamp off: the positive initial depth survives and global 5 is added.
    let Some(unclamped_retail) = phobos_patch_retail(
        "[General]\nPhobos=yes\n\
         [AudioVisual]\nEBoltZAdjust=5\nEBoltZAdjust.ClampInitialDepthForBuilding=no\n\
         [TankBolt]\nEBoltZAdjust=-2\n",
    ) else {
        return;
    };
    let unclamped_rules = unclamped_retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&unclamped_rules, 0xE1305);
    let coil = sim
        .spawn_object("TESLA", "Russians", 10, 10, 0, &unclamped_rules)
        .unwrap();
    let loc = crate::sim::movement::ground_pose::object_location(
        sim.substrate.entities.get(coil).unwrap(),
        false,
        sim.map.resolved_terrain.as_ref(),
    );
    let base = crate::sim::movement::ground_pose::building_render_order_parts(loc, false, false).0;
    let from = ProjectileCoord::new(loc.x, loc.y.wrapping_add(1024), loc.z);
    let delta = project_y(from.x, from.y, from.z).wrapping_sub(project_y(base.x, base.y, base.z));
    assert!(delta > 0);
    let unclamped = create_building_bolt(&mut sim, &unclamped_rules, coil, from);
    assert_eq!(unclamped.z_adjust, delta + 5);
    assert_eq!(
        take_effect_birth(&mut sim, &unclamped_rules, "CoilBolt", true).z_adjust,
        5
    );
    // A negative EBoltZAdjust is never clamped, even for a Building owner.
    assert_eq!(
        take_effect_birth(&mut sim, &unclamped_rules, "TankBolt", true).z_adjust,
        -2
    );
}
