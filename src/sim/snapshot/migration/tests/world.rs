//! Saved objects, Houses and whole player saves from older writers.

use super::*;

/// The frozen save at `path`, converted and decoded.
fn frozen_world(path: &'static str) -> GameSnapshot {
    let mut save = crate::sim::snapshot::storage::decode(crate::test_fixture::bytes(path)).unwrap();
    migrate(&mut save).unwrap();
    save_codec::deserialize(&save).unwrap()
}

/// No wave recorded the weapon slot that fired it up to v0.4.4. The frozen
/// saves of that time hold no wave, so one is added to them.
#[test]
fn an_older_wave_converts_without_its_weapon_slot() {
    use crate::sim::projectile::ProjectileCoord;
    use crate::sim::wave::{Wave, WaveRecordedCell};

    crate::test_fixture::on_game_stack(|| {
        for (fixture, layout) in [
            (
                "tools/save_compatibility/fixtures/v0.3.8.sav",
                V0_3_8_AND_0_3_9,
            ),
            (
                "tools/save_compatibility/fixtures/storms-272bc4f52.sav",
                V0_4_4,
            ),
        ] {
            let mut snapshot = frozen_world(fixture);
            let id = 0x00F0_0000;
            let coord = |x, y| ProjectileCoord { x, y, z: 0 };
            let mut wave = Wave::new(0, coord(2_688, 2_944), coord(3_712, 2_944));
            wave.replace_recorded_cells(vec![WaveRecordedCell::real(11, 11)]);
            snapshot.sim.waves_mut_for_test().spawn(id, wave);

            let missing: &[(_, &[_])] = &[("Wave", &["emitting_weapon_index"])];
            let mut save = snapshot
                .serialize_previous_for_test(layout, missing)
                .unwrap()
                .expect("an older layout");
            migrate(&mut save).unwrap_or_else(|error| panic!("{fixture}: {error}"));
            let converted = GameSnapshot::load_with_resources(&save).unwrap();
            let waves: Vec<_> = converted.sim.waves().iter().collect();
            assert_eq!(waves.len(), 1, "{fixture}");
            assert_eq!(waves[0].1.emitting_weapon_index(), None, "{fixture}");
            assert!(
                waves.into_iter().eq(snapshot.sim.waves().iter()),
                "{fixture}"
            );
        }
    });
}

/// `[ShieldTypes]` had no idle animations or transfer rules before the shield
/// writer. The frozen saves of that time hold no shield type, so one is added
/// to them.
#[test]
fn an_older_shield_type_converts_with_phobos_idle_and_transfer_defaults() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::phobos_shields::IdleAnimAction;
    use crate::rules::ruleset::RuleSet;

    crate::test_fixture::on_game_stack(|| {
        let layers = RulesLayerStack::new(IniFile::from_str(
            "[ShieldTypes]\n0=S\n[S]\nStrength=100\nArmor=steel\nPips.Background=PIPS\n",
        ));
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        for (fixture, layout) in [
            (
                "tools/save_compatibility/fixtures/main-f5624a8ba.sav",
                PHOBOS_OBJECT_STATE,
            ),
            (
                "tools/save_compatibility/fixtures/bot-seats-05756bb86.sav",
                BOT_SEATS,
            ),
        ] {
            let mut snapshot = frozen_world(fixture);
            *snapshot
                .scenario_resources
                .as_mut()
                .expect("the frozen save holds its rules")
                .test_processed_rules_mut() = layers.process().unwrap();

            let missing: &[(_, &[_])] = &[(
                "ShieldType",
                &[
                    "idle_anim",
                    "idle_anim_yellow",
                    "idle_anim_red",
                    "idle_anim_damaged",
                    "idle_anim_damaged_yellow",
                    "idle_anim_damaged_red",
                    "idle_anim_offline_action",
                    "idle_anim_temporal_action",
                    "allow_transfer",
                    "allow_transfer_convert",
                ],
            )];
            let mut save = snapshot
                .serialize_previous_for_test(layout, missing)
                .unwrap()
                .expect("an older layout");
            migrate(&mut save).unwrap_or_else(|error| panic!("{fixture}: {error}"));
            let converted = GameSnapshot::load_with_resources(&save).unwrap();
            let resources = converted.scenario_resources.as_ref().unwrap();
            let converted = RuleSet::from_processed_rules(resources.processed_rules()).unwrap();
            let shield = converted.shield_type("S").expect("the saved shield type");
            assert_eq!(Some(shield), rules.shield_type("S"), "{fixture}");
            assert_eq!(shield.idle_anim(1.0, 0.5, 0.25), None, "{fixture}");
            assert_eq!(shield.idle_anim_offline_action(), IdleAnimAction::HIDES);
            assert_eq!(shield.idle_anim_temporal_action(), IdleAnimAction::HIDES);
        }
    });
}

/// Jumpjets had no climb, crash or layer keys before the jumpjet-climb writer.
/// The frozen saves of that time hold no jumpjet, so one is added to them.
#[test]
fn an_older_jumpjet_converts_with_the_stock_climb_and_crash() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;

    crate::test_fixture::on_game_stack(|| {
        for (fixture, layout) in [
            (
                "tools/save_compatibility/fixtures/v0.3.8.sav",
                V0_3_8_AND_0_3_9,
            ),
            (
                "tools/save_compatibility/fixtures/storms-272bc4f52.sav",
                V0_4_4,
            ),
            (
                "tools/save_compatibility/fixtures/main-2eb13ccd5f.sav",
                CUSTOM_INSIGNIA,
            ),
        ] {
            let mut snapshot = frozen_world(fixture);
            let id = 0x00F0_0000;
            let mut jumpjet = GameEntity::test_default(id, "DISK", "Americans", 5, 5);
            jumpjet.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Jumpjet));
            snapshot.sim.entities_mut_for_test().insert(jumpjet);

            let missing: &[(_, &[_])] = &[(
                "JumpjetFlightParams",
                &[
                    "climb_ignore_building",
                    "rotate_on_crash",
                    "allow_layer_deviation",
                    "crash_rot",
                ],
            )];
            let mut save = snapshot
                .serialize_previous_for_test(layout, missing)
                .unwrap()
                .expect("an older layout");
            migrate(&mut save).unwrap_or_else(|error| panic!("{fixture}: {error}"));
            let converted = GameSnapshot::load_with_resources(&save).unwrap();
            let params = |world: &GameSnapshot| {
                let entity = world.sim.entities().get(id).expect("the saved jumpjet");
                let locomotor = entity.locomotor.as_ref().unwrap();
                locomotor.jumpjet_runtime().unwrap().params()
            };
            assert_eq!(params(&converted), params(&snapshot), "{fixture}");
        }
    });
}

#[test]
fn old_tunnel_cursor_may_wait_at_the_exit_but_not_pass_it() {
    use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_loader_clear_cell};
    use crate::map::tube_facts::{TubeFact, TubeId};
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;

    let terrain = ResolvedTerrainGrid::from_cells_with_tubes(
        2,
        1,
        vec![test_loader_clear_cell(0, 0), test_loader_clear_cell(1, 0)],
        vec![TubeFact::explicit((0, 0), (1, 0), 2, vec![2])],
    )
    .capture_saved_template()
    .unwrap();
    let target = DriveCoord::cell(1, 0, 0);
    let state = |id, cursor| LowBridgeTubeMovementState::for_test(TubeId(id), cursor, target);
    assert!(valid_old_transit(state(0, 1), &terrain));
    assert!(!valid_old_transit(state(0, 2), &terrain));
    assert!(!valid_old_transit(state(1, 0), &terrain));
}

#[test]
fn named_conversion_keeps_bytes_after_the_snapshot() {
    crate::test_fixture::on_game_stack(|| {
        let mut source =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/main-5c39b4800.sav")
                .to_vec();
        // This writer kept the managers in the envelope, so its own bytes end with
        // the snapshot.
        let tail = b"state the runtime resets when a player loads";
        source.extend_from_slice(tail);
        let converted = migrate_named(source, "converted").unwrap();
        let header = GameSnapshot::read_metadata(&converted).unwrap();
        assert_eq!(header.layout, CURRENT);
        assert_eq!(header.description, "converted");
        assert_eq!(header.build_version, crate::util::version::GAME_VERSION);
        let (_, remainder) =
            save_codec::deserialize_with_remainder::<GameSnapshot>(&converted).unwrap();
        assert_eq!(remainder, tail);
    });
}

#[test]
fn older_bombs_keep_first_word_sight_and_start_with_empty_extra_words() {
    use crate::sim::bomb::Bomb;
    use crate::sim::world::Simulation;

    let mut sim = Simulation::with_seed(1);
    let mut bomb = Bomb::planted(
        5,
        sim.intern("Russians"),
        10,
        100,
        Some("CrazyIvanBombTick".into()),
        Some(sim.intern("IvanBomber")),
        true,
    );
    let first = (1 << 63) | 1;
    bomb.refresh_visibility(&[first, 2, 4]);
    let previous = previous_layout(0xFA17_197B).unwrap();
    let old = save_codec::serialize_previous(&bomb, &previous).unwrap();
    let mut missing = Vec::new();
    let (restored, rest): (Bomb, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].1, &[0; 8]);
    assert_eq!(restored.visibility_word(0), first);
    assert_eq!(restored.visibility_word(1), 0);
    assert_eq!(restored.visibility_word(2), 0);
    bomb.refresh_visibility(&[first]);
    assert_eq!(restored, bomb);
}

