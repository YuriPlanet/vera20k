use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionCom, MissionDispatchTimer, MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::FrameChannel;
use crate::sim::world::LogicVector;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_frame_upkeep::prepare_unit_voice_visits;
use crate::sim::world::sim_frame_upkeep::record_unit_voice_visit;
use crate::sim::world::sim_navigation_rebuild::rebuild_logic_membership;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_object_admission::set_logic_order_for_test;

/// Build a test entity of a specific category (`test_default` makes a Unit).
fn entity_of(id: u64, category: EntityCategory) -> GameEntity {
    let mut e = GameEntity::test_default(id, "TEST", "Americans", 5, 5);
    e.set_category_for_test(category);
    e.mission_leaf = crate::sim::mission::leaf::MissionLeafState::for_entity_category(category);
    e
}

fn register_entity(
    entities: &mut EntityStore,
    interner: &mut StringInterner,
    mut entity: GameEntity,
) {
    entity.set_owner_for_test(interner.intern("Americans"));
    entity.set_type_ref_for_test(interner.intern("TEST"));
    entities.insert(entity);
}

/// A ground-level, north-facing rookie voxel object (vision 5) at frame
/// zero, with `owner` and `type_id` interned through `sim`.
fn interned_entity(
    interner: &mut StringInterner,
    id: u64,
    owner: &str,
    type_id: &str,
    category: EntityCategory,
    (rx, ry): (u16, u16),
    health: i32,
) -> GameEntity {
    let owner = interner.intern(owner);
    let type_ref = interner.intern(type_id);
    GameEntity::new_at_frame_zero_for_test(
        id,
        rx,
        ry,
        0,
        0,
        owner,
        crate::sim::combat::Health::new(health),
        type_ref,
        category,
        0,
        5,
        true,
    )
}

#[test]
fn rocking_tipover_uses_real_c4_receiver_before_the_alive_guard() {
    let Some(mut rules) = crate::rules::retail_ini_fixture::retail_battle_rules().map(|r| r.rules)
    else {
        return;
    };
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let victim = sim
        .spawn_object("MTNK", "Americans", 5, 5, 0, &rules)
        .unwrap();
    // Explicit retained-state component input from original70B570;
    // this does not claim a stock Drone impulse reaches the tipover gate.
    let controls: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/unit_rocking_update.json",
    ))
    .unwrap();
    let row = controls
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["output"]["damage_called"] == true
                && row["input"]["direct_rocker_link"] == false
                && row["input"]["crash"] == 0
                && row["input"]["sinking"] == 0
        })
        .unwrap();
    let word = |key: &str| u32::from_str_radix(row["input"][key].as_str().unwrap(), 16).unwrap();
    let prior = serde_json::from_value(serde_json::json!({
        "angle_sideways": word("side_angle_bits"),
        "angle_forwards": word("forward_angle_bits"),
        "vel_sideways": word("side_velocity_bits"),
        "vel_forwards": word("forward_velocity_bits"),
    }))
    .unwrap();
    sim.substrate.entities.get_mut(victim).unwrap().rocking = Some(prior);
    sim.object_ai_visit_one(victim, Some(&rules), &mut ObjectAiCtx::default());
    assert!(
        sim.substrate.entities.get(victim).is_none_or(|entity| {
            !entity.lifecycle.object_alive() || entity.health.current() <= 0
        }),
        "Rocking's C4 request must reach the real fatal receiver, not a no-op hook"
    );
}

fn unit_voice_facts(sounds: &FrameChannel<crate::sim::world::SimSoundEvent>) -> Vec<(u64, bool)> {
    sounds
        .iter()
        .filter_map(|event| match event {
            super::super::SimSoundEvent::UnitVoiceVisit { owner } => Some((*owner, false)),
            super::super::SimSoundEvent::UnitVoiceDestroyed { owner } => Some((*owner, true)),
            _ => None,
        })
        .collect()
}

