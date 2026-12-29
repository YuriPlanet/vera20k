//! Tests for the sprite animation system.
//!
//! Separated from animation.rs to stay within the 400-line file limit.

use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::animation::*;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::game_options::GameOptions;
use crate::sim::intern::StringInterner;
use crate::sim::movement::SpeedRules;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::util::fixed_math::{SIM_ZERO, SimFixed};

/// The world's body-frame tick: the predicate answers, then the counter
/// advances on that answer.
fn tick_body_frame(
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    has_attack_target: bool,
    counter: &mut BodyFrameCounter,
    rules: SpeedRules<'_>,
    cadence: FootBodyCadence,
    hover_attack: bool,
    deploy_to_land: bool,
    air_rate: i32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    lift: crate::sim::locomotor_lift_state::LocomotorLift,
) {
    let due = foot_body_frame_due(
        entity,
        status,
        has_attack_target,
        crate::sim::movement::motion_query::is_moving_now(
            entity,
            crate::sim::movement::FacingClass::default(),
            rules,
            binary_frame,
        ),
        cadence,
        hover_attack,
        deploy_to_land,
        air_rate,
        terrain,
        binary_frame,
        lift,
    );
    tick_foot_body_frame_counter(counter, due);
}

/// Helper: create a SequenceDef for tests.
fn test_def(
    start_frame: u16,
    frame_count: u16,
    facings: u8,
    frame_delay: u16,
    loop_mode: LoopMode,
) -> SequenceDef {
    SequenceDef {
        start_frame,
        frame_count,
        facings,
        facing_multiplier: frame_count,
        frame_delay,
        normalized: false,
        completion_facing: None,
        loop_mode,
        facing_slots: FacingSlots::InfantryTable,
    }
}

// --- SHP vehicle frame blocks ---

/// Terror Drone walk block: `WalkFrames=6`, `FiringFrames=4`, 8 facings, no
/// `StandingFrames`. Walk occupies frame 0 and strides 6 frames per slot.
fn dron_walk_def() -> SequenceDef {
    SequenceDef {
        start_frame: 0,
        frame_count: 6,
        facings: 8,
        facing_multiplier: 6,
        frame_delay: 3,
        normalized: false,
        completion_facing: None,
        loop_mode: LoopMode::Loop,
        facing_slots: FacingSlots::VehicleOctant,
    }
}

#[test]
fn test_shp_vehicle_non_eight_facings_draws_slot_zero() {
    // The vehicle draw path only computes a facing slot when the body declares
    // exactly 8 blocks; any other count draws block 0 for every facing.
    let def = SequenceDef {
        facings: 6,
        ..dron_walk_def()
    };
    assert_eq!(resolve_shp_frame(&def, 0, 0), 0);
    assert_eq!(resolve_shp_frame(&def, 128, 0), 0);
    assert_eq!(resolve_shp_frame(&def, 128, 2), 2);
}

/// Ares `UnitClass_DrawSHP_FacingsA` (`0x10047FE0`) buckets 16 and 32 SHP
/// facings by `floor(log2(Facings))` where stock draws bucket 0; at 8 it
/// agrees with stock, and a disguised Unit still draws bucket 0.
#[test]
fn ares_shp_unit_buckets_more_than_eight_facings() {
    for facing in [0, 0x1000, 0xF000] {
        assert_eq!(
            shp_vehicle_facing_slot(8, facing, false, true),
            shp_vehicle_facing_slot(8, facing, false, false)
        );
    }
    assert_eq!(shp_vehicle_facing_slot(16, 0, false, false), 0);
    assert_eq!(shp_vehicle_facing_slot(16, 0, false, true), 2);
    assert_eq!(shp_vehicle_facing_slot(16, 0xF000, false, true), 1);
    assert_eq!(shp_vehicle_facing_slot(32, 0xC000, false, true), 28);
    assert_eq!(shp_vehicle_facing_slot(32, 0xC000, true, true), 0);
}