#[test]
fn mind_control_threat_delay_converts_zero_for_older_writers() {
    use crate::sim::capture_manager::MindControlLink;

    let previous = previous_layout(PHOBOS_JUMPJET_OVERRIDES).expect("the jumpjet writer");
    let link = MindControlLink::default();
    let old = save_codec::serialize_previous(&link, &previous).unwrap();
    let current = save_codec::serialize(&link).unwrap();
    assert_eq!(current.len(), old.len() + 4 + 1);
    let mut missing = Vec::new();
    let (restored, rest): (MindControlLink, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 2);
    assert_eq!(missing[0].1, &[0, 0, 0, 0]);
    assert_eq!(missing[1].1, &[0]);
    assert_eq!(restored, MindControlLink::default());

    crate::test_fixture::on_game_stack(|| {
        let mut bytes =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/kratos-anim-damage.sav")
                .to_vec();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        GameSnapshot::load_with_resources(&bytes).unwrap();
    });
}

#[test]
fn terrain_radar_color_converts_with_empty_commander_team_state() {
    use crate::sim::commander_state::{CommanderState, TeamCoordState};

    let previous =
        previous_layout(PHOBOS_TERRAIN_RADAR_COLOR).expect("the terrain-radar-color writer");
    let empty = CommanderState::default();
    let old = save_codec::serialize_previous(&empty, &previous).unwrap();
    // Compare the two adjacent writers directly. Later army fields add
    // bytes inside the commander, before the two absent team options.
    let team = previous_layout(VERA_TEAM_COMMAND).unwrap();
    let with_team = save_codec::serialize_previous(&empty, &team).unwrap();
    assert_eq!(with_team, [old.as_slice(), &[0, 0]].concat());
    let mut missing = Vec::new();
    let (restored, rest): (CommanderState, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(missing.ends_with(&[(old.len(), &[0, 0][..]), (old.len(), &[0][..])]));
    assert_eq!(restored.team, TeamCoordState::default());
    assert_eq!(restored, empty);
    let mut converted = old;
    for &(at, bytes) in missing.iter().rev() {
        converted.splice(at..at, bytes.iter().copied());
    }
    assert_eq!(converted, save_codec::serialize(&empty).unwrap());

    crate::test_fixture::on_game_stack(|| {
        let mut bytes = crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/phobos-terrain-radar-color.sav",
        )
        .to_vec();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        GameSnapshot::load_with_resources(&bytes).unwrap();
    });
}

#[test]
fn team_command_converts_with_zero_drop_pod_start_frame() {
    use vera20k_sim_world::sim::superweapon::DropPodFlight;

    let previous = previous_layout(VERA_TEAM_COMMAND).expect("the team-command writer");
    let pod = DropPodFlight::default();
    let old = save_codec::serialize_previous(&pod, &previous).unwrap();
    let current = save_codec::serialize(&pod).unwrap();
    assert_eq!(current.len(), old.len() + 4);
    let mut missing = Vec::new();
    let (restored, rest): (DropPodFlight, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].1, &[0, 0, 0, 0]);
    assert_eq!(restored, DropPodFlight::default());

    crate::test_fixture::on_game_stack(|| {
        let mut bytes =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/vera-team-command.sav")
                .to_vec();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        GameSnapshot::load_with_resources(&bytes).unwrap();
    });
}

#[test]
fn saved_cells_keep_overlay_ids_above_a_byte() {
    use crate::sim::intern::InternedId;
    use crate::sim::overlay_grid::OverlayCell;

    let one_byte = previous_layout(PHOBOS_FACTORY_RESTRICTIONS).unwrap();
    let cell = |id| OverlayCell {
        overlay_id: id,
        overlay_data: 7,
        wall_owner: Some(InternedId::default()),
        rubble_building_type: None,
    };

    for id in [None, Some(0), Some(254), Some(255), Some(300), Some(0xFFFE)] {
        let saved = save_codec::serialize(&cell(id)).unwrap();
        assert_eq!(
            save_codec::deserialize::<OverlayCell>(&saved).unwrap(),
            cell(id),
            "id {id:?} round trip"
        );
    }
    assert!(
        save_codec::serialize(&cell(Some(crate::rules::overlay_types::NO_OVERLAY_ID))).is_err(),
        "the no-overlay sentinel is not a stored id"
    );

    // A writer that stored one byte converts by gaining one zero high byte:
    // its ids are 0..=254, so the high byte is always the same.
    for id in [None, Some(0), Some(254)] {
        let old = save_codec::serialize_previous(&cell(id), &one_byte).unwrap();
        let current = save_codec::serialize(&cell(id)).unwrap();
        assert_eq!(current.len(), old.len() + 1, "one high byte for {id:?}");
        let mut missing = Vec::new();
        let (decoded, rest) =
            save_codec::deserialize_previous::<OverlayCell>(&old, one_byte, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(decoded, cell(id), "converted id {id:?}");
        assert_eq!(missing.len(), 1, "the high byte reads as zero for {id:?}");
    }
}

#[test]
fn chrono_teleport_saves_keep_their_orders_and_cannot_claim_plan_orders() {
    use crate::sim::ext_state::order_types::{OrderCommand, PendingOrder, WaypointCommand};

    let previous = previous_layout(PHOBOS_CHRONO_TELEPORT).expect("the chrono-teleport writer");
    let order = |command| PendingOrder {
        house: 1,
        frame: 30,
        command,
        units: vec![7],
    };
    // The last tag that writer had still reads with its payload.
    let taken = order(OrderCommand::TakeProduct(3));
    let bytes = save_codec::serialize(&taken).unwrap();
    let (read, tail) =
        save_codec::deserialize_previous::<PendingOrder>(&bytes, previous, &mut Vec::new())
            .unwrap();
    assert_eq!(read, taken);
    assert!(tail.is_empty());
    for command in [
        OrderCommand::PlanWaypoint(WaypointCommand::Move(4, 5)),
        OrderCommand::PlanConnectCell(4, 5),
        OrderCommand::PlanConnectObject(9),
        OrderCommand::PlanCommit,
    ] {
        let bytes = save_codec::serialize(&order(command)).unwrap();
        assert!(
            save_codec::deserialize_previous::<PendingOrder>(&bytes, previous, &mut Vec::new())
                .is_err()
        );
    }
    crate::test_fixture::on_game_stack(|| {
        let mut bytes = crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/phobos-chrono-teleport.sav",
        )
        .to_vec();
        let original = bytes.clone();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        // This writer's overlay high byte and terrain radar defaults sit
        // inside the converted world, so the body grows by their bytes;
        // every other byte the chrono save played stays where it was, and
        // the conversion still restores its world.
        assert!(bytes.len() > original.len());
        GameSnapshot::load_with_resources(&bytes).unwrap();
    });
}