#[test]
fn unit_voice_interest_is_not_snapshot_or_hash_state_and_expires_after_a_frame() {
    let mut sim = Simulation::new();
    let baseline = GameSnapshot::save(&sim, 0, 0, "voice_interest", 0);
    let hash = sim.state_hash();
    prepare_unit_voice_visits(&mut sim.unit_voice_visit_interest, [3, 9].into());
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(
        GameSnapshot::save(&sim, 0, 0, "voice_interest", 0),
        baseline
    );
    let mut restored = GameSnapshot::load(&baseline).expect("snapshot").sim;
    record_unit_voice_visit(
        &restored.unit_voice_visit_interest,
        &mut restored.sound_events,
        3,
    );
    assert!(unit_voice_facts(&restored.sound_events).is_empty());

    sim.advance_app_frame(
        &[],
        crate::rules::ruleset::RuleSet::empty_for_test(),
        67,
        super::super::TickLane::Ordinary,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .expect("empty authoritative frame");
    record_unit_voice_visit(&sim.unit_voice_visit_interest, &mut sim.sound_events, 3);
    assert!(
        unit_voice_facts(&sim.sound_events).is_empty(),
        "no stale interest after a frame"
    );
}

fn mission_test_fixture(mission: &MissionCom) -> MissionTestFixture {
    MissionTestFixture {
        current: mission.current(),
        suspended: mission.suspended(),
        queued: mission.queued(),
        movement_bypass_latch: mission.movement_bypass_latch(),
        handler_state: mission.handler_state(),
        mission_start_frame: mission.mission_start_frame(),
        ai_counter: mission.ai_counter(),
        dispatch_timer: mission.dispatch_timer(),
    }
}

fn update_mission_test_fixture(
    mission: &mut MissionCom,
    update: impl FnOnce(&mut MissionTestFixture),
) {
    let mut fixture = mission_test_fixture(mission);
    update(&mut fixture);
    mission.apply_test_fixture(fixture);
}

/// Commit `current` with its dispatch timer due from `frame`.
fn commit_due_mission(mission: &mut MissionCom, current: MissionType, frame: u32) {
    update_mission_test_fixture(mission, |fixture| {
        fixture.current = MissionId::from_known(current);
        fixture.dispatch_timer = MissionDispatchTimer::at_frame(frame);
    });
}

// ===== Foot mission handlers through the object-AI host =====

fn move_cadence_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str("[General]\n\n[Move]\nRate=.016\n"))
        .expect("move cadence rules parse")
}

/// Infantry51CC97/51CCA9 calls GetMissionControl5B3A00, which indexes
/// committed Mission+AC; effective mission only admits that lookup.
/// Neither frozen key is present in stock `[Attack]`.
#[test]
fn enter_idle_mode_selector_honours_frozen_control_entries() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\n\n[Attack]\nRate=.016\n\n[Hunt]\nRate=.016\nParalyzed=yes\n\n[Sticky]\nRate=.016\nZombie=yes\n",
    ))
    .expect("frozen control rules parse");
    let base = MissionHandlerInput {
        category: EntityCategory::Infantry,
        mission: Some(MissionType::Attack),
        refinery_dock_miner: false,
        moving_or_queued: false,
        has_attack_target: false,
        has_destination: false,
        effective_mission: Some(MissionType::Attack),
        infantry_deployed_do_type: false,
        infantry_deploy_fire_stance: false,
    };

    for frozen in [MissionType::Hunt, MissionType::Sticky] {
        assert_eq!(
            foot_enter_idle_mode_queue(
                &rules,
                MissionHandlerInput {
                    mission: Some(frozen),
                    effective_mission: Some(frozen),
                    ..base
                }
            ),
            None,
            "committed {frozen:?} carries a frozen control entry"
        );
        assert_eq!(
            foot_enter_idle_mode_queue(
                &rules,
                MissionHandlerInput {
                    effective_mission: Some(frozen),
                    ..base
                }
            ),
            Some(MissionType::Guard),
            "effective {frozen:?} does not replace committed Attack's control entry"
        );
    }
    assert_eq!(
        foot_enter_idle_mode_queue(&rules, base),
        Some(MissionType::Guard),
        "stock [Attack] carries neither key"
    );
}

// ===== The base (un-overridden) mission handler =====