fn gsi_13_06_active_shp_unit(
    type_name: &str,
    kind: LocomotorKind,
) -> (GameEntity, crate::sim::entity_store::HotStatus) {
    let mut entity = GameEntity::test_default(13_006, type_name, "Soviet", 5, 5);
    entity.set_is_voxel_for_test(false);
    let mut status = crate::sim::entity_store::HotStatus::default();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
    let head = DriveCoord::cell(6, 5, 0);
    match kind {
        LocomotorKind::Drive => {
            entity.foot_speed.set_speed_fraction(SimFixed::from_num(1));
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_drive_state_for_test(Some(
                        DriveLocomotionRuntime::default()
                            .with_destination_for_test(Some(head))
                            .with_head_to_for_test(Some(head))
                    ))
            );
        }
        LocomotorKind::Ship => {
            entity.foot_speed.set_speed_fraction(SimFixed::from_num(1));
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_ship_state_for_test(Some(
                        ShipLocomotionRuntime::default()
                            .with_destination_for_test(Some(head))
                            .with_head_to_for_test(Some(head))
                    ))
            );
        }
        _ => unreachable!("stock SHP vehicle fixture uses Drive or Ship"),
    }
    (entity, status)
}

/// The inputs the live GetCurrentSpeed reads for the SHP fixtures: each type's
/// `Speed=`, resolved by name through an interner with no bound handles.
struct Gsi1306Speed {
    rules: RuleSet,
    interner: StringInterner,
    houses: crate::sim::houses::Houses,
}

impl Gsi1306Speed {
    fn new() -> Self {
        for name in ["DLPH", "SQD", "DRON"] {
            crate::sim::intern::test_intern(name);
        }
        Self {
            rules: RuleSet::from_ini(&IniFile::from_str(
                "[VehicleTypes]\n0=DLPH\n1=SQD\n2=DRON\n3=MIXED\n\
                 [DLPH]\nSpeed=8\n[SQD]\nSpeed=8\n[DRON]\nSpeed=10\n[MIXED]\nSpeed=10\n",
            ))
            .expect("SHP fixture rules"),
            interner: crate::sim::intern::test_interner(),
            houses: crate::sim::houses::Houses::default(),
        }
    }

    fn rules(&self) -> SpeedRules<'_> {
        SpeedRules::new(&self.rules, &self.interner, &self.houses)
    }
}