#[test]
fn wide_overlay_ids_converts_with_empty_held_routines_and_round_trips() {
    use crate::sim::ext_state::ModuleSource;
    use crate::sim::ext_state::held::ActionHeld;
    use crate::sim::ext_state::routines::{
        HeldRoutine, RoutineKind, RoutineLastGoal, RoutineParams, RoutinePhase, RoutineStage,
    };

    let previous = previous_layout(OVERLAY_IDS_ABOVE_A_BYTE).expect("the overlay-id writer");
    let empty = ActionHeld::default();
    let old = save_codec::serialize_previous(&empty, &previous).unwrap();
    let current = save_codec::serialize(&empty).unwrap();
    assert_eq!(current.len(), old.len() + EMPTY_MAP.len());
    let mut missing = Vec::new();
    let (restored, rest): (ActionHeld, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].1, EMPTY_MAP);
    assert_eq!(restored, empty);

    // Non-empty attached routine survives full current-layout round-trip.
    let mut with_routine = ActionHeld::default();
    let mut routine = HeldRoutine::new(
        RoutineKind::Kite,
        ModuleSource::Bot(1),
        2,
        RoutineParams {
            health_floor: 300,
            standoff_cells: 4,
            radius_cells: 10,
            hold_frames: 15,
        },
        RoutinePhase {
            stage: RoutineStage::Reload,
            wait: 7,
            target: Some(99),
            post: Some((12, 14)),
            wave: 3,
            last_goal: Some(RoutineLastGoal::Attack(99)),
            last_cell: Some((10, 10)),
            stalls: 2,
            last_ammo: 4,
        },
    );
    routine.refusals = 1;
    assert!(with_routine.attach_routine(42, routine));
    let encoded = save_codec::serialize(&with_routine).unwrap();
    let decoded: ActionHeld = save_codec::deserialize(&encoded).unwrap();
    assert_eq!(decoded, with_routine);

    crate::test_fixture::on_game_stack(|| {
        let mut bytes =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/wide-overlay-ids.sav")
                .to_vec();
        let original_len = bytes.len();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        // Five empty lengths for attached routines, warhead animations,
        // additional planning charges, the start of the match's replay and
        // charges planted on ice. This fixture has no shots in flight.
        // Add the radar color's four Option fields over its saved terrain types and cells,
        // the twelve absent Option fields of a saved processed type's DropPod
        // overrides, the four-byte parasite default read state and the
        // nine-byte jumpjet override default read state on that type, the
        // six-byte unreached Phobos InitialStrength pass state on that type,
        // the two zeroed parasite rules scalars, and the one-byte `None` tags for
        // that type's detached anim report and selection priority, the
        // empty dropship loadouts with the map's three absent dropship keys,
        // and that type's MultiWeapon default flag, absent SelectCount,
        // three empty vectors (IsSecondary, base/elite Burst.FLH), and its
        // absent Phobos infantry prone/deployed FLH table, plus its
        // PhobosWeaponSelection defaults (13 four-byte IDs, five empty vectors,
        // four absent option tags, three flags and two four-byte NoAmmo values),
        // ReadMultiWeapon flag, two empty voice tables, and the type
        // reference's three unset warp weapon IDs and UseDistanceAsDamage flag,
        // four Autofire/RevengeWeapon references defaulting off, to no weapon
        // and to no AffectsHouse override, and the
        // empty transport reloader passenger list, the empty Kratos AE type
        // catalog's `Some` tag and constructor value, the empty build-version
        // string added to the snapshot header, the House's Phobos limbo
        // plants, limbo-delivery buildings, shot counts, suspended EMPulse
        // entries and AI superweapon timer, the Phobos superweapon metadata
        // constructor defaults, a House with no computer in a player's place,
        // no player sign and Computer Takeover off, and the one-byte `None`
        // tag for the absent saved LaserTrail payload.
        // The terrain has no explicit spans and the occupation grid has
        // no elevated cells. This fixture has no live bridge runtime.
        // Its building upgrade state predates the Phobos host list and owner
        // filter, so it gains empty legacy host and host list strings plus
        // false hosts_explicit and owner defaulting to OWNER. The processed
        // type also gains two absent Phobos SpyEffect superweapon references.
        let loadouts = crate::sim::dropship_loadout::DropshipLoadouts::default();
        assert_eq!(
            bytes.len(),
            original_len
                + 5 * EMPTY_MAP.len()
                + 9
                + 12
                + PARASITE_DEFAULT_READ.len()
                + JUMPJET_DEFAULT_READ.len()
                + PHOBOS_INITIAL_STRENGTH_DEFAULT_READ.len()
                + 2
                + 2 * NONE_OPTION.len()
                + save_codec::serialize(&loadouts).unwrap().len()
                + 3 * NONE_OPTION.len()
                + 1
                + NONE_OPTION.len()
                + 3 * EMPTY_MAP.len()
                + 13 * 4
                + 5 * EMPTY_MAP.len()
                + 4 * NONE_OPTION.len()
                + 3
                + 2 * 4
                + 1
                + 2 * EMPTY_MAP.len()
                + 3 * NONE_OPTION.len()
                + 1
                + 8
                + KRATOS_AE_CATALOG_DEFAULT.len()
                + 5 * EMPTY_MAP.len()
                + PHOBOS_SUPER_WEAPON_METADATA_DEFAULT.len()
                + NONE_OPTION.len()
                + EMPTY_MAP.len()
                + 1
                + EMPTY_MAP.len()
                + NONE_OPTION.len()
                + 4
                + NONE_OPTION.len()
                + NONE_OPTION.len()
                + EMPTY_MAP.len()
                + 2 * EMPTY_MAP.len()
                + 2
                + 2 * NONE_OPTION.len()
        );
        let restored = GameSnapshot::load_with_resources(&bytes).unwrap();
        assert!(restored.sim.bridge_state().is_none());
        assert!(
            restored
                .sim
                .resolved_terrain()
                .is_none_or(|t| t.bridge_spans().is_none())
        );
    });
}

#[test]
fn ai_building_queue_saves_keep_the_old_tags_and_cannot_claim_new_orders() {
    use crate::sim::command::{Command, ProductionEvent};
    use crate::sim::production::ProductionCategory;
    use crate::sim::snapshot::SavedCameoId;

    let previous = previous_layout(AI_BUILDING_QUEUE).unwrap();
    let id = crate::sim::intern::InternedId::default();
    for cameo in [SavedCameoId::Object(id), SavedCameoId::SuperWeapon(id)] {
        let bytes = save_codec::serialize(&cameo).unwrap();
        let (read, tail) =
            save_codec::deserialize_previous::<SavedCameoId>(&bytes, previous, &mut Vec::new())
                .unwrap();
        assert_eq!(read, cameo);
        assert!(tail.is_empty());
    }
    let category = ProductionCategory::Vehicle;
    let typed = SavedCameoId::ClassifiedObject(category.build_type(id));
    let order = Command::CameoAtFactory {
        type_id: id,
        category,
        event: ProductionEvent::Produce,
        scope_buildings: vec![5],
        repeat: false,
    };
    let bytes = save_codec::serialize(&typed).unwrap();
    assert!(
        save_codec::deserialize_previous::<SavedCameoId>(&bytes, previous, &mut Vec::new(),)
            .is_err()
    );
    let bytes = save_codec::serialize(&order).unwrap();
    assert!(
        save_codec::deserialize_previous::<Command>(&bytes, previous, &mut Vec::new(),).is_err()
    );
    crate::test_fixture::on_game_stack(|| {
        let mut bytes =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/ai-building-queue.sav")
                .to_vec();
        migrate(&mut bytes).unwrap();
        let header = GameSnapshot::read_header(&bytes).unwrap();
        assert_eq!(header.layout, CURRENT);
        GameSnapshot::load_with_resources(&bytes).unwrap();
    });
}

#[test]
fn the_ai_queue_writer_converts_with_zero_grinder_weapon_state() {
    // The runtime owns GrindingWeaponState; its wire shape is the two
    // serialized fields a previous layout has to fill.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    struct GrindingWeaponStateProbe {
        last_fired_frame: i64,
        accumulated_credits: i32,
    }

    let previous = previous_layout(AI_BUILDING_QUEUE).expect("the AI-queue writer");
    assert_eq!(
        save_codec::serialize(&GrindingWeaponStateProbe::default()).unwrap(),
        GRINDING_WEAPON_ZERO
    );

    let state = GrindingWeaponStateProbe {
        last_fired_frame: 100,
        accumulated_credits: 50,
    };
    assert_eq!(
        save_codec::serialize(&state).unwrap(),
        [100, 0, 0, 0, 0, 0, 0, 0, 50, 0, 0, 0]
    );
    assert!(lacks(&previous, "BuildingPart", "grinding_weapon"));
    assert_eq!(fill(&previous, "BuildingPart", "grinding_weapon"), None);
}

