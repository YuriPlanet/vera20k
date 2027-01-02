use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::tube_facts::TubeId;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::combat::TargetKind;
use crate::sim::components::DriveCoord;
use crate::sim::components::NavTargetRef;
use crate::sim::docking::bunker_link::BunkerLink;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionCom, MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::foot_is_in_same_zone_as;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::FrameChannel;
use crate::sim::world::LogicVector;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_rule_animation_lists;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_frame_upkeep::prepare_unit_voice_visits;
use crate::sim::world::sim_frame_upkeep::record_unit_voice_visit;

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
) -> (GameEntity, crate::sim::entity_store::HotRow) {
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

fn rocking_phase_fixture() -> (Simulation, RuleSet, u64, u64) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[InfantryTypes]\n0=WARPER\n\
         [TEST]\nStrength=300\nSpeed=4\nCost=100\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [WARPER]\nStrength=100\nSpeed=4\nPrimary=Beam\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [Beam]\nDamage=1\nRange=8\nWarhead=ChronoBeam\n\
         [ChronoBeam]\nTemporal=yes\n",
    ))
    .unwrap();
    // Explicit native loaded-model prior for this headless AI-slot
    // component fixture; asset/catalog tests prove physical admission.
    rules.supply_loaded_voxel_for_test("TEST");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    resolve_rule_animation_lists(
        &mut sim.interner,
        &mut sim.bridge_explosions,
        &mut sim.metallic_debris,
        &rules,
    );
    let first = sim
        .spawn_object("TEST", "Americans", 5, 5, 0, &rules)
        .unwrap();
    let second = sim
        .spawn_object("TEST", "Americans", 7, 5, 0, &rules)
        .unwrap();
    (sim, rules, first, second)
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
    assert!(
        sim.substrate
            .entities
            .set_rocking_for_test(victim, Some(prior))
    );
    sim.object_ai_visit_one(victim, Some(&rules), &mut ObjectAiCtx::default());
    assert!(
        sim.substrate
            .entities
            .core_of(victim)
            .is_none_or(|core| !core.status().is_object_alive() || core.health().current() <= 0),
        "Rocking's C4 request must reach the real fatal receiver, not a no-op hook"
    );
}

/// A supplied earlier/later callback invokes the real Crash owner on a
/// represented airborne Unit. Production live-cursor and Techno visits
/// decide whether its new rates are consumed in this same pass.
#[test]
fn rocking_crash_birth_respects_the_victims_live_logic_slot() {
    use crate::util::fixed_math::SimFixed;
    for earlier in [true, false] {
        let (mut sim, rules, first, second) = rocking_phase_fixture();
        let (caller, victim) = if earlier {
            (first, second)
        } else {
            (second, first)
        };
        sim.substrate
            .entities
            .get_mut(victim)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(512));
        let mut rates = None;
        sim.for_each_live_object(|sim, id| {
            if id == caller {
                assert!(sim.foot_crash(victim, None, &rules, &mut FrameEffects::default()));
                let rocking = *sim.substrate.entities.rocking(victim).unwrap();
                rates = Some((rocking.vel_sideways(), rocking.vel_forwards()));
            }
            sim.object_ai_visit_one(id, Some(&rules), &mut ObjectAiCtx::default());
        });
        let rates = rates.unwrap();
        assert!(rates.0 != SimFixed::ZERO || rates.1 != SimFixed::ZERO);
        let rocking = *sim.substrate.entities.rocking(victim).unwrap();
        let expected = if earlier {
            rates
        } else {
            (SimFixed::ZERO, SimFixed::ZERO)
        };
        assert_eq!(
            (rocking.angle_sideways(), rocking.angle_forwards()),
            expected,
            "earlier={earlier}: never retroactively visit the new crash"
        );
        let session = &mut sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        sim.object_ai_stage(Some(&rules));
        let rocking = *sim.substrate.entities.rocking(victim).unwrap();
        assert_eq!(
            (rocking.angle_sideways(), rocking.angle_forwards()),
            (expected.0 + rates.0, expected.1 + rates.1),
            "one integration on the next visit"
        );
    }
}