/// A vehicle that finishes a move order drops its shoot-at target and
/// queues Guard — the arrival hook's ordinary-vehicle arm. Without this the
/// unit stays on Move for the rest of the match.
#[test]
fn move_arrival_drops_the_vehicle_target_and_queues_guard() {
    let mut sim = Simulation::with_seed(0x7389);
    let rules = move_cadence_rules();
    let mut unit = entity_of(1, EntityCategory::Unit);
    unit.attack_target.set_for_test(Some(TargetKind::Entity(2)));
    unit.passive_scan
        .set_passively_acquired_target_for_test(true);
    unit.seldom.weapon_burst.complete_shot(2);
    commit_due_mission(&mut unit.mission, MissionType::Move, 0);
    register_entity(&mut sim.substrate.entities, &mut sim.interner, unit);
    let before_rng = sim.scenario_rng.logical_state();

    sim.object_ai_visit_one(1, Some(&rules), &mut ObjectAiCtx::default());

    let entity = sim.substrate.entities.get(1).expect("fixture entity");
    assert_eq!(
        entity.mission.queued(),
        MissionId::from_known(MissionType::Guard)
    );
    assert!(
        entity.attack_target.target().is_none(),
        "Assign_Target(NULL) on arrival"
    );
    assert!(!entity.passive_scan.acquired());
    // Ares TechnoClass_SetTarget_Burst (1005D320, hook 0x6FCF53) keeps
    // the burst word through Assign_Target(NULL).
    assert_eq!(entity.seldom.weapon_burst.index(), i32::from(rules.ares()));
    assert_eq!(
        entity.mission.dispatch_timer(),
        MissionDispatchTimer::from_raw(0, 1),
        "the arrival branch still returns one frame"
    );
    // The arrival branch draws nothing: the jitter belongs to the still-
    // moving branch only.
    assert_eq!(sim.scenario_rng.logical_state(), before_rng);
}

// ===== Host promotion (Ready→Commence at the per-object AI position) =====

/// Minimal rules for host-promotion tests: one vehicle type "TEST" plus a
/// weapons-factory building type "FACT".
fn promotion_rules() -> RuleSet {
    let text = "[General]\n\
BuildSpeed=0.75\nMultipleFactory=0.7\nLowPowerPenaltyModifier=1.25\n\
MinLowPowerProductionSpeed=0.4\nMaxLowPowerProductionSpeed=0.85\n\n\
[InfantryTypes]\n[VehicleTypes]\n1=TEST\n[AircraftTypes]\n[BuildingTypes]\n1=FACT\n\n\
[TEST]\n\n[FACT]\nWeaponsFactory=yes\n";
    RuleSet::from_ini(&IniFile::from_str(text)).expect("promotion test rules parse")
}

/// Queue `mission` on `id` through the mission owner at frame 0.
fn queue_mission(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
) {
    mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        0,
        0,
        &crate::sim::mission::authority::LiveReadyInputProvider {
            rules: crate::rules::ruleset::RuleSet::empty_for_test(),
        },
    )
    .unwrap();
}

/// A `TEST` object of `category` at (5, 5), interned through the SIM's
/// interner (survives verb + promotion paths that resolve the type name).
fn insert_interned(
    entities: &mut EntityStore,
    interner: &mut StringInterner,
    id: u64,
    category: EntityCategory,
) {
    let e = interned_entity(interner, id, "Americans", "TEST", category, (5, 5), 100);
    entities.insert(e);
}

/// An interned Infantry carrying a Walk locomotor, so the readiness producer
/// has a real family to map and the moving gate is live.
fn insert_interned_walker(
    logic: &mut LogicVector,
    entities: &mut EntityStore,
    interner: &mut StringInterner,
    id: u64,
    rx: u16,
    ry: u16,
) {
    let mut e = interned_entity(
        interner,
        id,
        "Americans",
        "TEST",
        EntityCategory::Infantry,
        (rx, ry),
        100,
    );
    e.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Walk,
        ),
    );
    e.mission_leaf = crate::sim::mission::leaf::MissionLeafState::infantry_raw_for_test(0, -1);
    entities.insert(e);
    register_in_logic(logic, entities, id);
}

/// The post-movement checkpoint walks the logic scheduler, not the entity
/// store, so a fixture entity has to be a scheduler member or the walk skips
/// it and every assertion passes vacuously.
fn register_in_logic(logic: &mut LogicVector, entities: &mut EntityStore, id: u64) {
    logic.try_push(id, ObjectKind::Entity).expect("logic slot");
    entities
        .get_mut(id)
        .expect("fixture entity")
        .seldom
        .in_logic_vector
        .set_for_test(true);
}