#[test]
fn old_path_batches_keep_their_turns_and_start_without_corridor_orders() {
    use crate::sim::movement::path_batch::PathBatch;

    // The frozen skirmish can have no batch. Exercise a present one
    // with a following field so a misplaced fill cannot pass unnoticed.
    let batch = (Some(PathBatch::default()), 729_u64);
    let current = save_codec::serialize(&batch).unwrap();
    for (writer, fields) in [(PHOBOS_DEPLOY_DIRECTION, 5), (ASTAR_CORRIDOR, 3)] {
        let previous = previous_layout(writer).unwrap();
        let old = save_codec::serialize_previous(&batch, &previous).unwrap();
        assert_eq!(current.len(), old.len() + fields * EMPTY_MAP.len());
        let mut missing = Vec::new();
        let (resumed, rest): ((Option<PathBatch>, u64), _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(missing.len(), fields);
        assert!(missing.iter().all(|&(_, bytes)| bytes == EMPTY_MAP));
        assert_eq!(save_codec::serialize(&resumed).unwrap(), current);
    }
}

#[test]
fn an_older_world_converts_projectile_fields_to_stock_defaults() {
    let previous = previous_layout(PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE).unwrap();

    let policy = crate::sim::projectile::ProjectileCollisionPolicy::NONE;
    let old = save_codec::serialize_previous(&policy, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (crate::sim::projectile::ProjectileCollisionPolicy, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(decoded.gravity, None);

    let payload = crate::sim::projectile::ProjectilePayload::new(
        1,
        crate::sim::intern::InternedId::default(),
        None,
        false,
    );
    let old = save_codec::serialize_previous(&payload, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (crate::sim::projectile::ProjectilePayload, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(
        decoded.firepower_multiplier(),
        crate::util::native_x87::NativeF64Bits::ONE
    );
}

/// v0.4.7 writes the AlternateFLH layout, and its games hold random-map
/// derelicts and Brutal VERA commander orders, as can a game saved by
/// #5764's radiation writer. A world holding either, stored as each of
/// those writers stored it, converts and loads with it intact.
#[test]
fn alternate_flh_and_radiation_saves_with_derelicts_and_commander_orders_convert() {
    fn holds_commander_order(snapshot: &GameSnapshot) -> bool {
        snapshot.sim.has_commander_ordered_factory()
    }
    fn holds_derelict(snapshot: &GameSnapshot) -> bool {
        snapshot.sim.has_derelict_building()
    }
    fn keep(_: &mut GameSnapshot) {}
    // The commander world's one building, its war factory, left derelict
    // as a random map leaves an offline building.
    fn make_derelict(snapshot: &mut GameSnapshot) {
        snapshot.sim.mark_first_structure_derelict_for_test();
    }
    type Check = fn(&GameSnapshot) -> bool;
    type Edit = fn(&mut GameSnapshot);
    crate::test_fixture::on_game_stack(|| {
        for (fixture, edit, holds) in [
            (
                "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
                keep as Edit,
                holds_commander_order as Check,
            ),
            (
                "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
                make_derelict,
                holds_derelict,
            ),
        ] {
            let mut current =
                crate::sim::snapshot::storage::decode(crate::test_fixture::bytes(fixture)).unwrap();
            migrate(&mut current).unwrap();
            let mut snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
            edit(&mut snapshot);
            assert!(holds(&snapshot), "{fixture}");
            for layout in [
                PHOBOS_ALTERNATE_FLH,
                RADIATION_SITE_IDS,
                ADAPTIVE_COMMANDER,
                AI_BUILDING_QUEUE,
            ] {
                let previous = previous_layout(layout).unwrap();
                let mut old = save_codec::serialize_previous(&snapshot, &previous).unwrap();
                let preamble = save_codec::serialize(&GameSnapshotPreamble {
                    product_magic: SNAPSHOT_PRODUCT_MAGIC,
                    envelope_version: SNAPSHOT_ENVELOPE_VERSION,
                    layout,
                })
                .unwrap();
                old[..preamble.len()].copy_from_slice(&preamble);
                migrate(&mut old)
                    .unwrap_or_else(|error| panic!("{fixture} from {layout:#X}: {error}"));
                let converted = GameSnapshot::load_with_resources(&old).unwrap();
                assert!(holds(&converted), "{fixture} from {layout:#X}");
            }
        }
    });
}

/// These writers kept the manager records in the envelope and knew
/// `WeaponSlot::BunkerAir`, and the threat-delay one stored the frame it is
/// named for. Reading one of them as an older writer goes wrong only where the
/// world holds an object, which none of their frozen skirmish saves does. A
/// world with a manager owner, its victim and a building about to fire its
/// bunker's air weapon converts from each whole, as from v0.4.8's and v0.5.0's
/// layouts on either side.
///
/// This writes and reads each layout with the same history entry, so it does
/// not prove that the entry says what the real writer stored. The frozen
/// `v0.4.9-units` save, which that release wrote, does so for its layout.
#[test]
fn worlds_with_objects_convert_from_the_writers_that_kept_managers_in_the_envelope() {
    use crate::sim::combat::combat_weapon::WeaponSlot;
    use crate::sim::snapshot_restore::{
        add_legacy_test_entity_for_test, seed_legacy_manager_entity_for_test,
    };
    use crate::sim::world::DelayedFire;

    const V0_4_8: u32 = PHOBOS_ORE_SPAWNERS;
    const V0_4_9: u32 = PHOBOS_TIMER_BLINK_COLOR;
    crate::test_fixture::on_game_stack(|| {
        let mut current = crate::sim::snapshot::storage::decode(crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
        ))
        .unwrap();
        migrate(&mut current).unwrap();
        let mut snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
        let (factory, _) = snapshot.sim.entities().iter_sorted().next().unwrap();
        let owner = seed_legacy_manager_entity_for_test(&mut snapshot.sim);
        let victim = add_legacy_test_entity_for_test(&mut snapshot.sim, false);
        snapshot
            .sim
            .entity_mut_for_test(factory)
            .unwrap()
            .building
            .pending_building_fire
            .arm(9, DelayedFire::Weapon(WeaponSlot::BunkerAir));
        snapshot.manager_stores = ManagerStores::capture(&snapshot.sim);
        assert!(
            snapshot
                .manager_stores
                .capture_managers()
                .contains_key(&owner)
        );

        for layout in [
            V0_4_8,
            PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES,
            PHOBOS_SIDEBAR_COLLAPSE,
            PHOBOS_SHIELDS,
            PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE,
            V0_4_9,
            V0_5_0,
            PHOBOS_MIND_CONTROL_THREAT_DELAY,
        ] {
            // Only the last of them stored the frame.
            let threat_frame = if layout == PHOBOS_MIND_CONTROL_THREAT_DELAY {
                4321
            } else {
                0
            };
            snapshot
                .sim
                .entity_mut_for_test(victim)
                .unwrap()
                .seldom
                .mind_control
                .capture(owner, threat_frame);
            let expected = save_codec::serialize(&snapshot).unwrap();

            let previous = previous_layout(layout).unwrap();
            let mut converted = save_codec::serialize_previous(&snapshot, &previous)
                .unwrap_or_else(|error| panic!("writing {layout:#010X}: {error}"));
            let preamble = save_codec::serialize(&GameSnapshotPreamble {
                product_magic: SNAPSHOT_PRODUCT_MAGIC,
                envelope_version: SNAPSHOT_ENVELOPE_VERSION,
                layout,
            })
            .unwrap();
            converted[..preamble.len()].copy_from_slice(&preamble);
            migrate(&mut converted).unwrap_or_else(|error| panic!("{layout:#010X}: {error}"));
            assert!(converted == expected, "{layout:#010X} changed the world");

            let restored = GameSnapshot::load(&converted).unwrap().sim;
            let object = |id| restored.entities().get(id).unwrap();
            assert_eq!(
                object(owner).capture_manager(),
                snapshot.manager_stores.capture_managers().get(&owner),
                "{layout:#010X}"
            );
            assert_eq!(object(victim).seldom.mind_control.controller(), Some(owner));
            assert_eq!(
                object(victim).seldom.mind_control.controlled_threat_frame(),
                threat_frame
            );
            let fire = object(factory)
                .building
                .pending_building_fire
                .pending()
                .unwrap();
            assert_eq!(fire.fire(), DelayedFire::Weapon(WeaponSlot::BunkerAir));
        }
    });
}

/// #5835 gave every anim an invoker and its House, which no older writer
/// stored. A world holding an anim in flight, stored as the AlternateFLH,
/// airstrike-marker and radiation writers stored it, converts with that
/// anim whole and no invoker.
#[test]
fn an_anim_in_flight_converts_without_an_invoker() {
    use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};

    crate::test_fixture::on_game_stack(|| {
        let fixture = "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav";
        let mut current =
            crate::sim::snapshot::storage::decode(crate::test_fixture::bytes(fixture)).unwrap();
        migrate(&mut current).unwrap();
        let mut snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
        let id = 0x00F0_0000;
        let type_id = snapshot.sim.intern("TESTANIM");
        let anim = AnimObject::new_unattached_for_test(
            id,
            0x00F0_0000,
            type_id,
            AnimWorldCoord {
                x: 2_688,
                y: 2_944,
                z: 0,
            },
            AnimRuntime {
                current_frame: 3,
                frame_step: 1,
                delay_remaining: 0,
                rate_reload: 2,
                frame_timer: crate::sim::timer::CdTimer::started(0, 2),
                loop_remaining: 1,
                first_ai_guard: false,
                constructor_reverse: false,
                inactive: false,
                paused: false,
                temporal_paused: false,
                is_veins: false,
            },
        );
        assert_eq!(anim.invoker_house(), None);
        assert!(
            snapshot
                .sim
                .anims_mut_for_test()
                .insert_for_test(anim.clone())
                .is_none()
        );
        for layout in [
            PHOBOS_ALTERNATE_FLH,
            PHOBOS_AIRSTRIKE_MARKER,
            RADIATION_SITE_IDS,
        ] {
            let previous = previous_layout(layout).unwrap();
            let mut old = save_codec::serialize_previous(&snapshot, &previous).unwrap();
            let preamble = save_codec::serialize(&GameSnapshotPreamble {
                product_magic: SNAPSHOT_PRODUCT_MAGIC,
                envelope_version: SNAPSHOT_ENVELOPE_VERSION,
                layout,
            })
            .unwrap();
            old[..preamble.len()].copy_from_slice(&preamble);
            migrate(&mut old).unwrap_or_else(|error| panic!("from {layout:#X}: {error}"));
            let converted = GameSnapshot::load_with_resources(&old).unwrap();
            assert_eq!(
                converted
                    .sim
                    .anims()
                    .find(|&(anim_id, _)| *anim_id == id)
                    .map(|(_, anim)| anim),
                Some(&anim),
                "from {layout:#X}"
            );
        }
    });
}

/// The DestroyAnim writer added death facts to `AnimObject` without a history
/// entry. An older world holding an anim converts, reading those fields as
/// their defaults.
#[test]
fn old_phobos_saves_restore_anim_death_defaults() {
    use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};

    crate::test_fixture::on_game_stack(|| {
        let mut snapshot =
            frozen_world("tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav");
        let id = 0x00F0_0000;
        let type_id = snapshot.sim.intern("TESTANIM");
        let anim = AnimObject::new_unattached_for_test(
            id,
            0x00F0_0000,
            type_id,
            AnimWorldCoord {
                x: 2_688,
                y: 2_944,
                z: 0,
            },
            AnimRuntime {
                current_frame: 3,
                frame_step: 1,
                delay_remaining: 0,
                rate_reload: 2,
                frame_timer: crate::sim::timer::CdTimer::started(0, 2),
                loop_remaining: 1,
                first_ai_guard: false,
                constructor_reverse: false,
                inactive: false,
                paused: false,
                temporal_paused: false,
                is_veins: false,
            },
        );
        assert!(
            snapshot
                .sim
                .anims_mut_for_test()
                .insert_for_test(anim.clone())
                .is_none()
        );

        let missing: &[(&str, &[&str])] = &[(
            "AnimObject",
            &[
                "from_death_unit",
                "death_unit_facing",
                "death_unit_has_turret",
                "death_unit_turret_facing",
            ],
        )];
        let mut old = snapshot
            .serialize_previous_for_test(PHOBOS_ALTERNATE_FLH, missing)
            .unwrap()
            .expect("an older layout");
        migrate(&mut old).unwrap();
        let converted = GameSnapshot::load_with_resources(&old).unwrap();
        assert_eq!(
            converted
                .sim
                .anims()
                .find(|&(anim_id, _)| *anim_id == id)
                .map(|(_, anim)| anim),
            Some(&anim)
        );
    });
}

#[test]
fn nonempty_overlay_walls_convert_from_bytes_to_words() {
    use crate::rules::ruleset::RuleSet;

    crate::test_fixture::on_game_stack(|| {
        let fixture = "tools/save_compatibility/fixtures/main-5c39b4800.sav";
        let mut current =
            crate::sim::snapshot::storage::decode(crate::test_fixture::bytes(fixture)).unwrap();
        migrate(&mut current).unwrap();
        let mut snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
        let walls = vec![2, 26, 243, 250, 6];
        snapshot
            .scenario_resources
            .as_mut()
            .expect("fixture holds scenario resources")
            .test_processed_rules_mut()
            .test_set_overlay_walls(walls.clone());
        let layout = PHOBOS_FACTORY_RESTRICTIONS;
        let previous = previous_layout(layout).unwrap();
        let mut old = save_codec::serialize_previous(&snapshot, &previous).unwrap();
        let preamble = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout,
        })
        .unwrap();
        old[..preamble.len()].copy_from_slice(&preamble);
        let narrow = [5u64.to_le_bytes().as_slice(), &[2, 26, 243, 250, 6]].concat();
        assert!(old.windows(narrow.len()).any(|window| window == narrow));
        let mut converted = old.clone();
        migrate(&mut converted).unwrap();
        let wide = [
            5u64.to_le_bytes().as_slice(),
            &[2, 0, 26, 0, 243, 0, 250, 0, 6, 0],
        ]
        .concat();
        assert!(converted.windows(wide.len()).any(|window| window == wide));
        let restored = GameSnapshot::load_with_resources(&converted).unwrap();
        let rules = RuleSet::from_processed_rules(
            restored
                .scenario_resources
                .as_ref()
                .expect("converted resources")
                .processed_rules(),
        )
        .unwrap();
        assert_eq!(rules.general.building_types.overlay_walls, walls);

        let tail = b"state the runtime resets when a player loads";
        let mut named = old;
        named.extend_from_slice(tail);
        let named = migrate_named(named, "renamed overlay walls").unwrap();
        let (named_snapshot, remainder) =
            save_codec::deserialize_with_remainder::<GameSnapshot>(&named).unwrap();
        assert_eq!(remainder, tail);
        let named_rules = RuleSet::from_processed_rules(
            named_snapshot
                .scenario_resources
                .as_ref()
                .expect("named converted resources")
                .processed_rules(),
        )
        .unwrap();
        assert_eq!(named_rules.general.building_types.overlay_walls, walls);
    });
}