#[test]
fn rocking_skips_unloaded_temporal_tube_and_limbo_entries() {
    use crate::sim::rocking::RockingState;
    use crate::util::fixed_math::SimFixed;
    for gate in ["unloaded", "temporal", "tube", "limbo"] {
        let (mut sim, mut rules, _, victim) = rocking_phase_fixture();
        let mut rocking = RockingState::default();
        rocking.set_angle_sideways(SimFixed::lit("0.1"));
        assert!(
            sim.substrate
                .entities
                .set_rocking_for_test(victim, Some(rocking))
        );
        match gate {
            "unloaded" => {
                // Replacing ART invalidates the previously supplied model.
                rules.install_art_fixture(crate::rules::art_data::ArtRegistry::empty());
                let object = rules.type_handle("TEST").unwrap();
                assert!(!rules.object_has_loaded_voxel(object));
            }
            "temporal" => {
                let warper = sim
                    .spawn_object("WARPER", "Russians", 9, 5, 0, &rules)
                    .unwrap();
                sim.temporal_initiate_warp(
                    warper,
                    Some(victim),
                    &rules,
                    None,
                    &mut FrameEffects::default(),
                );
                let (victim_entity, victim_status) =
                    sim.substrate.entities.get_with_status(victim).unwrap();
                assert!(victim_entity.ai_frozen(victim_status));
            }
            "tube" => {
                sim.substrate.entities.set_low_bridge_tube_state(
                    victim,
                    Some(LowBridgeTubeMovementState::for_test(
                        TubeId(0),
                        0,
                        DriveCoord {
                            x: 9 * 256 + 128,
                            y: 5 * 256 + 128,
                            z: 0,
                        },
                    )),
                );
            }
            "limbo" => {
                sim.techno_limbo_with_context(victim, super::super::UninitContext::new(&rules));
                assert!(sim.substrate.entities.in_limbo(victim));
            }
            _ => unreachable!(),
        }
        // Tube owns its separate Process; this component test stops at
        // the AI shell, without fabricating a Tube map or calling it twice.
        if gate == "tube" {
            sim.object_ai_stage(Some(&rules));
        } else {
            assert!(
                sim.advance_tick(&[], Some(&rules), None, None, 33)
                    .frame_committed
            );
        }
        assert_eq!(
            sim.substrate
                .entities
                .rocking(victim)
                .unwrap()
                .angle_sideways(),
            SimFixed::lit("0.1"),
            "{gate}: Rocking slot was not reached"
        );
    }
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

fn target_of(entities: &EntityStore, id: u64) -> Option<TargetKind> {
    entities.attack_target_of(id)
}

/// Commit `current` with its dispatch timer due from `frame`.
fn commit_due_mission(mission: &mut MissionCom, current: MissionType, frame: u32) {
    update_mission_test_fixture(mission, |fixture| {
        fixture.current = MissionId::from_known(current);
        fixture.dispatch_timer = MissionDispatchTimer::at_frame(frame);
    });
}

/// Rules for the passive-acquire tests. `MTNK` is an ordinary armed tank
/// (no `OpportunityFire` — it must still acquire through the Guard arm),
/// `NOACQ` is the same tank with the type-level opt-out, and `NASAM` is an
/// armed `Powered=yes` defence that drains power.
fn passive_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nNormalTargetingDelay=27\nGuardAreaTargetingDelay=36\n\n\
         [InfantryTypes]\n0=GI\n[AircraftTypes]\n\
         [VehicleTypes]\n0=MTNK\n1=NOACQ\n2=UNARM\n3=OPPTNK\n4=SPRAY\n\
         [BuildingTypes]\n0=NASAM\n1=GAPOWR\n2=GARR\n\n\
         [GARR]\nStrength=750\nArmor=wood\nFoundation=2x2\nSight=5\nCanBeOccupied=yes\n\
         MaxNumberOccupants=5\nPrimary=105mm\n\n\
         [GAPOWR]\nStrength=750\nArmor=wood\nFoundation=2x2\nSight=5\nPower=100\n\n\
         [GI]\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         Strength=125\nArmor=none\nSpeed=4\nSight=10\nPrimary=105mm\n\n\
         [MTNK]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         Strength=300\nArmor=heavy\nSpeed=6\nSight=10\nPrimary=105mm\n\n\
         [NOACQ]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         Strength=300\nArmor=heavy\nSpeed=6\nSight=10\nPrimary=105mm\nCanPassiveAquire=no\n\n\
         [OPPTNK]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         Strength=300\nArmor=heavy\nSpeed=6\nSight=10\nPrimary=105mm\nOpportunityFire=yes\n\n\
         [SPRAY]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         Strength=300\nArmor=heavy\nSpeed=6\nSight=10\nPrimary=AFIRE\nSprayAttack=yes\n\n\
         [AFIRE]\nDamage=10\nROF=50\nRange=2\nWarhead=AP\nAreaFire=yes\n\n\
         [UNARM]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         Strength=300\nArmor=heavy\nSpeed=6\nSight=10\n\n\
         [NASAM]\nStrength=1000\nArmor=wood\nFoundation=1x1\nSight=10\n\
         Primary=105mm\nPowered=yes\nPower=-50\n\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\n\
         [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
    ))
    .expect("passive-acquire test rules parse")
}