#[test]
fn host_promotes_before_the_shared_native_mission_counter() {
    // Original Unit736473 Commence -> Foot/Techno ->6FA64E increments C4.
    // The executed MTNK first visit is pinned in this native projection;
    // Infantry51BC51 has the same instruction-established call ordering.
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/anytown_damage/mission_test_vectors.json",
    ))
    .unwrap();
    for category in [EntityCategory::Unit, EntityCategory::Infantry] {
        let rules = promotion_rules();
        let mut sim = Simulation::new();
        if category == EntityCategory::Unit {
            insert_interned(
                &mut sim.substrate.entities,
                &mut sim.interner,
                1,
                EntityCategory::Unit,
            );
        } else {
            insert_interned_walker(
                &mut sim.substrate.logic,
                &mut sim.substrate.entities,
                &mut sim.interner,
                1,
                5,
                5,
            );
        }
        queue_mission(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            MissionType::Move,
        );
        let e = sim.substrate.entities.get(1).unwrap();
        assert_eq!(e.mission.current(), MissionId::NONE);
        assert_eq!(e.mission.queued().known(), Some(MissionType::Move));

        sim.session.set_binary_frame_for_test(7);
        sim.object_ai_visit_one(1, Some(&rules), &mut ObjectAiCtx::default());

        let e = sim.substrate.entities.get(1).unwrap();
        assert_eq!(e.mission.current().known(), Some(MissionType::Move));
        // The Move handler may queue Guard after the prefix when no
        // destination exists; promotion and the counter are already final.
        assert_eq!(e.mission.mission_start_frame(), 7);
        assert_eq!(
            i64::from(e.mission.ai_counter()),
            native["seed0"]["first_tick"]["mission_visit_count"]
                .as_i64()
                .unwrap(),
            "{category:?} Commence must precede the Techno counter"
        );
    }
}

// ===== In-loop dispatch authority =====

/// A scoped moving-unit fixture interned through the simulation's interner,
/// so it survives a real `advance_tick` (test_intern ids don't exist in
/// `sim.interner`, and tick-path resolves would panic).
fn insert_s2_scoped_move_unit(
    entities: &mut EntityStore,
    interner: &mut StringInterner,
    id: u64,
    rx: u16,
    ry: u16,
) {
    let mut e = interned_entity(
        interner,
        id,
        "Americans",
        "TEST",
        EntityCategory::Unit,
        (rx, ry),
        100,
    );
    // Out of limbo, where `FootClass::AI` admits a Process (`0x004DA86E`).
    // The ground corridor's Walk Process takes its idle tail (Walk75BCE3)
    // on the first Process.
    e.lifecycle.set_in_limbo_for_test(false);
    e.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Walk,
        ),
    );
    entities.insert(e);
}

/// Load trusts serialized MissionCom: a save carrying a verb-committed
/// mission that no legacy machine could re-derive (Move current, no
/// destination) must restore an IDENTICAL state hash and value.
/// Guards the deleted post-load re-derive against reintroduction.
#[test]
fn save_load_round_trip_trusts_serialized_mission() {
    use crate::sim::snapshot::GameSnapshot;
    let mut sim = Simulation::new();
    insert_s2_scoped_move_unit(&mut sim.substrate.entities, &mut sim.interner, 1, 5, 5);
    update_mission_test_fixture(
        &mut sim.substrate.entities.get_mut(1).unwrap().mission,
        |fixture| {
            fixture.current = MissionId::from_known(MissionType::Move);
            fixture.ai_counter = 9;
        },
    );
    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        vec![1],
    );
    // Native in-scenario load resets Scenario RNG; isolate MissionCom
    // persistence by comparing against that same post-load baseline.
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let hash_before = sim.state_hash();

    let bytes = GameSnapshot::save(&sim, 0, 0, "test_map", 0);
    let mut restored = GameSnapshot::load(&bytes).expect("load").sim;
    rebuild_logic_membership(
        &mut restored.substrate,
        &mut restored.terrain_objects,
        &mut restored.projectiles,
        &mut restored.waves,
        restored.map.smudge_grid.as_ref(),
    ); // the real post-deserialize step
    assert_eq!(
        restored.state_hash(),
        hash_before,
        "load must trust serialized MissionCom"
    );
    assert_eq!(
        restored
            .substrate
            .entities
            .get(1)
            .unwrap()
            .mission
            .current()
            .known(),
        Some(MissionType::Move),
    );
}

// ===== Slice S4b — AI_Update damage-Spark scenario_rng consumption =====