#[test]
fn pre_derelict_manager_store_save_retains_the_original_world_bytes() {
    crate::test_fixture::on_game_stack(|| {
        let stored =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/main-manager-stores.sav");
        let original = crate::sim::snapshot::storage::decode(&stored).unwrap();
        let preamble = GameSnapshot::read_preamble(&original).unwrap();
        assert_eq!(preamble.layout, NPATCH_MANAGER_STORES);
        // Only RA2 Mode's base defense values, the airstrike marker,
        // Phobos' AlternateFLH weapon offsets, the radiation identities,
        // the projectiles' fallback Houses and #5835's Phobos state are
        // back-filled; every other byte, including the envelope manager
        // stores, stays unchanged.
        let previous = previous_layout(NPATCH_MANAGER_STORES).unwrap();
        let mut missing = Vec::new();
        save_codec::deserialize_previous::<GameSnapshot>(&original, previous, &mut missing)
            .unwrap();
        let prefix = save_codec::serialize(&preamble).unwrap().len();
        let mut converted = original.clone();
        migrate(&mut converted).unwrap();
        let mut kept = Vec::with_capacity(original.len());
        let mut cursor = 0;
        let mut shift = 0;
        for &(offset, fill) in &missing {
            kept.extend_from_slice(&converted[cursor + shift..offset + shift]);
            assert_eq!(
                &converted[offset + shift..offset + shift + fill.len()],
                fill
            );
            cursor = offset;
            shift += fill.len();
        }
        kept.extend_from_slice(&converted[cursor + shift..]);
        assert_eq!(&kept[prefix..], &original[prefix..]);
        GameSnapshot::load_with_resources(&converted).unwrap();
    });
}

/// The radiation-site writer lacks #5835's Phobos state plus this branch's
/// house force and team move tuning. An older
/// object converts with its AutoDeath and PassengerDeletion clocks
/// unstarted, as a new object's, not with zero bytes, which read as a
/// countdown started at frame 0 and already over.
#[test]
fn older_objects_convert_with_unstarted_phobos_clocks() {
    use crate::sim::timer::CdTimer;

    fn assert_unstarted(snapshot: &GameSnapshot) {
        let mut objects = 0;
        for (id, entity) in snapshot.sim.entities().iter_sorted() {
            assert_eq!(entity.auto_death_timer(), CdTimer::default(), "{id}");
            assert_eq!(
                entity.passenger_deletion_timer(),
                CdTimer::default(),
                "{id}"
            );
            objects += 1;
        }
        assert!(objects > 0, "the commander world holds its war factory");
    }

    assert_eq!(
        save_codec::serialize(&CdTimer::default()).unwrap(),
        UNSTARTED_TIMER
    );
    let previous = previous_layout(RADIATION_SITE_IDS).unwrap();
    crate::test_fixture::on_game_stack(move || {
        let mut current = crate::sim::snapshot::storage::decode(crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
        ))
        .unwrap();
        migrate(&mut current).unwrap();
        let snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
        assert_unstarted(&snapshot);
        // The same world as the radiation-site writer stored it.
        let mut old = save_codec::serialize_previous(&snapshot, &previous).unwrap();
        let preamble = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: RADIATION_SITE_IDS,
        })
        .unwrap();
        old[..preamble.len()].copy_from_slice(&preamble);
        migrate(&mut old).unwrap();
        let converted: GameSnapshot = save_codec::deserialize(&old).unwrap();
        assert_unstarted(&converted);
        GameSnapshot::load_with_resources(&old).unwrap();
    });
}

#[test]
fn previous_factory_completion_bytes_migrate_without_a_factory_error() {
    crate::test_fixture::on_game_stack(|| {
        let original =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/current-npatch-side.sav");
        let preamble = GameSnapshot::read_preamble(&original).unwrap();
        assert_eq!(preamble.layout, NPATCH_SIDE_FEATURES);
        let mut updated = original.to_vec();
        migrate(&mut updated).unwrap();
        let migrated = GameSnapshot::read_preamble(&updated).unwrap();
        assert_eq!(migrated.layout, CURRENT);
        GameSnapshot::load_with_resources(&updated).unwrap();
    });
}

#[test]
fn migration_leaves_unsupported_and_invalid_snapshots_byte_exact() {
    crate::test_fixture::on_game_stack(|| {
        let wrong_layout = V0_3_8_AND_0_3_9 ^ 1;
        let mut bytes = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: wrong_layout,
        })
        .unwrap();
        let original = bytes.clone();
        let error = migrate(&mut bytes).unwrap_err();
        assert_eq!(bytes, original);
        if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION || snapshot_layout() != CURRENT {
            assert!(matches!(error, MigrationError::UnsupportedTarget(_)));
            return;
        }
        assert!(
            matches!(error, MigrationError::UnsupportedSource(layout) if layout == wrong_layout)
        );

        // The empty world as the v0.3.8 writer wrote it, without the fields
        // that writer lacked.
        let current = GameSnapshot::save_validated(&Simulation::new(), 0, 0, "migration", 0);
        let snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
        let mut bytes =
            save_codec::serialize_previous(&snapshot, &previous_layout(V0_3_8_AND_0_3_9).unwrap())
                .unwrap();
        let old_preamble = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: V0_3_8_AND_0_3_9,
        })
        .unwrap();
        bytes[..old_preamble.len()].copy_from_slice(&old_preamble);
        let before = bytes.clone();
        assert!(supports(&GameSnapshot::read_metadata(&before).unwrap()));
        let error = migrate(&mut bytes).err();
        assert!(
            matches!(
                error,
                Some(MigrationError::HeaderOrState(
                    SnapshotError::MissingScenarioResources
                ))
            ),
            "{error:?}"
        );
        assert_eq!(bytes, before);

        bytes.push(0);
        let before = bytes.clone();
        assert!(matches!(
            migrate(&mut bytes),
            Err(MigrationError::TrailingBytes)
        ));
        assert_eq!(bytes, before);
    });
}

#[test]
fn pre_overlap_player_save_restores_warp_out_from_its_temporal_head() {
    use crate::sim::game_entity::GameEntity;
    use crate::sim::temporal::TemporalState;

    let mut objects = crate::sim::entity_store::EntityStore::default();
    objects.insert(GameEntity::test_default(1, "MTNK", "Americans", 5, 6));
    let head = 2;
    let (target, status) = objects.get_mut_with_status_for_test(1).unwrap();
    target.set_temporal_for_test(status, TemporalState::warped_by_for_test(head));
    objects.insert(GameEntity::test_default(head, "CLEG", "Russians", 5, 7));

    // The frame-60000 ALL06 save uses this layout. Its target holds +278
    // and no independent +270. Decode the original entity-store wire.
    let previous = previous_layout(DRIVER_POLICY).expect("pre-overlap save layout");
    let bytes = save_codec::serialize_previous(&objects, &previous).unwrap();
    let (restored, rest) =
        save_codec::deserialize_previous::<crate::sim::entity_store::EntityStore>(
            &bytes,
            previous,
            &mut Vec::new(),
        )
        .unwrap();
    assert!(rest.is_empty());
    let target = restored.get(1).unwrap();
    assert_eq!(target.temporal().chain_head(), Some(head));
    assert!(restored.is_warped_out(1));
    assert!(!restored.is_warped_out(head));
}