fn passive_map_entity(
    owner: &str,
    type_id: &str,
    cx: u16,
    cy: u16,
    category: EntityCategory,
) -> crate::map::entities::MapEntity {
    crate::map::entities::MapEntity {
        owner: owner.to_string(),
        type_id: type_id.to_string(),
        health: 256,
        cell_x: cx,
        cell_y: cy,
        facing: 64,
        category,
        sub_cell: 0,
        veterancy: Some(0),
        high: false,
        mission: None,
        trigger_tag: None,
        recruitable_a: true,
        recruitable_b: true,
        group: -1,
        follows: None,
        structure_columns: Default::default(),
        structure_ai_sellable: false,
        structure_ai_repairable: false,
        structure_online: true,
    }
}

fn run_captured_garrison(
    rules: &RuleSet,
    building_type: &str,
    occupant_type: &str,
    enemy_type: &str,
    enemy: (u16, u16),
) -> (Option<TargetKind>, i32) {
    let mut sim = Simulation::with_seed(0x5CA1_AB1E_000B);
    let grid = crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    sim.spawn_from_map(
        &[
            passive_map_entity(
                "Americans",
                building_type,
                10,
                10,
                EntityCategory::Structure,
            ),
            passive_map_entity("Americans", occupant_type, 9, 10, EntityCategory::Infantry),
            passive_map_entity("Soviet", enemy_type, enemy.0, enemy.1, EntityCategory::Unit),
        ],
        Some(rules),
    );
    // The player has seen the enemy: the campaign scan gate needs +0x41B.
    crate::sim::arena_fixture::discover(&mut sim, 3);
    // A human's probe: ReceiveDamage's scatter tail moves a computer's
    // unarmed unit off the reach edge (`0x00702C8A`); this measures reach.
    let soviet = sim.interner.intern("Soviet");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            soviet, 1, None, true, 0, 10,
        ));
    // Capture walks onto the foundation before PerCellProcess admits
    // the occupant (InfantryClass::PerCellProcess @ 0x00519675).
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::CaptureBuilding {
            engineer_id: 2,
            target_building_id: 1,
        },
        Some(rules),
    ));
    for _ in 0..160 {
        let _ = sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
    }
    assert!(
        sim.substrate
            .entities
            .get(1)
            .is_some_and(|house| house.passenger_role().occupants().ids() == [2]),
        "precondition: Capture admitted the occupant"
    );
    (
        target_of(&sim.substrate.entities, 1),
        sim.substrate.entities.health(3).unwrap().current(),
    )
}