/// Two Spark systems, each `Lifetime=5`; the list-pick consumes a draw
/// before the selected real system is constructed.
const TWO_SPARK_SYSTEMS: &str = "[ParticleSystems]\n\
1=SparkA\n2=SparkB\n\n[SparkA]\nBehavesLike=Spark\nLifetime=5\n\n[SparkB]\nBehavesLike=Spark\nLifetime=5\n";

/// Minimal RuleSet with one `Cyborg=yes` infantry "CYB" (so `emits_damage_spark`
/// is true), `DamageParticleSystems=dps`, the named particle `systems`, and the
/// two damage-Spark probabilities. prob "1.0" → always-succeed threshold; "0.0"
/// → always-fail — so the draw outcome is deterministic regardless of the seed's
/// actual roll value.
fn cyborg_rules(red_prob: &str, yellow_prob: &str, dps: &str, systems: &str) -> RuleSet {
    use crate::rules::ini_parser::IniFile;
    let text = format!(
        "[General]\n\
BuildSpeed=0.75\nMultipleFactory=0.7\nLowPowerPenaltyModifier=1.25\n\
MinLowPowerProductionSpeed=0.4\nMaxLowPowerProductionSpeed=0.85\n\
ConditionRedSparkingProbability={red_prob}\nConditionYellowSparkingProbability={yellow_prob}\n\n\
[InfantryTypes]\n1=CYB\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\n\
[CYB]\nStrength=100\nCyborg=yes\nDamageParticleSystems={dps}\n\n{systems}\n"
    );
    RuleSet::from_ini(&IniFile::from_str(&text)).expect("cyborg test rules parse")
}

/// Insert a unit whose type resolves to the Cyborg infantry "CYB". The entity
/// category is `Unit` (every techno arm runs `techno_common_post`); the
/// gate keys off the TYPE's `emits_damage_spark`, so this exercises the draw
/// path. Live CYB Strength100 and the supplied actual HP set the health band.
fn insert_cyborg_unit(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    id: u64,
    current: i32,
) {
    assert_eq!(substrate.allocate_stable_id(), id);
    let e = interned_entity(
        interner,
        id,
        "Americans",
        "CYB",
        EntityCategory::Unit,
        (5, 5),
        current,
    );
    substrate.entities.insert(e);
}

const DAMAGE_SPARK_ROLL_MAX: u32 = 0x7fff_fffe;

fn spark_system(entities: &EntityStore, id: u64) -> Option<u64> {
    entities
        .get(id)
        .unwrap()
        .seldom
        .spark_particle_system
        .system()
}

#[test]
fn s4b_no_draw_while_actual_system_live_then_expiry_resumes_roll() {
    let rules = cyborg_rules("1.0", "1.0", "SparkA,SparkB", TWO_SPARK_SYSTEMS);
    let mut sim = Simulation::new();
    insert_cyborg_unit(&mut sim.substrate, &mut sim.interner, 1, 20);
    techno_common_post(&mut sim, 1, &rules, &mut FrameEffects::empty());
    let first = spark_system(&sim.substrate.entities, 1).unwrap();
    let frozen = sim.scenario_rng.state();
    // Advancing the session clock alone must never expire a live link.
    sim.session.set_tick_for_test(1_000_000);
    techno_common_post(&mut sim, 1, &rules, &mut FrameEffects::empty());
    assert_eq!(sim.scenario_rng.state(), frozen);
    assert_eq!(spark_system(&sim.substrate.entities, 1), Some(first));

    sim.substrate
        .particle_systems
        .get_mut(first)
        .unwrap()
        .set_done_spawning_for_test(true);
    sim.retire_particle_system(first, crate::sim::world::UninitContext::new(&rules));
    assert_eq!(spark_system(&sim.substrate.entities, 1), None);
    let mut expect = sim.scenario_rng.clone();
    expect.next_range_u32_inclusive(0, DAMAGE_SPARK_ROLL_MAX);
    expect.next_range_u32_inclusive(0, 1);
    techno_common_post(&mut sim, 1, &rules, &mut FrameEffects::empty());
    assert_eq!(sim.scenario_rng.state(), expect.state());
    assert_ne!(spark_system(&sim.substrate.entities, 1), Some(first));
    assert!(spark_system(&sim.substrate.entities, 1).is_some());
}