/// The stock bucket an eight-facing SHP Unit draws for a byte facing.
fn stock_slot(facing: u8) -> i32 {
    shp_vehicle_facing_slot(8, u16::from(facing) << 8, false, false)
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_drone_firing_counter_and_frames_match_original() {
    let native = crate::test_fixture::json("tools/spatial_oracle/unit_shp_fire_frames.json");
    let mut counter = crate::sim::animation::UnitFiringCounter::default();
    for row in native["counter_steps"].as_array().unwrap() {
        counter.set_for_test(i32::try_from(row["before"].as_i64().unwrap()).unwrap());
        tick_unit_firing_counter(&mut counter);
        assert_eq!(
            i64::from(counter.get()),
            row["after"].as_i64().unwrap(),
            "native counter input {}",
            row["before"]
        );
    }
    let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let Some(art) = crate::rules::retail_ini_fixture::retail_ini("artmd.ini") else {
        return;
    };
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_fixture(ArtRegistry::from_ini(&art));
    let set = rules.animation_sequence("DRON").unwrap();
    let attack = set.get(&SequenceKind::Attack).unwrap();
    assert_eq!(
        u64::from(attack.start_frame),
        native["input"]["start_firing_frame"].as_u64().unwrap()
    );
    assert_eq!(
        u64::from(attack.frame_count),
        native["input"]["firing_frames"].as_u64().unwrap()
    );
    assert_eq!(
        u64::from(attack.facings),
        native["input"]["facings"].as_u64().unwrap()
    );
    for (facing, expected) in native["first_by_facing"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        assert_eq!(
            resolve_shp_vehicle_body_frame(set, stock_slot(facing as u8), 0, 7, -1, false, true),
            Some(u16::try_from(expected.as_u64().unwrap()).unwrap()),
            "native DRON first firing image, facing {facing}"
        );
    }
    for row in native["countdown"].as_array().unwrap() {
        let facing = u8::try_from(row["facing"].as_u64().unwrap()).unwrap();
        for (step, expected) in row["frames"].as_array().unwrap().iter().enumerate() {
            assert_eq!(
                resolve_shp_vehicle_body_frame(
                    set,
                    stock_slot(facing),
                    99,
                    7 - step as i32,
                    -1,
                    true,
                    true
                ),
                Some(u16::try_from(expected.as_u64().unwrap()).unwrap()),
                "firing precedes moving body: facing {facing}, step {step}"
            );
        }
    }
}

// --- advance_animation tests ---

#[test]
fn test_advance_loop_wraps_to_zero() {
    let def = test_def(0, 3, 1, 1, LoopMode::Loop);
    let mut anim: Animation = Animation::new(SequenceKind::Walk);
    anim.set_frame_index_for_test(2); // Last frame
    advance_animation(&mut anim, &def, &GameOptions::default());
    assert_eq!(anim.frame_index(), 0, "Should wrap to frame 0");
}

/// Production rules and ART readers establish the action records; the class
/// owners use them directly. GI layouts supply the counts; the completed idle
/// hint and a different Ready hint are authored completion controls below.
fn infantry_action_fixture(
    idle_hint: Option<&str>,
) -> (crate::sim::world::Simulation, RuleSet, u64) {
    infantry_action_fixture_with(idle_hint, "", &[])
}

/// [`infantry_action_fixture`] with extra `GISequence` lines and the type
/// sounds bound against a SOUNDMD `[SoundList]` of `sound_names`.
fn infantry_action_fixture_with(
    idle_hint: Option<&str>,
    sequence_lines: &str,
    sound_names: &[&str],
) -> (crate::sim::world::Simulation, RuleSet, u64) {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nSpeed=4\nImage=GI\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Infantry\n",
    );
    let hint = idle_hint.map_or(String::new(), |hint| format!(",{hint}"));
    let art = IniFile::from_str(&format!(
        "[GI]\nCrawls=yes\nSequence=GISequence\n\
         [GISequence]\nReady=0,1,1,E\nGuard=0,1,1\nProne=86,1,6\nWalk=8,6,6\n\
         FireUp=164,6,6\nDown=260,2,2\nCrawl=86,6,6\nUp=276,2,2\nFireProne=212,6,6\n\
         Idle1=56,15,0{hint}\nIdle2=71,15,0,E\nDie1=134,15,0\nDie2=149,15,0\n\
         {sequence_lines}",
    ));
    let mut rules =
        RuleSet::from_ini_with_fixed_art_and_sounds_for_test(&ini, &art, sound_names).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    assert_eq!(
        rules
            .animation_sequence("E1")
            .unwrap()
            .infantry_action(11)
            .unwrap()
            .frames_per_facing,
        15,
        "the declared Die1 record must reach the gameplay owner"
    );
    let mut sim = crate::sim::world::Simulation::with_seed(0);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 0, 10,
        ));
    let id = sim
        .construct_object_limbo_at_height(
            "E1",
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    sim.substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    assert!(sim.infantry_do_action(id, 0, false, &rules).unwrap());
    (sim, rules, id)
}

/// Install the retained Walk +0x36 byte that `Is_Really_Moving_Now` answers
/// (`0x0075CB20`): a moving man's head went through Process `0x0075BD25`; a
/// stopped man was Stopped with no head (`0x0075ADEC`).
fn set_infantry_walk_motion(sim: &mut crate::sim::world::Simulation, id: u64, moving: bool) {
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    let locomotor = actor.locomotor.as_mut().unwrap();
    let coord = moving.then(|| DriveCoord::cell(11, 10, 0));
    locomotor.set_step_head(coord);
    locomotor.set_walk_destination(coord);
    if moving {
        locomotor.begin_walk_motion();
    } else {
        locomotor.stop_walk();
    }
    actor
        .foot_speed
        .set_speed_fraction(if moving { SimFixed::ONE } else { SIM_ZERO });
}