#[test]
fn a_retail_garrison_acquires_and_fires_with_its_art_foundation() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    assert_eq!(rules.object("CABUNK01").unwrap().foundation, "2x2");
    let initial_health = rules.object("AMCV").unwrap().strength;
    let (target, health) = run_captured_garrison(&rules, "CABUNK01", "E1", "AMCV", (10, 16));
    assert_eq!(target, Some(TargetKind::Entity(3)));
    assert!(
        health < initial_health,
        "the retail GI fired from the bunker"
    );
    let (target, health) = run_captured_garrison(&rules, "CABUNK01", "E1", "AMCV", (10, 17));
    assert_eq!(target, None);
    assert_eq!(
        health, initial_health,
        "the MCV outside occupied reach was not shot"
    );
}

fn fixture_with_current(mission: &MissionCom, current: MissionType) -> MissionTestFixture {
    let mut fixture = mission_test_fixture(mission);
    fixture.current = MissionId::from_known(current);
    fixture
}

/// Insert one object of `type_id` owned by `owner` with the passive-scan
/// timer already due, so the next `passive_acquire_step` reaches the gate.
fn insert_scannable(
    entities: &mut EntityStore,
    interner: &mut StringInterner,
    id: u64,
    owner: &str,
    type_id: &str,
    category: EntityCategory,
) {
    let (mut e, mut hot) = interned_entity(interner, id, owner, type_id, category, (5, 5), 100);
    e.set_category_for_test(category);
    let fixture = fixture_with_current(&hot.mission(), MissionType::Guard);
    hot.mission_mut_for_test().apply_test_fixture(fixture);
    entities.insert_with_hot_for_test(e, hot);
    entities
        .passive_scan_mut_for_test(id)
        .unwrap()
        .timer_mut_for_test()
        .clear(); // due now
}

/// `TechnoClass::AI_Update @ 0x006F9F0D..0x006F9F6E`: a berserk object
/// counts its time down each frame and, once it reaches zero, calms down:
/// flag and time clear, its target goes, and it queues Guard for a human
/// house, else Hunt.
#[test]
fn a_berserk_object_calms_down_when_its_time_runs_out() {
    let rules = passive_rules();
    for human in [false, true] {
        let mut sim = Simulation::new();
        insert_scannable(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Soviet",
            "MTNK",
            EntityCategory::Unit,
        );
        insert_scannable(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Soviet",
            "MTNK",
            EntityCategory::Unit,
        );
        let soviet = sim.interner.intern("Soviet");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                soviet, 0, None, human, 0, 10,
            ));
        {
            let (_, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(1).unwrap();
            let fixture = fixture_with_current(&hot.mission(), MissionType::Move);
            hot.mission_mut().apply_test_fixture(fixture);
            hot.attack_target_mut()
                .set_for_test(Some(TargetKind::Entity(2)));
        }
        sim.substrate
            .entities
            .set_berserk_for_test(1, crate::sim::combat::BerserkState::for_test(true, 2));
        let step = |sim: &mut Simulation| {
            berserk_step(
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                &sim.ext_modules,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                1,
                &rules,
            );
            sim.apply_call_follow_ups_for_test(&rules);
            let (_actor, actor_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
            let berserk = sim.substrate.entities.berserk(1);
            (
                berserk.is_active(),
                berserk.timer(),
                actor_hot.attack_target().target().is_some(),
                actor_hot.mission().queued().known(),
            )
        };
        assert_eq!(step(&mut sim), (true, 1, true, None));
        let calm = if human {
            MissionType::Guard
        } else {
            MissionType::Hunt
        };
        assert_eq!(step(&mut sim), (false, 0, false, Some(calm)), "{human}");
    }
}