#[test]
fn vera_seat_saves_empty_and_active_searches_and_resumes_brutal_without_strategy() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet, vera_ai::AiProfile};
    use crate::sim::commander_state::{Approach, PerimeterSearch, Strategy};
    use crate::sim::house_state::{HouseDifficulty, HouseState};

    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nVeraAI=yes\n")).unwrap();
    let mut house = HouseState::new(Default::default(), 0, None, false, 500, 10);
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
    let previous = previous_layout(MOVE_TOGETHER).unwrap();
    let old = save_codec::serialize_previous(&house, &previous).unwrap();
    let (restored, rest) =
        save_codec::deserialize_previous::<HouseState>(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    assert_eq!(restored.ai_profile(), AiProfile::Vera);
    assert_eq!(
        restored.vera_commander().unwrap().army.strategy,
        Strategy::default()
    );
    assert_eq!(
        save_codec::serialize(&restored).unwrap(),
        save_codec::serialize(&house).unwrap()
    );

    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    let tag = save_codec::serialize(&AiProfile::Adaptive).unwrap();
    assert!(
        save_codec::deserialize_previous::<AiProfile>(&tag, previous, &mut Vec::new()).is_err()
    );
    for perimeter in [
        None,
        Some(PerimeterSearch {
            center: (17, 26),
            checked: 5,
            since: Some(81),
        }),
    ] {
        let strategy = Strategy {
            approach: Approach::LastStand,
            perimeter,
            idle_since: Some(3087),
            output: 4300,
            ..Strategy::default()
        };
        house.vera_commander_mut().unwrap().army.strategy = strategy;
        let bytes = save_codec::serialize(&house).unwrap();
        let current: HouseState = save_codec::deserialize(&bytes).unwrap();
        assert_eq!(current.ai_profile(), AiProfile::Adaptive);
        assert!(current.plays_commander());
        assert_eq!(current.vera_commander().unwrap().army.strategy, strategy);
        assert_eq!(save_codec::serialize(&current).unwrap(), bytes);
    }
}

#[test]
fn older_armies_keep_the_wave_and_start_without_coordinated_assaults() {
    use crate::sim::commander_state::{ArmyState, FrontOrder};

    let mut army = ArmyState {
        wave: vec![17, 23],
        retreat_frame: 900,
        relief: vec![34],
        ..Default::default()
    };
    let previous = previous_layout(0x8FD1_415D).unwrap();
    let old = save_codec::serialize_previous(&army, &previous).unwrap();
    let (restored, rest) =
        save_codec::deserialize_previous::<ArmyState>(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    assert_eq!(restored, army);

    army.fronts.push(FrontOrder {
        target: 61,
        goal: (72, 40),
        stage: (56, 48),
        units: vec![17, 23],
        since: 1_000,
        launch: Some(1_120),
    });
    army.front_retry = 2_000;
    let active = save_codec::serialize(&army).unwrap();
    assert_eq!(save_codec::deserialize::<ArmyState>(&active).unwrap(), army);
}

#[test]
fn an_older_brutal_vera_house_keeps_its_team_ai() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet, vera_ai::AiProfile};
    use crate::sim::house_state::{HouseDifficulty, HouseState};

    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nVeraAI=yes\n")).unwrap();
    let mut house = HouseState::new(Default::default(), 0, None, false, 500, 10);
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
    assert!(house.plays_commander());
    let saved = save_codec::serialize(&house).unwrap();
    let current: HouseState = save_codec::deserialize(&saved).unwrap();
    assert!(current.plays_commander());

    let previous = previous_layout(VERA_AI_PROFILE).unwrap();
    let old = save_codec::serialize_previous(&house, &previous).unwrap();
    let (legacy, rest) =
        save_codec::deserialize_previous::<HouseState>(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    assert_eq!(legacy.ai_profile(), AiProfile::Vera);
    assert!(!legacy.plays_commander());
}