fn assert_infantry_pose(
    sim: &crate::sim::world::Simulation,
    id: u64,
    doing: i32,
    kind: SequenceKind,
    stage: i32,
) {
    let actor = sim.substrate.entities.get(id).unwrap();
    assert_eq!(actor.mission_leaf.as_infantry().unwrap().doing(), doing);
    assert_eq!(sim.substrate.entities.stage(id).unwrap().value(), stage);
    assert_eq!(
        sim.substrate.entities.infantry_sprite_pose(id),
        Some((doing, stage))
    );
    assert_eq!(
        crate::rules::infantry_sequence::action_kind(doing),
        Some(kind)
    );
    assert!(
        sim.substrate
            .entities
            .hot_of(id)
            .unwrap()
            .animation()
            .is_none(),
        "Infantry has no writable presentation clock"
    );
}

/// `InfantryClass::Limbo @ 0x0051DF10` stops the locomotor's movement
/// animation (`0x0051DF30`, Walk `0x0075CBC0` clears +0x36) and stores the
/// water state's constructor sentinel (`0x0051DF38`) beside its prone and
/// Doing stores, so the next locomotion action after Unlimbo starts from Ready.
#[test]
fn infantry_limbo_stops_walk_animation_and_resets_water_state() {
    let (mut sim, rules, id) = infantry_action_fixture(Some("S"));
    set_infantry_walk_motion(&mut sim, id, true);
    sim.infantry_movement_actions(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_infantry_pose(&sim, id, 3, SequenceKind::Walk, 0);
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    actor.mission_leaf.install_infantry_water_state_fixture(1);
    actor.infantry.as_mut().unwrap().set_is_prone_for_test(true);
    let _ = sim.techno_limbo(id);
    let actor = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        actor.locomotor.as_ref().unwrap().walk_animation_moving(),
        Some(false)
    );
    let leaf = actor.mission_leaf.as_infantry().unwrap();
    assert_eq!(leaf.water_state(), 2);
    assert_eq!(leaf.doing(), 0);
    assert!(!actor.infantry.as_ref().unwrap().is_prone());
}

// --- Animation component tests ---

// --- Default sequence set tests ---

// --- Infantry class action and presentation integration tests ---