/// A computer house whose `Forces` a Wasm module claims (RFC 0001 6i), as a
/// bot seat's are, places its units by order: its berserk object calms down
/// into Guard, as a player's does, instead of the computer's Hunt
/// (`0x006F9F0D..0x006F9F6E`). The native AI's house, and one whose module
/// claims only the other domains, still hunt.
#[test]
fn a_module_driven_berserk_object_calms_down_into_guard() {
    use vera20k_wasm_ext_abi::{DOMAIN_ALL, DOMAIN_FORCES, Status};

    let rules = passive_rules();
    for (claim, calm) in [
        (0, MissionType::Hunt),
        (DOMAIN_ALL & !DOMAIN_FORCES, MissionType::Hunt),
        (DOMAIN_FORCES, MissionType::Guard),
        (DOMAIN_ALL, MissionType::Guard),
    ] {
        let mut sim = Simulation::new();
        insert_scannable(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Soviet",
            "MTNK",
            EntityCategory::Unit,
        );
        let soviet = sim.interner.intern("Soviet");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                soviet, 0, None, false, 0, 10,
            ));
        if claim != 0 {
            assert_eq!(
                sim.claim_for_test("Soviet", claim as u8, &rules),
                Status::Ok
            );
        }
        {
            let (_, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(1).unwrap();
            let fixture = fixture_with_current(&hot.mission(), MissionType::Move);
            hot.mission_mut().apply_test_fixture(fixture);
        }
        sim.substrate
            .entities
            .set_berserk_for_test(1, crate::sim::combat::BerserkState::for_test(true, 1));
        berserk_step(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            &sim.ext_modules,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            1,
            &rules,
        );
        sim.apply_call_follow_ups_for_test(&rules);
        let (_actor, actor_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
        assert!(
            !sim.substrate.entities.berserk_is_active(1),
            "claim {claim:#b}"
        );
        assert_eq!(
            actor_hot.mission().queued().known(),
            Some(calm),
            "claim {claim:#b}"
        );
    }
}

// ===== Foot mission handlers through the object-AI host =====

fn move_cadence_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str("[General]\n\n[Move]\nRate=.016\n"))
        .expect("move cadence rules parse")
}