#[test]
fn retired_driver_saves_resume_with_ordinary_computer_control() {
    use crate::sim::house_state::HouseState;

    let computer = HouseState::new(Default::default(), 0, None, false, 500, 10);
    let neutral = save_codec::serialize(&computer).unwrap();
    let mut old =
        save_codec::serialize_previous(&computer, &previous_layout(HELD_IMAGES).unwrap()).unwrap();
    let mut added = Vec::new();
    save_codec::deserialize_previous::<HouseState>(
        &old,
        previous_layout(HELD_IMAGES).unwrap(),
        &mut added,
    )
    .unwrap();
    // The AI profile, then the commander and the bench handicap, sit
    // before the policy; the House's limbo counters and the MultipleFactory
    // slot counters follow in its tracking, then its restricted plants and
    // Phobos limbo plants, its two 32-byte stores, VERA's 16-byte AI building
    // tail and its length byte, the Phobos limbo-delivery buildings, shot
    // counts, suspended EMPulse entries and AI superweapon timer, the two
    // Phobos force fields, and the player a computer stands in for.
    let widths: Vec<(usize, usize)> = added
        .iter()
        .map(|&(offset, fill)| (offset, fill.len()))
        .collect();
    let &[
        (_, 4),
        (_, 1),
        (_, 3),
        (policy_offset, 4),
        (_, 32),
        (_, 20),
        (_, 8),
        (_, 8),
        (_, 32),
        (_, 8),
        (_, 8),
        (_, 8),
        (_, 8),
        (_, 16),
        (_, 1),
        (_, 1),
        (_, 1),
        (_, 1),
    ] = widths.as_slice()
    else {
        panic!(
            "the old house lacks its AI profile, commander, bench handicap, four neutral policy bytes, limbo counters, MultipleFactory slot counters, restricted plants and Phobos limbo plants, two stores, the AI building tail, the Phobos limbo/shot/EMPulse/timer state, the two Phobos force fields and its stand-in: {widths:?}"
        );
    };
    // The preceding byte was the external controller's ownership flag.
    old[policy_offset - 1] = 1;
    let (before_policy, rest) = save_codec::deserialize_previous::<HouseState>(
        &old,
        previous_layout(HELD_IMAGES).unwrap(),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(rest.is_empty());

    // The #4576 writer added the Hard grant, drip, binary32 scale and floor;
    // the last writer before the AI profile still wrote them.
    let policy = save_codec::serialize(&(
        true,
        Some((75_i32, 12_u32)),
        Some(0x3f00_0000_u32),
        Some(2000_i32),
    ))
    .unwrap();
    old.splice(policy_offset..policy_offset, policy);
    let (with_policy, rest) = save_codec::deserialize_previous::<HouseState>(
        &old,
        previous_layout(NPATCH_SENSOR_DEPOSIT).unwrap(),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(rest.is_empty());

    for restored in [before_policy, with_policy] {
        assert!(!restored.event_dispatch_eligible());
        assert_eq!(restored.economy().credits(), 500);
        assert_eq!(save_codec::serialize(&restored).unwrap(), neutral);
    }
}

#[test]
fn team_command_save_converts_with_weapon_firing_defaults() {
    let previous = previous_layout(VERA_TEAM_COMMAND).expect("the team-command writer");
    assert_eq!(
        fill(&previous, "TurretSelection", "charge_turret_timer"),
        Some(UNSTARTED_TIMER)
    );
    let latch = ("InfantryMissionLeaf", "skip_target_change_reset_sequence");
    assert!(lacks(&previous, latch.0, latch.1));
    assert_eq!(fill(&previous, latch.0, latch.1), None);
    crate::test_fixture::on_game_stack(|| {
        let mut bytes =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/vera-team-command.sav")
                .to_vec();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        GameSnapshot::load_with_resources(&bytes).unwrap();
    });
}

#[test]
fn drop_pod_entity_converts_with_stopped_charge_timer_and_clear_fire_once_flag() {
    use crate::sim::game_entity::GameEntity;
    use crate::sim::timer::CdTimer;

    let mut entity = GameEntity::test_default_of_category(
        1,
        "E1",
        "Americans",
        5,
        5,
        crate::map::entities::EntityCategory::Infantry,
    );
    entity.set_charge_turret_state_for_test(42, CdTimer::started(10, 15));
    entity
        .mission_leaf
        .arm_infantry_skip_target_change_reset_sequence();

    let previous = previous_layout(PHOBOS_DROP_POD).expect("the drop-pod writer");
    let old = save_codec::serialize_previous(&entity, &previous).unwrap();
    let current = save_codec::serialize(&entity).unwrap();
    assert_eq!(
        current.len(),
        old.len() + KRATOS_AE_STATE_DEFAULT.len() + 8 + 1 + 4 + 4 + 1 + 1 + 1 + 2 + 1 + 1,
        "the two new entity fields, the warhead interval counter, the mind-control threat frame, the absent parked-shield option, the absent kratos_attach_effects state, the absent kratos_aircraft_attitude option, the absent original passenger owner, the cloak generator field, the rearm re-cloak flag and the warhead-extension selection flag add their wire bytes"
    );

    let mut missing = Vec::new();
    let (restored, rest) =
        save_codec::deserialize_previous::<GameEntity>(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(
        restored.building.gap_generator.cloak_field(),
        Default::default(),
        "older entities start without a field"
    );
    assert_eq!(
        restored.charge_turret_state_for_test(),
        (42, CdTimer::default()),
        "the missing ChargeTurretTimer converts to stopped; the existing rearm delay stays"
    );
    assert!(
        !restored
            .mission_leaf
            .infantry_skip_target_change_reset_sequence(),
        "the missing FireOnce skip latch converts clear"
    );
    assert!(
        missing.iter().any(|&(_, fill)| fill == UNSTARTED_TIMER),
        "the timer conversion emits the stopped-timer fill"
    );
    assert!(
        missing.iter().any(|&(_, fill)| fill == &[0][..]),
        "the FireOnce latch conversion emits a zero fill"
    );
    assert!(
        missing
            .iter()
            .any(|&(_, fill)| fill == KRATOS_AE_STATE_DEFAULT),
        "the empty Kratos AE state conversion emits its identity fill"
    );
    let fill = missing
        .iter()
        .find_map(|&(offset, fill)| (offset == old.len()).then_some(fill))
        .expect("the direct GameEntity reader reaches absent kratos_aircraft_attitude last");
    assert_eq!(
        fill,
        &[0],
        "the ghost field consumes the snapshot wire's one-byte absent Option tag"
    );
}

#[test]
fn drop_pod_save_converts_with_weapon_firing_defaults() {
    crate::test_fixture::on_game_stack(|| {
        let mut bytes =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/phobos-drop-pod.sav")
                .to_vec();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        GameSnapshot::load_with_resources(&bytes).unwrap();
    });
}

#[test]
fn weapon_firing_save_converts_to_firing_anim_layout() {
    crate::test_fixture::on_game_stack(|| {
        let mut bytes = crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/phobos-weapon-firing.sav",
        )
        .to_vec();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        GameSnapshot::load_with_resources(&bytes).unwrap();
    });
}

#[test]
fn firing_anim_object_converts_without_tracking() {
    use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};
    use crate::sim::intern::InternedId;

    let runtime = AnimRuntime {
        current_frame: 0,
        frame_step: 0,
        delay_remaining: 0,
        rate_reload: 0,
        frame_timer: Default::default(),
        loop_remaining: 0,
        first_ai_guard: false,
        constructor_reverse: false,
        inactive: false,
        paused: false,
        is_veins: false,
        temporal_paused: false,
    };
    let mut anim = AnimObject::new_unattached_for_test(
        9001,
        1,
        InternedId::from_index(1),
        AnimWorldCoord { x: 0, y: 0, z: 0 },
        runtime,
    );
    anim.track_firing_anim_for_test(InternedId::from_index(2), 1, 2);
    let previous = previous_layout(PHOBOS_WEAPON_FIRING).expect("the weapon-firing writer");
    let old = save_codec::serialize_previous(&anim, &previous).unwrap();
    let current = save_codec::serialize(&anim).unwrap();
    let mut missing = Vec::new();
    let (restored, rest) =
        save_codec::deserialize_previous::<AnimObject>(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(current.len() > old.len(), "firing_anim adds its wire bytes");
    assert!(
        restored.firing_anim_state_for_test().is_none(),
        "the absent firing_anim field reads zero bytes as None, leaving the anim untracked"
    );
    assert!(
        missing.iter().any(|&(_, bytes)| bytes == &[0][..]),
        "the missing firing_anim field consumes a zero Option tag"
    );
}

#[test]
fn firing_anim_tracking_survives_a_current_writer_save_round_trip() {
    crate::test_fixture::on_game_stack(|| {
        let (_, bytes) = crate::sim::snapshot::frozen_saves::of_layout(CURRENT)
            .expect("the current writer's frozen player save");
        let mut snapshot = GameSnapshot::load_with_resources(&bytes).unwrap();
        let type_id = snapshot.sim.interner_mut_for_test().intern("G1");
        let weapon = snapshot.sim.interner_mut_for_test().intern("GUNP");
        let runtime = crate::sim::anim_class::AnimRuntime {
            current_frame: 0,
            frame_step: 0,
            delay_remaining: 0,
            rate_reload: 0,
            frame_timer: Default::default(),
            loop_remaining: 0,
            first_ai_guard: false,
            constructor_reverse: false,
            inactive: false,
            paused: false,
            is_veins: false,
            temporal_paused: false,
        };
        let anim = crate::sim::anim_class::AnimObject::new_unattached_for_test(
            9001,
            1,
            type_id,
            crate::sim::anim_class::AnimWorldCoord { x: 0, y: 0, z: 0 },
            runtime,
        );
        snapshot.sim.anims_mut_for_test().insert_for_test(anim);
        snapshot
            .sim
            .anims_mut_for_test()
            .get_mut(9001)
            .unwrap()
            .track_firing_anim_for_test(weapon, 1, 2);
        let expected = snapshot
            .sim
            .anim(9001)
            .unwrap()
            .firing_anim_state_for_test();
        assert_eq!(
            expected.map(|state| (state.1, state.2)),
            Some((1, 2)),
            "the tracking state is armed before saving"
        );
        let saved = GameSnapshot::save_validated(
            &snapshot.sim,
            snapshot.map_hash,
            snapshot.rules_hash,
            "firing-anim round-trip",
            12345,
        );
        let reloaded = GameSnapshot::deserialize_admitted(&saved).unwrap();
        let restored = reloaded
            .sim
            .anim(9001)
            .expect("the saved anim survives the round trip")
            .firing_anim_state_for_test();
        assert_eq!(restored, expected);
    });
}

#[test]
fn warhead_anim_counters_resume_with_zeroes_from_an_older_writer() {
    crate::test_fixture::on_game_stack(|| {
        let stored = crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
        );
        let mut converted = crate::sim::snapshot::storage::decode(stored).unwrap();
        migrate(&mut converted).unwrap();
        assert_eq!(
            GameSnapshot::read_preamble(&converted).unwrap().layout,
            CURRENT
        );
        let snapshot: GameSnapshot = save_codec::deserialize(&converted).unwrap();
        let mut objects = 0;
        for (id, entity) in snapshot.sim.entities().iter_sorted() {
            assert_eq!(
                entity.warhead_anim_interval_remaining_for_test(),
                0,
                "old object {id} resumes with an idle shared interval counter"
            );
            objects += 1;
        }
        assert!(objects > 0, "the converted world holds its saved objects");
        assert!(
            snapshot
                .sim
                .warhead_anim_runtime_for_test()
                .is_empty_for_test(),
            "every old warhead type resumes with count 0"
        );
    });
}

#[test]
fn warhead_anim_counters_survive_a_current_writer_save_round_trip() {
    crate::test_fixture::on_game_stack(|| {
        let (_, bytes) = crate::sim::snapshot::frozen_saves::of_layout(CURRENT)
            .expect("the current writer's frozen player save");
        let mut snapshot = GameSnapshot::load_with_resources(&bytes).unwrap();
        let entity_id = 9002;
        snapshot.sim.entities_mut_for_test().insert(
            crate::sim::game_entity::GameEntity::test_default(entity_id, "APC", "Americans", 5, 5),
        );
        let warhead = snapshot.sim.interner_mut_for_test().intern("WH");
        assert!(
            snapshot
                .sim
                .warhead_anim_runtime_mut_for_test()
                .interval_allows(warhead, 2)
        );
        assert!(
            snapshot
                .sim
                .entity_mut_for_test(entity_id)
                .unwrap()
                .warhead_anim_interval_allows_for_test(3)
        );
        let saved = GameSnapshot::save_validated(
            &snapshot.sim,
            snapshot.map_hash,
            snapshot.rules_hash,
            "warhead-anim round-trip",
            12345,
        );
        let mut reloaded = GameSnapshot::deserialize_admitted(&saved).unwrap();
        assert_eq!(
            reloaded
                .sim
                .warhead_anim_runtime_for_test()
                .remaining_for_test(warhead),
            Some(2),
            "the per-warhead-type counter survives save/load"
        );
        let entity = reloaded.sim.entity_mut_for_test(entity_id).unwrap();
        assert_eq!(
            entity.warhead_anim_interval_remaining_for_test(),
            3,
            "the Techno's shared counter survives save/load"
        );
        assert!(
            !entity.warhead_anim_interval_allows_for_test(3),
            "a reloaded Techno still gates its next interval detonation"
        );
    });
}

#[test]
fn mind_control_save_converts_to_the_current_layout() {
    crate::test_fixture::on_game_stack(|| {
        let old = crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/phobos-mind-control-threat-delay.sav",
        );
        assert_eq!(
            GameSnapshot::read_preamble(old).unwrap().layout,
            PHOBOS_MIND_CONTROL_THREAT_DELAY
        );
        let mut current = crate::sim::snapshot::storage::decode(old).unwrap();
        migrate(&mut current).unwrap();
        assert_eq!(
            GameSnapshot::read_metadata(&current).unwrap().layout,
            CURRENT
        );
        GameSnapshot::load_with_resources(&current).unwrap();
    });
}

/// The mind-control writer predates the two per-anim Phobos fields; an anim
/// in flight converts with multiplier 1.0 and the default attach position.
#[test]
fn an_anim_converts_with_phobos_attach_defaults() {
    use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};

    crate::test_fixture::on_game_stack(|| {
        let fixture = "tools/save_compatibility/fixtures/phobos-mind-control-threat-delay.sav";
        let mut current =
            crate::sim::snapshot::storage::decode(crate::test_fixture::bytes(fixture)).unwrap();
        migrate(&mut current).unwrap();
        let mut snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
        let id = 0x00F0_0001;
        let type_id = snapshot.sim.intern("TESTANIM");
        let anim = AnimObject::new_unattached_for_test(
            id,
            0x00F0_0001,
            type_id,
            AnimWorldCoord {
                x: 2_688,
                y: 2_944,
                z: 0,
            },
            AnimRuntime {
                current_frame: 3,
                frame_step: 1,
                delay_remaining: 0,
                rate_reload: 2,
                frame_timer: crate::sim::timer::CdTimer::started(0, 2),
                loop_remaining: 1,
                first_ai_guard: false,
                constructor_reverse: false,
                inactive: false,
                paused: false,
                temporal_paused: false,
                is_veins: false,
            },
        );
        assert!(
            snapshot
                .sim
                .anims_mut_for_test()
                .insert_for_test(anim.clone())
                .is_none()
        );
        let previous = previous_layout(PHOBOS_MIND_CONTROL_THREAT_DELAY).unwrap();
        let mut old = save_codec::serialize_previous(&snapshot, &previous).unwrap();
        let preamble = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: PHOBOS_MIND_CONTROL_THREAT_DELAY,
        })
        .unwrap();
        old[..preamble.len()].copy_from_slice(&preamble);
        migrate(&mut old).unwrap();
        let converted = GameSnapshot::load_with_resources(&old).unwrap();
        assert_eq!(
            converted
                .sim
                .anims()
                .find(|&(anim_id, _)| *anim_id == id)
                .map(|(_, anim)| anim),
            Some(&anim)
        );
    });
}