fn animation_catalog_rules(ready_start: u16) -> RuleSet {
    let rules_ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n\
         [VehicleTypes]\n0=DRON\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=GAPOWR\n\
         [E1]\nImage=GI\nStrength=100\n\
         [DRON]\nStrength=100\nWalkRate=3\nIdleRate=2\n\
         [GAPOWR]\nStrength=100\n",
    );
    let art_ini = IniFile::from_str(&format!(
        "[GI]\nSequence=GISequence\n\
         [GISequence]\nReady={ready_start},1,8\nWalk=8,6,8\nDie1=56,2,1\n\
         [DRON]\nVoxel=no\nWalkFrames=6\nFiringFrames=4\n",
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
        .expect("animation catalog rules with fixed ART supplied to UnitType reads");
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    rules
}

#[test]
fn mirage_voxel_unit_shp_layout_does_not_create_a_second_stand_walk_clock() {
    let rules_ini = IniFile::from_str(
        "[VehicleTypes]\n0=ACTOR\n[ACTOR]\nImage=IMAGE\nStrength=100\nWalkRate=3\nIdleRate=4\n",
    );
    let art = IniFile::from_str("[IMAGE]\nVoxel=yes\nFacings=8\nWalkFrames=6\nStandingFrames=1\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    assert!(
        rules.animation_sequence("ACTOR").is_some(),
        "a Unit keeps its actual immutable SHP layout even when its normal body is voxel"
    );
    let mut sim = crate::sim::world::Simulation::new();
    let id = sim
        .spawn_object_limbo_at_height("ACTOR", "Americans", 3, 3, 0, 0, &rules)
        .unwrap();
    // Nothing switches the generic sequence: the Unit SHP draw asks
    // Is_Moving itself.
    for sequence in [SequenceKind::Stand, SequenceKind::Walk] {
        sim.substrate
            .entities
            .body_frame_counter_mut_for_test(id)
            .unwrap()
            .set_for_test(17);
        assert!(sim.substrate.entities.get(id).unwrap().is_voxel());
        sim.substrate.entities.set_animation_for_test(
            id,
            Some({
                let mut animation = Animation::new(sequence);
                animation.set_frame_index_for_test(3);
                animation.set_elapsed_frames_for_test(2);
                animation
            }),
        );
        for now in [0, 4, 100] {
            tick_non_dying_animations(
                &mut sim.substrate.entities,
                &rules,
                sim.session.game_options(),
                &sim.interner,
                now,
            );
            let animation = sim
                .substrate
                .entities
                .hot_of(id)
                .unwrap()
                .animation()
                .unwrap();
            assert_eq!(
                (
                    animation.sequence(),
                    animation.frame_index(),
                    animation.elapsed_frames()
                ),
                (sequence, 3, 2)
            );
            assert_eq!(
                sim.substrate.entities.body_frame_counter(id).unwrap().get(),
                17,
                "only the reached Foot AI owns this counter"
            );
        }
    }
}

#[test]
fn tick_non_dying_animations_uses_bound_handle_lookup() {
    let rules_ini = IniFile::from_str(
        "[VehicleTypes]\n0=SHPUNIT\n[AircraftTypes]\n0=VOXAIR\n\
         [SHPUNIT]\nImage=SHPUNIT\nStrength=100\nWalkRate=1\nIdleRate=1\n\
         [VOXAIR]\nImage=VOXAIR\nStrength=100\n",
    );
    let art = IniFile::from_str(
        "[SHPUNIT]\nFacings=8\nWalkFrames=4\nFiringFrames=4\nStandingFrames=1\n\
         [VOXAIR]\nVoxel=yes\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));

    let mut sim = crate::sim::world::Simulation::new();
    let unit_id = sim
        .spawn_object_limbo_at_height("shpunit", "Americans", 3, 3, 0, 0, &rules)
        .unwrap();
    let air_id = sim
        .spawn_object_limbo_at_height("VOXAIR", "Americans", 4, 4, 0, 0, &rules)
        .unwrap();
    sim.interner.bind_types(&rules);

    sim.substrate
        .entities
        .set_animation_for_test(unit_id, Some(Animation::new(SequenceKind::Attack)));
    sim.substrate
        .entities
        .set_animation_for_test(air_id, Some(Animation::new(SequenceKind::Attack)));

    for frame in 1..=8 {
        tick_non_dying_animations(
            &mut sim.substrate.entities,
            &rules,
            sim.session.game_options(),
            &sim.interner,
            frame,
        );
    }

    let unit_anim = sim
        .substrate
        .entities
        .hot_of(unit_id)
        .unwrap()
        .animation()
        .unwrap();
    assert!(
        unit_anim.frame_index() > 0 || unit_anim.sequence() != SequenceKind::Attack,
        "bound handle lookup must advance SHP unit Attack animation"
    );

    let air_anim = sim
        .substrate
        .entities
        .hot_of(air_id)
        .unwrap()
        .animation()
        .unwrap();
    assert_eq!(
        (
            air_anim.sequence(),
            air_anim.frame_index(),
            air_anim.elapsed_frames()
        ),
        (SequenceKind::Attack, 0, 0),
        "voxel aircraft with no sequence set stays unadvanced"
    );
}

#[test]
fn simulation_config_hash_changes_with_resolved_sequence_layout() {
    let first = animation_catalog_rules(3);
    let second = animation_catalog_rules(11);

    assert_eq!(first.source_ini_hash(), second.source_ini_hash());
    assert_ne!(
        first.simulation_config_hash(),
        second.simulation_config_hash()
    );
}

#[test]
fn raw_infantry_frames_match_whole_original_selector_rows() {
    // Whole518D80 outputs, not a Rust or hand-calculated frame golden. The
    // ordinary physical GI bank is independently bound through production
    // rules/ART readers. Disguise selection, Jumpjet target-facing, rotating
    // FacingClass and downstream invalid-index shape access are excluded.
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let set = rules.animation_sequence("E1").unwrap();
    let corpus =
        crate::test_fixture::json("tools/spatial_oracle/anytown_damage/foot_missions.json");
    let receipt = &corpus["infantry_frame_selection_receipt"];
    assert_eq!(receipt["native_span"]["address"], "0x00518D80");
    assert_eq!(receipt["native_span"]["stop"], "0x00518F89");
    assert_eq!(receipt["native_span"]["length"], 0x209);
    assert_eq!(
        receipt["preserved_payload"]["canonical_sha256"],
        "94db9dcd2cb08ecbc23867f5e11f09f5cb1b2d1e3db7f29eebf491dbb59a8a09"
    );
    let records = receipt["physical_gi_sequence"]["records"]
        .as_array()
        .unwrap();
    assert_eq!(records.len(), 42);
    for row in records {
        let doing = row["doing"].as_i64().unwrap() as i32;
        let record = set.infantry_action(doing).unwrap();
        let words = &row["words_i32"];
        assert_eq!(
            record.start_frame,
            words[0].as_i64().unwrap() as i32,
            "Doing{doing}"
        );
        assert_eq!(
            record.frames_per_facing,
            words[1].as_i64().unwrap() as i32,
            "Doing{doing}"
        );
        assert_eq!(
            record.facings,
            words[2].as_i64().unwrap() as i32,
            "Doing{doing}"
        );
    }
    let mut compared = 0;
    for (group, count) in [
        ("physical_rows", 336),
        ("facing_rows", 40),
        ("scalar_rows", 136),
        ("default_rows", 4),
    ] {
        let rows = receipt[group].as_array().unwrap();
        assert_eq!(rows.len(), count, "{group}");
        for row in rows {
            let input = &row["input"];
            let doing = input["doing"].as_i64().unwrap() as i32;
            // Whole original default-action selection is a recorded premise
            // here; production drawing reads the live map through its Cell
            // query, while this comparison isolates the shared arithmetic.
            let selected = if doing == -1 {
                if row["before"]["cell_land_type"] == 2 && input["on_bridge"] == 0 {
                    16
                } else {
                    0
                }
            } else {
                doing
            };
            let mut record = *set.infantry_action(selected).unwrap();
            if let Some(words) = input["record_override"].as_array() {
                record.start_frame = words[0].as_i64().unwrap() as i32;
                record.frames_per_facing = words[1].as_i64().unwrap() as i32;
                record.facings = words[2].as_i64().unwrap() as i32;
            }
            let observed = row["native_observations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|event| event["kind"] == "selected_record")
                .unwrap();
            assert_eq!(
                record.start_frame,
                observed["start"].as_i64().unwrap() as i32
            );
            assert_eq!(
                record.frames_per_facing,
                observed["count"].as_i64().unwrap() as i32
            );
            assert_eq!(record.facings, observed["stride"].as_i64().unwrap() as i32);
            let facing = (input["facing_bam_u32"].as_u64().unwrap() >> 8) as u8;
            assert_eq!(
                resolve_shp_frame(&record, facing, input["stage"].as_i64().unwrap() as i32),
                row["output"]["frame_i32"].as_i64().unwrap() as i32,
                "{}",
                row["name"]
            );
            assert_eq!(row["rng_before"], row["rng_after"]);
            assert_eq!(row["rng_unchanged"], true);
            assert!(row["callback_events"].as_array().unwrap().is_empty());
            compared += 1;
        }
    }
    assert_eq!(compared, 516);
}

#[test]
fn invalid_walk_rate_does_not_disable_idle_or_air_steps() {
    let (mut actor, status) = gsi_13_06_active_shp_unit("DRON", LocomotorKind::Drive);
    actor.position.set_exact_z_leptons_for_test(Some(256));
    let due = |moving, rate, air, frame| {
        foot_body_frame_due(
            &actor,
            status,
            false,
            moving,
            FootBodyCadence {
                walk_rate: rate,
                idle_rate: 2,
            },
            false,
            false,
            air,
            None,
            frame,
            crate::sim::locomotor_lift_state::LocomotorLift::default(),
        )
    };
    assert!(!due(true, 0, 0, 2));
    assert!(due(false, 0, 0, 2));
    assert!(due(true, 0, 3, 3));
    assert!(!due(true, 0, 3, 2));
    assert!(due(true, -1, 0, i32::MIN as u32));
}

#[test]
fn unit_body_counter_matches_original_foot_cadence() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/unit_simple_deploy.json",
    ))
    .unwrap();
    use crate::sim::movement::locomotor::MovementLayer;

    let speed = Gsi1306Speed::new();
    for row in corpus["body_cadence"].as_array().unwrap() {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap_or(false);
        let integer =
            |key: &str, fallback: i32| input[key].as_i64().map_or(fallback, |value| value as i32);
        // The DeployToLand gate asks GetHeight (`0x004DA9CD`), which reads no
        // layer, so each row holds on the Ground layer too.
        for (voxel, layer) in [false, true].into_iter().flat_map(|voxel| {
            [MovementLayer::Air, MovementLayer::Ground].map(|layer| (voxel, layer))
        }) {
            let (mut entity, mut status) = gsi_13_06_active_shp_unit("DRON", LocomotorKind::Drive);
            entity.set_is_voxel_for_test(voxel);
            let mut body_frame_counter = crate::sim::animation::BodyFrameCounter::default();
            body_frame_counter.set_for_test(input["counter"].as_u64().unwrap_or(0) as u32);
            entity
                .foot_speed
                .set_speed_fraction(SimFixed::from_num(i32::from(flag("moving"))));
            entity
                .position
                .set_exact_z_leptons_for_test(Some(integer("height", 0)));
            entity.locomotor.as_mut().unwrap().set_layer_for_test(layer);
            if let Some(flags) = input["flags"].as_array() {
                entity.set_unit_simple_deploy_for_test(
                    flags[0].as_u64().unwrap() != 0,
                    flags[1].as_u64().unwrap() != 0,
                    flags[2].as_u64().unwrap() != 0,
                );
            }
            let mut lift = crate::sim::locomotor_lift_state::LocomotorLift::default();
            lift.set_swap_active_for_test(flag("locomotor_swap"));
            // BeingWarpedOut (`+0x270`) through a Temporal chain's head,
            // WarpingIn (`+0x271`) through the teleport's warp-in.
            if flag("warp_out") {
                entity.set_temporal_for_test(
                    &mut status,
                    crate::sim::temporal::TemporalState::warped_by_for_test(99),
                );
            }
            if flag("warp_in") {
                entity.install_teleport_state_for_test(Some(TeleportState::for_test(
                    TeleportPhase::ChronoDelay,
                    8,
                    8,
                    1,
                )));
            }
            tick_body_frame(
                &entity,
                status,
                flag("target"),
                &mut body_frame_counter,
                speed.rules(),
                FootBodyCadence {
                    walk_rate: integer("walk_rate", 1),
                    idle_rate: integer("idle_rate", 0),
                },
                flag("hover_attack"),
                flag("deploy_to_land"),
                0,
                None,
                integer("frame", 0) as u32,
                lift,
            );
            assert_eq!(
                u64::from(body_frame_counter.get()),
                row["counter"].as_u64().unwrap(),
                "{input}, voxel={voxel}, {layer:?}"
            );
        }
    }
}