fn representative_foot_handler_rules() -> RuleSet {
    // `TEST` carries a long primary on purpose: `FootClass::Mission_Attack`
    // halves its cadence only for an infantry type with `CloseRange=` or a
    // primary reaching under 513 leptons, so the DEFAULT fixture type must
    // be one that does NOT qualify. `CLOSEINF` and `SHORTVEH` below are the
    // two qualifying shapes.
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\n\n[Move]\nRate=.016\n\n[Attack]\nRate=.016\n\n             [Guard]\nRate=.016\n\n[Hunt]\nRate=.016\n\n             [VehicleTypes]\n0=TEST\n1=SHORTVEH\n\n             [InfantryTypes]\n0=CLOSEINF\n\n             [TEST]\nStrength=300\nPrimary=LONGGUN\n\n             [SHORTVEH]\nStrength=300\nPrimary=SHORTGUN\n\n             [CLOSEINF]\nStrength=100\nCloseRange=yes\nPrimary=LONGGUN\n\n             [LONGGUN]\nDamage=10\nROF=20\nRange=5\nWarhead=WH\n\n             [SHORTGUN]\nDamage=10\nROF=20\nRange=1\nWarhead=WH\n\n             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("representative Foot handler rules parse")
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

/// `FootClass::Mission_AreaGuard`'s head (`0x004D6AAB..0x004D6ACB`): an
/// object in a tank bunker (`+0x2E4`) queues Guard and returns 1 with no
/// draw. Mission_Guard has no such head: it takes its body and draws.
#[test]
fn area_guard_head_returns_a_bunkered_object_to_guard() {
    for mission in [MissionType::AreaGuard, MissionType::Guard] {
        let mut sim = Simulation::with_seed(0x6A2E);
        let rules = representative_foot_handler_rules();
        let mut unit = entity_of(1, EntityCategory::Unit);
        unit.bunker
            .set_bunker_link_for_test(BunkerLink::Installed(99));
        // Queue_Mission's immediate Commence reads the locomotor.
        unit.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
        register_entity(&mut sim.substrate.entities, &mut sim.interner, unit);
        commit_due_mission(
            sim.substrate.entities.mission_mut_for_test(1).unwrap(),
            mission,
            0,
        );
        let before_rng = sim.scenario_rng.logical_state();

        sim.object_ai_visit_one(1, Some(&rules), &mut ObjectAiCtx::default());

        let unit_mission = sim.substrate.entities.mission(1).unwrap();
        let guard = MissionId::from_known(MissionType::Guard);
        if mission == MissionType::AreaGuard {
            assert_eq!(
                unit_mission.dispatch_timer(),
                MissionDispatchTimer::from_raw(0, 1)
            );
            assert_eq!(sim.scenario_rng.logical_state(), before_rng);
            assert_eq!(unit_mission.current(), guard);
        } else {
            assert_ne!(sim.scenario_rng.logical_state(), before_rng);
        }
    }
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
    unit.seldom.weapon_burst.complete_shot(2);
    register_entity(&mut sim.substrate.entities, &mut sim.interner, unit);
    commit_due_mission(
        sim.substrate.entities.mission_mut_for_test(1).unwrap(),
        MissionType::Move,
        0,
    );
    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(2)));
    sim.substrate
        .entities
        .passive_scan_mut_for_test(1)
        .unwrap()
        .set_passively_acquired_target_for_test(true);
    let before_rng = sim.scenario_rng.logical_state();

    sim.object_ai_visit_one(1, Some(&rules), &mut ObjectAiCtx::default());

    let (entity, hot) = sim
        .substrate
        .entities
        .get_with_hot(1)
        .expect("fixture entity");
    assert_eq!(
        hot.mission().queued(),
        MissionId::from_known(MissionType::Guard)
    );
    assert!(
        hot.attack_target().target().is_none(),
        "Assign_Target(NULL) on arrival"
    );
    assert!(!hot.passive_scan().acquired());
    // Ares TechnoClass_SetTarget_Burst (1005D320, hook 0x6FCF53) keeps
    // the burst word through Assign_Target(NULL).
    assert_eq!(entity.seldom.weapon_burst.index(), i32::from(rules.ares()));
    assert_eq!(
        hot.mission().dispatch_timer(),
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

/// The same minimal rules with a fixed Vehicle: Phobos on and `Speed=0`.
fn fixed_promotion_rules() -> RuleSet {
    let text = "[General]\nPhobos=yes\n\
BuildSpeed=0.75\nMultipleFactory=0.7\nLowPowerPenaltyModifier=1.25\n\
MinLowPowerProductionSpeed=0.4\nMaxLowPowerProductionSpeed=0.85\n\n\
[InfantryTypes]\n[VehicleTypes]\n1=TEST\n[AircraftTypes]\n[BuildingTypes]\n1=FACT\n\n\
[TEST]\nSpeed=0\n\n[FACT]\nWeaponsFactory=yes\n";
    RuleSet::from_ini(&IniFile::from_str(text)).expect("fixed promotion test rules parse")
}

/// Queue `mission` on `id` through the mission owner at frame 0.
fn queue_mission(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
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
        miners,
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
    entities.insert_pair(e);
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
    let (mut e, e_hot) = interned_entity(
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
    entities.insert_with_hot_for_test(e, e_hot);
    logic
        .try_push_for_test(id, ObjectKind::Entity)
        .expect("logic slot");
}

/// The post-movement checkpoint walks the logic scheduler, not the entity
/// store, so a fixture entity has to be a scheduler member or the walk skips
/// it and every assertion passes vacuously.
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
        if category.is_unit() {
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
            &sim.substrate.miners,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            MissionType::Move,
        );
        let mission = sim.substrate.entities.mission(1).unwrap();
        assert_eq!(mission.current(), MissionId::NONE);
        assert_eq!(mission.queued().known(), Some(MissionType::Move));

        sim.session.set_binary_frame_for_test(7);
        sim.object_ai_visit_one(1, Some(&rules), &mut ObjectAiCtx::default());

        let mission = sim.substrate.entities.mission(1).unwrap();
        assert_eq!(mission.current().known(), Some(MissionType::Move));
        // The Move handler may queue Guard after the prefix when no
        // destination exists; promotion and the counter are already final.
        assert_eq!(mission.mission_start_frame(), 7);
        assert_eq!(
            i64::from(sim.substrate.entities.mission_ai_counter(1).unwrap()),
            native["seed0"]["first_tick"]["mission_visit_count"]
                .as_i64()
                .unwrap(),
            "{category:?} Commence must precede the Techno counter"
        );
    }
}