/// The Kratos AttachEffect writer adds per-object AE state, anim visibility,
/// anim translucency and the processed AE type catalog. Every earlier world
/// reads the identity state and an empty `Some(KratosAeCatalog)`.
#[test]
fn kratos_attach_effect_converts_empty_defaults_from_aircraft_attitude_writer() {
    use crate::rules::kratos_attach_effect::KratosAeCatalog;
    use crate::sim::kratos_attach_effect::KratosAeState;

    assert_eq!(
        save_codec::serialize(&KratosAeState::default()).unwrap(),
        KRATOS_AE_STATE_DEFAULT
    );
    assert_eq!(
        save_codec::serialize(&Some(KratosAeCatalog::default())).unwrap(),
        KRATOS_AE_CATALOG_DEFAULT
    );
    let previous = previous_layout(0xE752_322A).expect("the aircraft-attitude writer");
    for (owner, field, bytes) in [
        ("Seldom", "kratos_attach_effects", KRATOS_AE_STATE_DEFAULT),
        ("AnimObject", "kratos_visibility", &[0][..]),
        ("AnimDrawRuntime", "kratos_translucent", &[0][..]),
        (
            "NativeRulesRegistryState",
            "kratos_attach_effect_types",
            KRATOS_AE_CATALOG_DEFAULT,
        ),
    ] {
        assert!(
            lacks(&previous, owner, field),
            "an older world lacks {owner}.{field}"
        );
        assert_eq!(
            fill(&previous, owner, field),
            Some(bytes),
            "the conversion fills {owner}.{field} with its constructor default"
        );
    }
    crate::test_fixture::on_game_stack(|| {
        let mut bytes = crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/kratos-aircraft-pitch.sav",
        )
        .to_vec();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        let snapshot = GameSnapshot::load_with_resources(&bytes).unwrap();
        assert!(
            snapshot
                .sim
                .entities()
                .iter_sorted()
                .all(|(_, entity)| entity.kratos_attach_effects().is_empty())
        );
    });
}

#[test]
fn older_reports_keep_their_orders_without_a_staged_approach_time() {
    use crate::sim::commander_state::{Mode, TeamCoordState, TeamReport};

    let mut team = TeamCoordState {
        report: Some(TeamReport {
            frame: 4280,
            front_score: 350,
            mode: Mode::Advance,
            mode_frame: 4200,
            advancing: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let previous = previous_layout(0x8BDD_67F2).unwrap();
    let old = save_codec::serialize_previous(&team, &previous).unwrap();
    let (restored, rest) =
        save_codec::deserialize_previous::<TeamCoordState>(&old, previous, &mut Vec::new())
            .unwrap();
    assert!(rest.is_empty());
    assert_eq!(restored, team);
    team.report.as_mut().unwrap().approach_time = Some(((42, 31), 900));
    let active = save_codec::serialize(&team).unwrap();
    assert_eq!(
        save_codec::deserialize::<TeamCoordState>(&active).unwrap(),
        team
    );
}

#[test]
fn older_armies_keep_the_first_hunt_and_start_without_a_second_flank() {
    use crate::sim::commander_state::{ArmyState, Hunt};

    let mut army = ArmyState {
        hunt: Some(Hunt {
            units: vec![17, 21],
            target: 41,
            cell: (20, 32),
            frame: 1050,
        }),
        hunt_fails: vec![((22, 11), 900)],
        ..Default::default()
    };
    let previous = previous_layout(0xAD06_FA87).unwrap();
    let old = save_codec::serialize_previous(&army, &previous).unwrap();
    let (restored, rest) =
        save_codec::deserialize_previous::<ArmyState>(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    assert_eq!(restored, army);
    army.far_flank = Some(Hunt {
        units: vec![25, 27],
        target: 66,
        cell: (62, 52),
        frame: 1050,
    });
    let active = save_codec::serialize(&army).unwrap();
    assert_eq!(save_codec::deserialize::<ArmyState>(&active).unwrap(), army);
}

#[test]
fn older_commanders_keep_their_building_choice_without_an_outpost_reservation() {
    use crate::sim::commander_state::{CommanderState, OutpostRefinery};

    let mut state = CommanderState {
        wanted_building: Some(12),
        site_retry_frame: 2400,
        ..Default::default()
    };
    // Check both the older commander and the branch that added bot policies.
    for writer in [0x8C18_31BE, 0xB57C_11A3] {
        let previous = previous_layout(writer).unwrap();
        let old = save_codec::serialize_previous(&state, &previous).unwrap();
        let (restored, rest) =
            save_codec::deserialize_previous::<CommanderState>(&old, previous, &mut Vec::new())
                .unwrap();
        assert!(rest.is_empty());
        assert_eq!(restored, state);
    }
    state.outpost_refinery = Some(OutpostRefinery {
        goal: (52, 42),
        product: Some(101),
        since: 1800,
    });
    let branch = previous_layout(0x9FEA_2C02).unwrap();
    let reserved = save_codec::serialize_previous(&state, &branch).unwrap();
    let (restored, rest) =
        save_codec::deserialize_previous::<CommanderState>(&reserved, branch, &mut Vec::new())
            .unwrap();
    assert!(rest.is_empty());
    assert_eq!(restored, state);
    let active = save_codec::serialize(&state).unwrap();
    assert_eq!(
        save_codec::deserialize::<CommanderState>(&active).unwrap(),
        state
    );
}

#[test]
fn older_armies_keep_landing_history_without_a_reserved_engineer_ride() {
    use crate::sim::commander_state::{ArmyState, TechRide};

    let mut army = ArmyState {
        drop_fails: vec![((49, 33), 700)],
        ..Default::default()
    };
    let previous = previous_layout(0x9DF2_FFC9).unwrap();
    let old = save_codec::serialize_previous(&army, &previous).unwrap();
    let (restored, rest) =
        save_codec::deserialize_previous::<ArmyState>(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    assert_eq!(restored, army);
    army.tech_ride = Some(TechRide {
        carrier: 23,
        engineer: 17,
        target: 66,
        since: 1000,
        loaded: true,
        returning: true,
    });
    let active = save_codec::serialize(&army).unwrap();
    assert_eq!(save_codec::deserialize::<ArmyState>(&active).unwrap(), army);
}

#[test]
fn older_armies_keep_their_transports_without_new_passenger_raids() {
    use crate::sim::commander_state::{ArmyState, Insertion, TechRide};

    let mut army = ArmyState {
        tech_ride: Some(TechRide {
            carrier: 17,
            engineer: 21,
            target: 99,
            since: 600,
            loaded: true,
            returning: false,
        }),
        ..Default::default()
    };
    let previous = previous_layout(0x8C1D_CCA7).unwrap();
    let old = save_codec::serialize_previous(&army, &previous).unwrap();
    let (restored, rest) =
        save_codec::deserialize_previous::<ArmyState>(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    assert_eq!(restored, army);
    army.spy_goals.insert(13, 28);
    army.insertion_retry = 840;
    army.insertions.push(Insertion {
        passenger: 13,
        carrier: 77,
        target: 28,
        spy: true,
        since: 180,
        boarded: true,
        turning: Some((32, 26)),
        released: None,
        captor: None,
    });
    army.insertions.push(Insertion {
        passenger: 18,
        carrier: 78,
        target: 37,
        since: 180,
        boarded: true,
        released: Some(780),
        captor: Some(4),
        ..Default::default()
    });
    let previous = previous_layout(0xC301_EB3F).unwrap();
    let old = save_codec::serialize_previous(&army, &previous).unwrap();
    let (migrated, rest) =
        save_codec::deserialize_previous::<ArmyState>(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    assert_eq!(migrated, army);
    army.note_engineer_capture(37, 18, 4, 790);
    assert_eq!(army.pending_sales.get(&37), Some(&790));
    let active = save_codec::serialize(&army).unwrap();
    assert_eq!(save_codec::deserialize::<ArmyState>(&active).unwrap(), army);
}

/// Both branches froze the same empty map. Their player saves should
/// become identical after conversion, including the merged writer's save.
#[test]
fn the_cloak_generator_and_main_saves_converge() {
    use crate::sim::snapshot::frozen_saves;

    crate::test_fixture::on_game_stack(|| {
        let merged = "C0F5D3D6";
        let convert = |name: &str| {
            let bytes = frozen_saves::decoded(name);
            if GameSnapshot::read_preamble(&bytes).unwrap().layout == CURRENT {
                bytes
            } else {
                migrate_named(bytes, merged).unwrap()
            }
        };
        let expected = convert(merged);
        for source in ["EA5B103E", "AF2F5E5F"] {
            assert!(convert(source) == expected, "conversion from {source}");
        }
    });
}