#[test]
fn foot_body_counter_matches_original_concrete_classes() {
    use crate::map::entities::EntityCategory;
    use crate::sim::movement::locomotion::piggyback::{LocomotorRuntimePayload, WalkRuntime};

    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/unit_simple_deploy.json",
    ))
    .unwrap();
    let rows = corpus["foot_class_cadence"].as_array().unwrap();
    assert_eq!(rows.len(), 22);
    let speed = Gsi1306Speed::new();
    for row in rows {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap_or(false);
        let integer =
            |key: &str, fallback: i32| input[key].as_i64().map_or(fallback, |value| value as i32);
        let (mut entity, mut status) = match input["category"].as_str().unwrap() {
            "unit" => {
                let (mut entity, status) = gsi_13_06_active_shp_unit("DRON", LocomotorKind::Drive);
                entity.foot_speed.set_speed_fraction(SIM_ZERO);
                entity.set_unit_simple_deploy_for_test(flag("deployed"), false, false);
                (entity, status)
            }
            category => {
                let (category, type_name, kind) = match category {
                    "aircraft" => (EntityCategory::Aircraft, "SPYP", LocomotorKind::Fly),
                    "infantry" => (EntityCategory::Infantry, "E1", LocomotorKind::Walk),
                    _ => unreachable!("original concrete Foot control"),
                };
                let mut entity = GameEntity::test_default_of_category(
                    23_001, type_name, "Soviet", 5, 5, category,
                );
                let mut status = crate::sim::entity_store::HotStatus::default();
                status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
                let mut loco = LocomotorState::for_test_kind(kind);
                match kind {
                    LocomotorKind::Fly => {
                        loco.fly_runtime_mut().unwrap().set_current_speed_for_test(
                            SimFixed::from_bits(integer("current_speed_q16", 0)),
                        )
                    }
                    LocomotorKind::Walk => {
                        let v = input["head"].as_array().unwrap();
                        let head = DriveCoord {
                            x: v[0].as_i64().unwrap() as i32,
                            y: v[1].as_i64().unwrap() as i32,
                            z: v[2].as_i64().unwrap() as i32,
                        };
                        loco.set_runtime_payload_for_test(LocomotorRuntimePayload::Walk(
                            WalkRuntime::for_test(
                                (head != DriveCoord { x: 0, y: 0, z: 0 }).then_some(head),
                                None,
                                flag("moving"),
                                false,
                            ),
                        ));
                        entity
                            .foot_speed
                            .set_speed_fraction(SimFixed::from_bits(integer(
                                "speed_fraction_q16",
                                0,
                            )));
                    }
                    _ => unreachable!(),
                }
                entity.locomotor = Some(loco);
                (entity, status)
            }
        };
        let mut body_frame_counter = crate::sim::animation::BodyFrameCounter::default();
        body_frame_counter.set_for_test(integer("counter", 0) as u32);
        let mut lift = crate::sim::locomotor_lift_state::LocomotorLift::default();
        lift.set_swap_active_for_test(flag("locomotor_swap"));
        if flag("warp_out") {
            entity.set_temporal_for_test(
                &mut status,
                crate::sim::temporal::TemporalState::warped_by_for_test(99),
            );
        }
        if flag("warp_in") {
            entity.install_teleport_state_for_test(Some(TeleportState::for_test(
                TeleportPhase::ChronoDelay,
                8,
                8,
                1,
            )));
        }
        tick_body_frame(
            &entity,
            status,
            flag("target"),
            &mut body_frame_counter,
            speed.rules(),
            FootBodyCadence {
                walk_rate: integer("walk_rate", 1),
                idle_rate: integer("idle_rate", 0),
            },
            flag("hover_attack"),
            flag("deploy_to_land"),
            0,
            None,
            integer("frame", 0) as u32,
            lift,
        );
        assert_eq!(
            u64::from(body_frame_counter.get()),
            row["counter"].as_u64().unwrap(),
            "{input}"
        );
        for stream in ["main", "scenario", "mapgen"] {
            assert_eq!(row["invariants"]["rng_unchanged"][stream], true, "{input}");
        }
        if !entity.category().is_unit() {
            assert_eq!(row["observed"]["unit_deployed_calls"], 0, "{input}");
        }
    }
}