// ===== In-loop dispatch authority =====

/// Phobos `UnitClass_Mission_Hunt_DisallowMoving @ 0x0073EFC4` and the Move
/// branch before `FootClass::Mission_Move`: a fixed Vehicle does not keep a
/// movement mission. Both the Move and Hunt handlers queue Guard.
#[test]
fn fixed_vehicle_move_and_hunt_queue_guard() {
    for mission in [MissionType::Move, MissionType::Hunt] {
        let rules = fixed_promotion_rules();
        let mut sim = Simulation::new();
        insert_interned(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            EntityCategory::Unit,
        );
        queue_mission(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.miners,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            mission,
        );

        sim.session.set_binary_frame_for_test(7);
        sim.object_ai_visit_one(1, Some(&rules), &mut ObjectAiCtx::default());

        assert_eq!(
            sim.substrate.entities.mission(1).unwrap().queued().known(),
            Some(MissionType::Guard),
            "{mission:?} on a fixed Vehicle must queue Guard"
        );
    }
}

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
    let (mut e, e_hot) = interned_entity(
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
    e.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Walk,
        ),
    );
    entities.insert_with_hot_for_test(e, e_hot);
    entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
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
        sim.substrate.entities.mission_mut_for_test(1).unwrap(),
        |fixture| {
            fixture.current = MissionId::from_known(MissionType::Move);
            fixture.ai_counter = 9;
        },
    );
    sim.set_logic_order_for_test(vec![1]);
    // Native in-scenario load resets Scenario RNG; isolate MissionCom
    // persistence by comparing against that same post-load baseline.
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let hash_before = sim.state_hash();

    let bytes = GameSnapshot::save(&sim, 0, 0, "test_map", 0);
    let mut restored = GameSnapshot::load(&bytes).expect("load").sim;
    restored.bind_turn_kinds(); // the real post-deserialize step
    assert_eq!(
        restored.state_hash(),
        hash_before,
        "load must trust serialized MissionCom"
    );
    assert_eq!(
        restored
            .substrate
            .entities
            .mission(1)
            .unwrap()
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
    substrate.entities.insert_pair(e);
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

/// The reach block (`0x006FAB74`) sends a Foot holding an out-of-zone
/// Target to Approach, which has no unarmed exit: GetWeaponRange answers
/// 0 (`0x007012C0`), CanFireAt is false (`0x006F7237`), the Attack
/// mission passes the drop arms (`0x004D5716..0x004D57E4`), the search
/// runs no ring and the exhausted arm (`0x004D68E7..0x004D6A58`) drops
/// the Target (`0x004D69FB`) while setting the passable cell nearest it
/// in the mover's zone as its destination. The block then ends on the new
/// NavCom; its own CanFireAt drop (`0x006FABB2`) stays for an Approach
/// that leaves the Target in place.
#[test]
fn an_unarmed_mover_in_the_reach_block_drops_its_target_and_walks_toward_it() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = fixture.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6FAB74);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    // A water column splits the arena's ground zones.
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        32,
        (0..32).flat_map(|y| (16..19).map(move |x| (x, y))),
    );
    let mcv = sim
        .spawn_object("SMCV", "Americans", 10, 16, 0, &rules)
        .expect("retail SMCV spawns");
    let tank = sim
        .spawn_object("MTNK", "Russians", 24, 16, 0, &rules)
        .expect("retail MTNK spawns");
    sim.assign_target_represented(
        mcv,
        Some(TargetKind::Entity(tank)),
        &rules,
        &mut FrameEffects::default(),
    )
    .expect("the target assigns");
    sim.substrate
        .entities
        .mission_mut_for_test(mcv)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
    assert_eq!(
        foot_is_in_same_zone_as(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &*sim.team_script_vm,
            sim.map.zone_grid.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            mcv,
            TargetKind::Entity(tank),
            &rules
        ),
        Ok(false),
        "the water wall puts the tank out of the MCV's zone"
    );
    target_reach_step(&mut sim, mcv, &rules, None, &mut FrameEffects::default());
    let entity = sim.substrate.entities.get(mcv).unwrap();
    assert_eq!(
        sim.substrate.entities.attack_target_of(mcv),
        None,
        "the exhausted arm dropped the Target"
    );
    let NavTargetRef::Cell { rx, .. } = entity
        .navigation
        .nav_com()
        .expect("the destination is the passable cell nearest the tank")
    else {
        unreachable!("the exhausted arm sets a Cell destination")
    };
    assert!(
        rx < 16,
        "the destination lies in the mover's zone (rx {rx})"
    );
}

/// Phobos `Ext/Unit/Hooks.Unload.cpp:38-46,73-86`: a harvester with a radio
/// link or active unload stays on the harvester arm; `Deploy.NoTiberium`
/// keeps a loaded one there too, while an empty or unlocked one can deploy.
#[test]
fn phobos_harvester_unload_branch_covers_links_unload_and_deploy_no_tiberium() {
    use super::mission_handlers::phobos_harvester_unload_branch as branch;
    assert!(branch(true, false, false, false), "radio link");
    assert!(branch(false, true, false, false), "active unload");
    assert!(branch(false, false, true, true), "loaded Deploy.NoTiberium");
    assert!(
        !branch(false, false, true, false),
        "empty Deploy.NoTiberium"
    );
    assert!(!branch(false, false, false, true), "loaded without the key");
    assert!(!branch(false, false, false, false), "plain deployer");
}

#[test]
fn phobos_deploy_fire_no_passenger_requires_idle_handler_state() {
    use crate::sim::deploy::unit_fires_on_deploy;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=DFIRE\n1=DFIRESKIP\n\
         [DFIRE]\nStrength=100\nDeployFire=yes\nPassengers=2\n\
         Deploy.NoPassenger=yes\nDeploy.SkipPassengerUnload=no\n\
         [DFIRESKIP]\nStrength=100\nDeployFire=yes\nPassengers=2\n\
         Deploy.NoPassenger=no\nDeploy.SkipPassengerUnload=yes\n",
    ))
    .unwrap();
    let mut interner = crate::sim::intern::test_interner();
    let mut entity = GameEntity::test_default(1, "DFIRE", "Americans", 0, 0);
    entity.set_type_ref_for_test(interner.intern("DFIRE"));
    assert!(unit_fires_on_deploy(&interner, &entity, Some(0), &rules));
    assert!(!unit_fires_on_deploy(&interner, &entity, Some(1), &rules));
    assert!(!unit_fires_on_deploy(&interner, &entity, None, &rules));

    entity.set_type_ref_for_test(interner.intern("DFIRESKIP"));
    assert!(unit_fires_on_deploy(&interner, &entity, Some(3), &rules));
}

#[test]
fn phobos_deploy_no_passenger_requires_idle_handler_state() {
    use super::mission_handlers::phobos_simple_deployer_skips_passengers as skips;
    use crate::rules::ini_parser::IniFile;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=SDEP\n\
         [SDEP]\nStrength=100\nPassengers=2\nIsSimpleDeployer=yes\n\
         Deploy.NoPassenger=yes\nDeploy.SkipPassengerUnload=no\n",
    ))
    .unwrap();
    let object = rules.object("SDEP").expect("SDEP");
    assert!(skips(object, 0, Some(0)));
    assert!(
        !skips(object, 0, Some(1)),
        "non-idle handler keeps transport arm"
    );
    assert!(!skips(object, 0, None));
    assert!(!skips(object, 1, Some(0)));

    let always = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=SDEP\n\
         [SDEP]\nStrength=100\nPassengers=2\nIsSimpleDeployer=yes\n\
         Deploy.NoPassenger=no\nDeploy.SkipPassengerUnload=yes\n",
    ))
    .unwrap();
    let object = always.object("SDEP").expect("SDEP");
    assert!(skips(object, 1, Some(3)));
}
