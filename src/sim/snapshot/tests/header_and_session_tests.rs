//! Snapshot tests for the envelope and session: header identity and version
//! gates, the state-hash round trip, validated loads, game modes, custom
//! rules and network identity, and the saved-type layout.

use super::*;
use crate::sim::world::intern_rule_type_ids;

fn rules_with_four_sides() -> crate::rules::ruleset::RuleSet {
    let ini = "\
[Sides]\n\
GDI=x\nNod=x\nThirdSide=x\nFourth=x\n";
    let processed = crate::rules::native_processing::RulesLayerStack::new(
        crate::rules::ini_parser::IniFile::from_str(ini),
    )
    .process()
    .expect("four-Side rules parse");
    crate::rules::ruleset::RuleSet::from_processed_rules(&processed)
        .expect("four-Side rules projection")
}

fn rules_with_three_sides() -> crate::rules::ruleset::RuleSet {
    let ini = "\
[Sides]\n\
GDI=x\nNod=x\nThirdSide=x\n";
    let processed = crate::rules::native_processing::RulesLayerStack::new(
        crate::rules::ini_parser::IniFile::from_str(ini),
    )
    .process()
    .expect("three-Side rules parse");
    crate::rules::ruleset::RuleSet::from_processed_rules(&processed)
        .expect("three-Side rules projection")
}

#[test]
fn fourth_side_save_refuses_a_house_outside_the_loaded_side_registry() {
    use crate::sim::house_state::HouseState;

    let rules = rules_with_four_sides();
    assert_eq!(rules.allocated_sides().count(), 4);

    let mut fourth = Simulation::new();
    let owner = fourth.intern("FourthHouse");
    fourth
        .houses_mut_for_test()
        .register(HouseState::new(owner, 3, None, true, 0, 1));
    assert!(
        fourth
            .validate_side_registry_for_load_for_test(&rules)
            .is_ok()
    );

    let stock = rules_with_three_sides();
    assert_eq!(stock.allocated_sides().count(), 3);
    assert!(matches!(
        fourth.validate_side_registry_for_load_for_test(&stock),
        Err(SnapshotRestoreError::InvalidHouseSide {
            owner: bad_owner,
            side: 3,
            side_count: 3,
        }) if bad_owner == owner
    ));

    let bytes = GameSnapshot::save(&fourth, 0, 0, "fourth-side", 0);
    let loaded = GameSnapshot::load(&bytes).expect("fourth-side save loads");
    let loaded_house = loaded
        .sim
        .houses()
        .iter()
        .next()
        .expect("the fourth-side house round-trips")
        .1;
    assert_eq!(loaded_house.side_index(), 3);

    let mut broken = Simulation::new();
    let owner = broken.intern("BrokenHouse");
    broken
        .houses_mut_for_test()
        .register(HouseState::new(owner, 4, None, true, 0, 1));
    assert!(matches!(
        broken.validate_side_registry_for_load_for_test(&rules),
        Err(SnapshotRestoreError::InvalidHouseSide {
            owner: bad_owner,
            side: 4,
            side_count: 4,
        }) if bad_owner == owner
    ));
}

#[test]
fn custom_snapshot_refuses_a_malformed_retained_rng_cursor() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let mut sim = Simulation::new();
    let mode = ScenarioGameMode::Skirmish;
    let policy = mode
        .stock_rule_policy(None)
        .with_allows_manual_alliances(false);
    sim.install_session_admission(mode, None, policy);
    let map = sim.session().map_name().to_owned();
    *sim.scenario_rng_mut_for_test() = serde_json::from_value(serde_json::json!({
        "disabled": 0, "index_a": 250, "index_b": 0, "state": vec![0u32; 250]
    }))
    .unwrap();
    let bytes = GameSnapshot::save(&sim, 1, 2, &map, 0);
    assert!(matches!(
        GameSnapshot::load_validated(&bytes, 1, 2, &map),
        Err(SnapshotError::InvalidRandomCursor)
    ));
}

/// A save whose Scenario RNG table is short is refused while it is read,
/// with the table's length in the message.
#[test]
fn snapshot_refuses_a_short_rng_table() {
    let mut sim = Simulation::new();
    *sim.scenario_rng_mut_for_test() = crate::sim::rng::SimRng::new(0xC0FF_EE11);
    let map = sim.session().map_name().to_owned();
    let bytes = GameSnapshot::save(&sim, 1, 2, &map, 0);
    // The table's wire form is a length and then the words, as a Vec's.
    let saved = save_codec::serialize(sim.scenario_rng()).unwrap();
    let at = bytes
        .windows(saved.len())
        .position(|window| window == saved)
        .expect("the Scenario RNG is saved");
    let short = save_codec::serialize(&(0u8, 0i32, 0i32, vec![0u32; 3])).unwrap();
    let mut damaged = bytes[..at].to_vec();
    damaged.extend_from_slice(&short);
    damaged.extend_from_slice(&bytes[at + saved.len()..]);
    let error = GameSnapshot::load_validated(&damaged, 1, 2, &map)
        .err()
        .expect("a short table is refused");
    assert!(
        error.to_string().contains("holds 3 words, not 250"),
        "{error}"
    );
}

/// Prove snapshot round-trip preserves all authoritative state.
///
/// 1. Create a Simulation, advance N ticks
/// 2. Save snapshot -> bytes -> load snapshot
/// 3. Advance both the loaded sim and a reference sim for M more ticks
/// 4. Assert both reach the same state hash
#[test]
fn round_trip_preserves_state_hash() {
    // Create two identical simulations from the same seed.
    let mut sim_a = Simulation::new();
    let mut sim_b = Simulation::new();

    // Advance both for 50 ticks to build up some state.
    for _ in 0..50 {
        tick(&mut sim_a);
        tick(&mut sim_b);
    }

    // Native in-scenario load restarts Scenario RNG from Seed0. Put both
    // source/reference branches on that cursor before testing unrelated
    // snapshot persistence and continued deterministic execution.
    *sim_a.scenario_rng_mut_for_test() = crate::sim::rng::SimRng::new(0);
    *sim_b.scenario_rng_mut_for_test() = crate::sim::rng::SimRng::new(0);

    // Snapshot sim_a at tick 50.
    let hash_at_50 = sim_a.state_hash();
    let bytes = GameSnapshot::save(&sim_a, 0, 0, "test_map", 0);

    // Load the snapshot.
    let snapshot = GameSnapshot::load(&bytes).expect("load should succeed");
    let mut sim_loaded = snapshot.sim;

    // Verify the loaded sim has the same state hash as the original at tick 50.
    assert_eq!(
        sim_loaded.state_hash(),
        hash_at_50,
        "loaded snapshot must match original state hash at save point"
    );

    // Advance both the original and loaded sims for 50 more ticks.
    for _ in 0..50 {
        tick(&mut sim_a);
        tick(&mut sim_loaded);
    }

    // Both must reach the same state hash at tick 100.
    assert_eq!(
        sim_a.state_hash(),
        sim_loaded.state_hash(),
        "original and loaded sim must reach identical state after continued ticking"
    );

    // The reference sim (never serialized) must also match.
    for _ in 0..50 {
        tick(&mut sim_b);
    }
    assert_eq!(
        sim_a.state_hash(),
        sim_b.state_hash(),
        "reference sim (never serialized) must match serialized sim"
    );
}

#[test]
fn gsi_17_02_header_roundtrip_carries_identity_versions_and_description() {
    let mut sim = Simulation::new();
    sim.session_mut_for_test()
        .set_map_name_for_test("OFFICIAL.MAP".to_string());
    let bytes =
        GameSnapshot::save_validated(&sim, 0x1234, 0x5678, "Hold the northern ridge", 0x9abc);

    let header = GameSnapshot::read_header(&bytes).expect("current VERA header");
    assert_eq!(header.product_magic, SNAPSHOT_PRODUCT_MAGIC);
    assert_eq!(header.envelope_version, SNAPSHOT_ENVELOPE_VERSION);
    assert_eq!(header.layout, snapshot_layout());
    assert_eq!(header.compatibility, RulesCompatibility::default());
    assert_eq!(header.build_version, crate::util::version::GAME_VERSION);
    assert_eq!(header.description, "Hold the northern ridge");
    assert_eq!(header.map_name, "OFFICIAL.MAP");
}

#[test]
fn an_older_header_without_a_stored_build_version_still_lists() {
    let bytes = crate::test_fixture::bytes("tools/save_compatibility/fixtures/8FD1415D.sav");
    let header = GameSnapshot::read_metadata(bytes).expect("v0.5.3 header");
    assert_eq!(header.layout, 0x8FD1_415D);
    assert!(header.build_version.is_empty());
    assert_eq!(
        migration::save_version_label(&header, "0.5.5").as_deref(),
        Some("v0.5.3")
    );
}

#[test]
fn a_v0_5_4_header_without_a_stored_build_version_lists_with_its_release() {
    let bytes = crate::test_fixture::bytes("tools/save_compatibility/fixtures/BCC82534.sav");
    let header = GameSnapshot::read_metadata(bytes).expect("v0.5.4 header");
    assert_eq!(header.layout, 0xBCC8_2534);
    assert!(header.build_version.is_empty());
    assert_eq!(
        migration::save_version_label(&header, "0.5.5").as_deref(),
        Some("v0.5.4")
    );
}

#[test]
fn a_v1_header_with_capability_lists_without_reading_body_as_build_version() {
    let old = LegacyCompatibleGameSnapshotHeader {
        product_magic: SNAPSHOT_PRODUCT_MAGIC,
        envelope_version: 1,
        layout: 459,
        description: "Legacy campaign".into(),
        map_hash: 0x1122_3344,
        rules_hash: 0x5566_7788,
        tick: 42,
        save_timestamp: 1234,
        map_name: "LEGACY.MAP".into(),
        compatibility: RulesCompatibility::default(),
    };
    let mut bytes = save_codec::serialize(&old).unwrap();
    // First bytes of the version 1 body would be read as a String length and
    // payload by the current header decoder.
    bytes.extend_from_slice(&1u64.to_le_bytes());
    bytes.push(b'x');
    bytes.extend_from_slice(&[0; 16]);
    let header = GameSnapshot::read_metadata(&bytes).expect("v1 capability header");
    assert_eq!(header.layout, 459);
    assert_eq!(header.description, "Legacy campaign");
    assert_eq!(header.map_hash, 0x1122_3344);
    assert_eq!(header.rules_hash, 0x5566_7788);
    assert_eq!(header.tick, 42);
    assert_eq!(header.save_timestamp, 1234);
    assert_eq!(header.map_name, "LEGACY.MAP");
    assert_eq!(header.compatibility, RulesCompatibility::default());
    assert!(header.build_version.is_empty());
}

#[test]
fn snapshot_capability_rejects_foreign_mode_before_body_decode() {
    let bytes = GameSnapshot::save_validated(&Simulation::new(), 0, 0, "synthetic", 0);
    let mut header = GameSnapshot::read_header(&bytes).unwrap();
    // Flip every capability bit: the result is a foreign mode for any build.
    // No build records the Ares, NPatch or retired VeraX bits any more, so
    // those flip to set.
    header.compatibility =
        RulesCompatibility::from_capabilities(true, !crate::rules::PHOBOS_ENABLED, true, true);
    // A complete header with no body proves capability admission runs before
    // Simulation deserialization, even without bound scenario resources.
    let bytes = save_codec::serialize(&header).unwrap();
    for result in [
        GameSnapshot::load(&bytes),
        GameSnapshot::load_with_resources(&bytes),
    ] {
        assert!(matches!(
            result,
            Err(SnapshotError::CapabilityMismatch { expected, found })
                if expected == RulesCompatibility::default() && found == header.compatibility
        ));
    }
    let metadata = GameSnapshot::read_metadata(&bytes).unwrap();
    assert_eq!(metadata.compatibility, header.compatibility);
    assert!(!metadata.is_compatible());
}

#[test]
fn snapshot_capability_keeps_legacy_metadata_readable_without_admitting_it() {
    let bytes = save_codec::serialize(&(
        SNAPSHOT_PRODUCT_MAGIC,
        1_u32,
        457_u32,
        "older layout",
        1_u64,
        2_u64,
        3_u64,
        4_u64,
        "OLD.MAP",
    ))
    .unwrap();
    let header = GameSnapshot::read_metadata(&bytes).unwrap();
    assert_eq!(header.layout, 457);
    assert_eq!(header.description, "older layout");
    assert_eq!(header.map_name, "OLD.MAP");
    assert!(!header.is_compatible());
    assert!(matches!(
        GameSnapshot::read_header(&bytes),
        Err(SnapshotError::EnvelopeVersionMismatch { found: 1, .. })
    ));
}

#[test]
fn previous_snapshot_version_stays_listed_and_refuses_body_load() {
    let bytes = GameSnapshot::save_validated(&Simulation::new(), 0, 0, "previous", 0);
    let mut header = GameSnapshot::read_header(&bytes).unwrap();
    header.envelope_version = 1;
    // Keep the current layout id to prove the outer version itself gates
    // admission before the loader can ask the decoder for a body.
    let bytes = save_codec::serialize(&header).unwrap();
    assert!(matches!(
        GameSnapshot::load_with_resources(&bytes),
        Err(SnapshotError::EnvelopeVersionMismatch {
            expected: 2,
            found: 1,
        })
    ));
    let metadata = GameSnapshot::read_metadata(&bytes).unwrap();
    assert_eq!(metadata.description, "previous");
    assert!(!metadata.is_compatible());
}

#[test]
fn classify_save_layout_routes_all_supported_and_rejected_preambles() {
    assert_eq!(
        classify_save_layout(SNAPSHOT_ENVELOPE_VERSION, snapshot_layout()),
        SaveLayoutRoute::Current
    );
    for layout in early_columns::LAYOUTS {
        assert_eq!(
            classify_save_layout(3, layout),
            SaveLayoutRoute::EarlyColumns(layout)
        );
        assert_eq!(
            classify_save_layout(SNAPSHOT_ENVELOPE_VERSION, layout),
            SaveLayoutRoute::LayoutMismatch { found: layout }
        );
    }
    assert_eq!(
        classify_save_layout(3, snapshot_layout()),
        SaveLayoutRoute::UnsupportedVersion { found: 3 }
    );
    assert_eq!(
        classify_save_layout(1, 458),
        SaveLayoutRoute::LegacyMetadataOnly {
            pre_capability: true
        }
    );
    assert_eq!(
        classify_save_layout(1, 459),
        SaveLayoutRoute::LegacyMetadataOnly {
            pre_capability: false
        }
    );
    assert_eq!(
        classify_save_layout(1, snapshot_layout()),
        SaveLayoutRoute::LegacyMetadataOnly {
            pre_capability: false
        }
    );
    assert_eq!(
        classify_save_layout(SNAPSHOT_ENVELOPE_VERSION, 0xDEAD_BEEF),
        SaveLayoutRoute::LayoutMismatch { found: 0xDEAD_BEEF }
    );
    assert_eq!(
        classify_save_layout(99, snapshot_layout()),
        SaveLayoutRoute::UnsupportedVersion { found: 99 }
    );
}

#[test]
fn stock_offline_modes_and_custom_rules_survive_snapshot() {
    use crate::rules::rule_policy::{AllowWinTagsPolicy, RulePolicy};
    use crate::sim::scenario_session::{ExecutionTopology, ScenarioDescriptor, ScenarioGameMode};

    let save = |sim: &Simulation| {
        GameSnapshot::save_validated_with_presentation(
            sim,
            0,
            0,
            "offline rules",
            0,
            &[],
            &[],
            None,
            None,
            None,
            None,
        )
    };
    for (raw_mode, rule_policy) in [
        (0, RulePolicy::stock_campaign()),
        (5, RulePolicy::stock_multiplayer()),
    ] {
        let sim = Simulation::synthetic(
            0,
            &ScenarioDescriptor {
                rule_policy,
                ..Default::default()
            },
        );
        let bytes = save(&sim).unwrap();
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(
            restored.session().game_mode(),
            ScenarioGameMode::from_game_mode(raw_mode),
        );
        assert_eq!(
            restored.session().execution_topology(),
            ExecutionTopology::LocalOffline
        );
        assert_eq!(restored.session().rule_policy(), rule_policy);
        assert_eq!(restored.state_hash(), sim.state_hash());
    }

    let custom =
        RulePolicy::stock_multiplayer().with_allow_win_tags(AllowWinTagsPolicy::RequireClear);
    let mut sim = Simulation::synthetic(
        0,
        &ScenarioDescriptor {
            rule_policy: custom,
            ..Default::default()
        },
    );
    assert_eq!(sim.session().rule_policy(), custom);
    let mode = ScenarioGameMode::from_game_mode(5);
    let class = crate::skirmish_modes::MpModeClass::Battle;
    let mut stock = sim.clone();
    stock.install_session_mode(mode);
    stock
        .session_mut_for_test()
        .install_multiplayer_house_identity(class, vec![]);
    sim.install_session_admission(mode, Some(class), custom);
    sim.session_mut_for_test()
        .install_multiplayer_house_identity(class, vec![]);
    assert_eq!(sim.session().rule_policy(), custom);
    assert_ne!(sim.state_hash(), stock.state_hash());
    let bytes = save(&sim).unwrap();
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.session().rule_policy(), custom);
    assert_eq!(restored.state_hash(), sim.state_hash());
}

#[test]
fn custom_rules_and_canonical_control_grants_survive_snapshot() {
    use crate::rules::rule_policy::AllowWinTagsPolicy;
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel, ControlScope};
    use crate::sim::scenario_session::ScenarioGameMode;

    let mut sim = Simulation::with_seed(29);
    for (name, human) in [("Shared", true), ("Third", false)] {
        let owner = sim.intern(name);
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, human, 0, 1,
            ));
    }
    sim.install_session_mode(ScenarioGameMode::Lan);
    let class = crate::skirmish_modes::MpModeClass::Battle;
    let policy = sim
        .session()
        .rule_policy()
        .with_allow_win_tags(AllowWinTagsPolicy::RequireClear);
    sim.install_session_admission(ScenarioGameMode::Lan, Some(class), policy);
    let policy = sim.session().rule_policy();
    sim.session_mut_for_test().install_network_timing(73);
    sim.session_mut_for_test()
        .install_shared_house_sources(vec![0, 0], Some(0));
    sim.scenario_rng_mut_for_test().next_u32();
    sim.scenario_rng_mut_for_test().next_u32();
    sim.mapgen_rng_mut_for_test().next_u32();
    let stock = sim.state_hash();
    let units = ControlGrant {
        source: 1,
        house: 1,
        level: ControlGrantLevel::UnitsOnly,
    };
    let full = ControlGrant {
        source: 0,
        level: ControlGrantLevel::FullControl,
        ..units
    };
    let mut equivalent = sim.clone();
    sim.install_control_grants(vec![units, full]).unwrap();
    equivalent
        .install_control_grants(vec![full, units, full])
        .unwrap();
    assert_ne!(sim.state_hash(), stock);
    let granted = sim.state_hash();
    assert_eq!(equivalent.state_hash(), granted);
    let target = sim.interner().get("Third").unwrap();
    assert_eq!(
        sim.control_scope_for_source(0, target),
        ControlScope::FullControl
    );
    assert_eq!(
        sim.control_scope_for_source(1, target),
        ControlScope::UnitsOnly
    );
    sim.session_mut_for_test()
        .install_shared_house_sources(vec![0, 0], Some(1));
    assert_eq!(sim.state_hash(), granted);

    let bytes = GameSnapshot::save_validated_with_presentation(
        &sim,
        1,
        2,
        "custom policy and grants",
        0,
        &[],
        &[],
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let mut restored = GameSnapshot::load_validated(&bytes, 1, 2, sim.session().map_name())
        .unwrap()
        .sim;
    restored.retain_player_load_process_for_test(crate::sim::world::SnapshotProcessState::Cold(
        &crate::sim::rng::MainRng::new(79),
    ));
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.session().seed(), 29);
    assert_eq!(restored.session().rule_policy(), policy);
    assert_eq!(restored.session().local_shared_house_source(), Some(1));
    assert_eq!(restored.state_hash(), granted);
    assert_eq!(
        sim.session().rule_policy().allow_win_tags(),
        AllowWinTagsPolicy::RequireClear
    );
    assert_eq!(
        restored.control_scope_for_source(0, target),
        ControlScope::FullControl
    );
    assert_eq!(
        restored.control_scope_for_source(1, target),
        ControlScope::UnitsOnly
    );
}

#[test]
fn custom_player_file_resumes_live_navigation_and_fallback_cell() {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::rules::rule_policy::AllowWinTagsPolicy;
    use crate::sim::cell_rect::PlayfieldBounds;
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
    use crate::sim::occupancy::RawCellKey;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::radiation::RadDetonation;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::SnapshotProcessState;

    let resources = crate::sim::runtime::SimResources::empty();
    let rules = &resources.rules;
    let mut live = Simulation::with_seed(29);
    let local = live.intern("Shared");
    let delegated = live.intern("Delegate");
    for (owner, human) in [(local, true), (delegated, false)] {
        live.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, human, 0, 1,
            ));
    }
    let mode = ScenarioGameMode::Lan;
    let policy = mode
        .stock_rule_policy(None)
        .with_allow_win_tags(AllowWinTagsPolicy::RequireClear);
    live.install_session_admission(mode, None, policy);
    live.session_mut_for_test().install_network_timing(20);
    live.session_mut_for_test()
        .install_shared_house_sources(vec![0, 0], Some(0));
    live.install_control_grants(vec![ControlGrant {
        source: 0,
        house: 1,
        level: ControlGrantLevel::FullControl,
    }])
    .unwrap();
    intern_rule_type_ids(live.interner_mut_for_test(), rules);
    live.resolve_type_handles(rules);
    let template = flat_terrain(16, 16);
    live.install_resolved_terrain_for_new_map(flat_terrain(16, 16));
    *live.overlay_grid_mut_for_test() = Some(OverlayGrid::new(16, 16));
    let bounds = PlayfieldBounds {
        base: 8,
        off_fc: -1_000,
        off_100: -1_000,
        off_104: 2_000,
        off_108: 2_000,
    };
    live.set_playfield_bounds_for_test(Some(bounds));
    live.set_playfield_size_height_for_test(Some(8));
    live.restore_map_authority_after_snapshot_load(rules, rules.overlay_registry(), None)
        .unwrap();
    let before_slots = live
        .zone_grid()
        .unwrap()
        .hierarchy_for(MovementZone::Normal)
        .unwrap()
        .level(1)
        .unwrap()
        .record_slot_count();
    live.repair_zone_hierarchy_around_cell_for_test((5, 5), Some(bounds));
    let after_slots = live
        .zone_grid()
        .unwrap()
        .hierarchy_for(MovementZone::Normal)
        .unwrap()
        .level(1)
        .unwrap()
        .record_slot_count();
    assert!(
        after_slots > before_slots,
        "live topology repair retains ordered history"
    );
    let land = template
        .capture_user_saved_template(live.resolved_terrain().unwrap())
        .unwrap()
        .user_load_land_values()
        .unwrap();

    live.reserve_base_cell_for_test(-1, -1, 0);
    let dummy_state_words = {
        let dummy = live.effective_shared_cell_dummy_for_test();
        dummy.stamp_coord(-2, 7);
        dummy.set_level_slope(-7, 11);
        dummy.write_native_anchor(Some(NativeCellIdentity::Dummy));
        dummy.adjust_neighbor_count(true);
        dummy.state_words()
    };
    live.raw_cell_occupation_mut_for_test().write_occupant(
        RawCellKey::Dummy,
        MovementLayer::Ground,
        1 << 3,
        Some(delegated),
        true,
    );
    live.apply_radiation_detonation_for_test(
        RadDetonation {
            rx: 6,
            ry: 6,
            rad_level: 20,
            spread: 1,
            rad_type: None,
            firing_house: None,
            invoker: None,
        },
        "TEMPERATE",
        rules,
    );
    assert_ne!(live.base_reservations_dummy_mask_for_test(), 0);
    let mut outgoing = Simulation::new();
    outgoing.raw_cell_occupation_mut_for_test().write_occupant(
        RawCellKey::Dummy,
        MovementLayer::Bridge,
        1 << 4,
        None,
        true,
    );

    let bytes = GameSnapshot::save_validated(&live, 1, 2, "custom map history", 0);
    let snapshot = GameSnapshot::load_validated(&bytes, 1, 2, live.session().map_name()).unwrap();
    let (restored, _) = snapshot
        .restore_player_world(
            SnapshotProcessState::Live(&outgoing),
            rules,
            template,
            Default::default(),
            PlayerSaveCells::Saved {
                land,
                prepare_assets: &mut |_, _, _| Ok(()),
            },
        )
        .unwrap();
    assert_eq!(
        restored
            .effective_shared_cell_dummy_for_test()
            .state_words(),
        dummy_state_words
    );
    assert_eq!(
        restored.raw_cell_occupation_for_test().dummy_for_hash(),
        live.raw_cell_occupation_for_test().dummy_for_hash()
    );
    assert_zone_grids_equivalent(restored.zone_grid().unwrap(), live.zone_grid().unwrap());
    assert_eq!(restored.state_hash(), live.state_hash());
}

#[test]
fn exact_network_mode_timing_and_observer_identity_survive_snapshot() {
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::skirmish_modes::MpModeClass;
    for (mode, class, cooperative) in [
        (ScenarioGameMode::Lan, MpModeClass::Battle, false),
        (ScenarioGameMode::Wol, MpModeClass::Cooperative, true),
    ] {
        // Native Scenario load reseeds the RNG to zero. Isolate the
        // persisted session fields from that intentional load-time change.
        let mut sim = Simulation::with_seed(0);
        let owner = sim.intern(if cooperative { "Player" } else { "Observer" });
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 1,
            ));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.session_mut_for_test().set_game_mode(mode);
        sim.session_mut_for_test().install_network_timing(73);
        let observers = if cooperative { vec![] } else { vec![owner] };
        sim.session_mut_for_test()
            .install_multiplayer_house_identity(class, observers.clone());
        let mut header = crate::map::preview::ScenarioStartHeader::default();
        header.read_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[Header]\nNumCoopHumanStartSpots=2\n",
        ));
        sim.session_mut_for_test().install_start_header(header);
        let bytes = GameSnapshot::save(&sim, 0, 0, "network-mode", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(restored.session().game_mode(), mode);
        assert!(restored.session().execution_topology().is_lockstep());
        assert_eq!(
            restored.session().start_header().coop_human_start_spots(),
            2
        );
        assert_eq!(restored.session().network_max_ahead_frames(), Some(73));
        assert_eq!(restored.session().observer_houses(), observers.as_slice());
        assert_eq!(restored.session().multiplayer_mode_class(), Some(class));
        assert_eq!(
            restored.session().rule_policy().shared_allied_victory(),
            cooperative,
        );
        assert_eq!(
            restored
                .session()
                .rule_policy()
                .skips_network_score_dialog(),
            cooperative,
        );
        assert_eq!(restored.state_hash(), sim.state_hash());
    }
}

#[test]
fn network_local_view_identity_round_trips_outside_shared_hash() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let mut sim = Simulation::with_seed(0);
    let owner = sim.intern("SharedPlayer");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 1,
        ));
    sim.session_mut_for_test()
        .install_current_house(Some(owner));
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Lan);
    sim.session_mut_for_test().install_network_timing(73);
    sim.session_mut_for_test()
        .install_network_command_timing(0, std::num::NonZeroU8::MIN, [0, 1]);
    sim.session_mut_for_test()
        .install_multiplayer_house_identity(crate::skirmish_modes::MpModeClass::Battle, vec![]);
    sim.session_mut_for_test()
        .install_shared_house_sources(vec![0, 0], Some(0));
    let shared_hash = sim.state_hash();

    sim.session_mut_for_test()
        .install_shared_house_sources(vec![0, 0], Some(1));
    sim.install_watcher();
    assert!(sim.observe());
    assert_eq!(sim.state_hash(), shared_hash);

    let bytes = GameSnapshot::save(&sim, 0, 0, "network-local-view", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    let view = restored.session().local_view_identity();
    assert_eq!(view.current_house, Some(owner));
    assert_eq!(view.shared_house_source, Some(1));
    assert!(view.watching);
    assert!(view.observer_sidebar);
    assert_eq!(restored.state_hash(), shared_hash);
}

#[test]
fn current_house_is_saved_client_input_with_validated_reference() {
    let mut sim = Simulation::with_seed(0);
    let mut owners = Vec::new();
    for name in ["First", "Second"] {
        let owner = sim.intern(name);
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 1,
            ));
        owners.push(owner);
    }
    let shared_hash = sim.state_hash();
    let rng = sim.rng_state();
    let mut saved_identities = Vec::new();
    for owner in owners.iter().copied() {
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        assert_eq!(sim.state_hash(), shared_hash);
        assert_eq!(sim.rng_state(), rng);
        let bytes = GameSnapshot::save(&sim, 0, 0, "current-house", 0);
        let mut restored = GameSnapshot::load(&bytes).expect("current schema").sim;
        restored
            .restore_after_snapshot_load()
            .expect("valid House input");
        assert_eq!(restored.session().current_house(), Some(owner));
        assert_eq!(restored.state_hash(), shared_hash);
        saved_identities.push(restored.session().current_house());
        assert_eq!(restored.session().current_house(), Some(owner));
        assert_eq!(restored.state_hash(), shared_hash);
        assert_eq!(restored.rng_state(), rng);
    }
    assert_ne!(saved_identities[0], saved_identities[1]);

    let missing = sim.intern("Missing");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(missing));
    assert_eq!(
        sim.restore_after_snapshot_load(),
        Err(SnapshotRestoreError::InvalidCurrentHouse { owner: missing })
    );
}

/// A save holds its match's speed, which SpeedNormalize reads as a table
/// column. A speed with no column refuses the load before anything reads it;
/// column 7 and the 90-tick preset still load.
#[test]
fn a_saved_game_speed_without_a_speed_normalize_column_refuses_the_load() {
    for (speed, refused) in [(7, false), (8, false), (9, true), (-1, true)] {
        let mut sim = Simulation::new();
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .game_speed = speed;
        let bytes = GameSnapshot::save(&sim, 0, 0, "game-speed", 0);
        let mut restored = GameSnapshot::load(&bytes).expect("current schema").sim;
        assert_eq!(
            restored.restore_after_snapshot_load().err(),
            refused.then_some(SnapshotRestoreError::InvalidGameSpeed { speed }),
            "GameSpeed {speed}"
        );
    }
}

#[test]
fn scenario_side_snapshot_matches_original_signed_retention() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/eva_selection.json",
    ))
    .unwrap();
    // Native Scenario Load reseeds its saved RNG to0. Isolate Side
    // persistence from that independently established load behavior.
    let mut sim = Simulation::with_seed(0);
    let owner = sim.intern("DifferentHouseSide");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            owner, 2, None, true, 0, 1,
        ));
    sim.session_mut_for_test()
        .install_current_house(Some(owner));
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    for row in corpus["scenario_round_trips"].as_array().unwrap() {
        sim.session_mut_for_test()
            .install_scenario_side(row["input_side"].as_i64().unwrap() as i32);
        assert_eq!(sim.state_hash(), hash);
        assert_eq!(sim.rng_state(), rng);
        let bytes = GameSnapshot::save(&sim, 0, 0, "scenario-side", 0);
        sim.session_mut_for_test()
            .install_scenario_side(row["overwritten_before_load"].as_i64().unwrap() as i32);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(
            restored.session().scenario_side(),
            row["restored_side"].as_i64().unwrap() as i32
        );
        assert_eq!(restored.session().current_house(), Some(owner));
        assert_eq!(restored.houses()[&owner].side_index(), 2);
        assert_eq!(
            restored.state_hash(),
            hash,
            "client presentation input is not shared CRC state"
        );
        assert_eq!(restored.rng_state(), rng);
    }
}

/// Every saved type traces to one description, and its id can never equal
/// a counter from the hand-kept scheme.
// Unoptimized, the trace's frames hold about 1.9 MiB of whole snapshots and
// worlds, which leaves a body on libtest's 2 MiB thread next to nothing.
#[test]
fn legacy_brutal_save_converts_without_player_rules() {
    use crate::sim::snapshot::migration;
    crate::test_fixture::on_game_stack(|| {
        let mut frozen = crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/vera-commander-7c6657113.sav",
        )
        .to_vec();
        migration::migrate(&mut frozen).unwrap();
        let recorded = GameSnapshot::load_with_resources(&frozen)
            .unwrap()
            .into_simulation_for_test();
        assert!(
            !recorded
                .session()
                .rule_policy()
                .vera_commander_player_rules()
        );
    });
}

#[test]
fn snapshot_layout_describes_every_saved_type() {
    crate::test_fixture::on_game_stack(|| {
        let description = save_codec::layout::describe::<GameSnapshot>()
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(description.starts_with("GameSnapshot\n"));
        assert!(description.contains("\nSimulation struct{"));
        assert_ne!(super::snapshot_layout() & 0x8000_0000, 0);
        assert_eq!(super::snapshot_layout(), super::snapshot_layout());
    });
}

#[test]
fn envelope_prefix_structs_match_game_snapshot_layout_order() {
    crate::test_fixture::on_game_stack(|| {
        let struct_fields = |desc: &str, name: &str| -> Vec<String> {
            let prefix = format!("{name} struct{{");
            let line = desc
                .lines()
                .find(|line| line.starts_with(&prefix))
                .unwrap_or_else(|| panic!("missing {name} in layout description"));
            let inner = line
                .strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix('}'))
                .expect("well-formed struct layout line");
            let mut fields = Vec::new();
            let mut depth = 0usize;
            let mut start = 0usize;
            for (idx, ch) in inner.char_indices() {
                match ch {
                    '(' | '<' | '{' => depth += 1,
                    ')' | '>' | '}' => depth = depth.saturating_sub(1),
                    ',' if depth == 0 => {
                        fields.push(inner[start..idx].to_owned());
                        start = idx + 1;
                    }
                    _ => {}
                }
            }
            if start < inner.len() {
                fields.push(inner[start..].to_owned());
            }
            fields
        };

        let snapshot_desc = save_codec::layout::describe::<GameSnapshot>().unwrap();
        let header_desc = save_codec::layout::describe::<GameSnapshotHeader>().unwrap();
        let preamble_desc = save_codec::layout::describe::<GameSnapshotPreamble>().unwrap();
        let legacy_desc = save_codec::layout::describe::<LegacyGameSnapshotHeader>().unwrap();
        let legacy_compatible_desc =
            save_codec::layout::describe::<LegacyCompatibleGameSnapshotHeader>().unwrap();

        let snapshot_fields = struct_fields(&snapshot_desc, "GameSnapshot");
        let header_fields = struct_fields(&header_desc, "GameSnapshotHeader");
        let preamble_fields = struct_fields(&preamble_desc, "GameSnapshotPreamble");
        let legacy_fields = struct_fields(&legacy_desc, "LegacyGameSnapshotHeader");
        let legacy_compatible_fields = struct_fields(
            &legacy_compatible_desc,
            "LegacyCompatibleGameSnapshotHeader",
        );

        assert_eq!(
            &header_fields[..preamble_fields.len()],
            preamble_fields.as_slice(),
            "GameSnapshotPreamble must be an exact prefix of GameSnapshotHeader"
        );
        assert_eq!(
            &snapshot_fields[..header_fields.len()],
            header_fields.as_slice(),
            "GameSnapshotHeader must be an exact prefix of GameSnapshot"
        );
        // LegacyGameSnapshotHeader is frozen for pre-459 v1 saves (every
        // GameSnapshotHeader prefix field except `compatibility` and
        // `build_version`, with `layout` originally named `version`). Compare
        // full `name:type` pairs so same-type field reorders cannot slip past.
        assert_eq!(
            legacy_fields.len(),
            header_fields.len() - 2,
            "LegacyGameSnapshotHeader must keep its frozen 9-field v1 prefix"
        );
        let normalized_legacy: Vec<String> = legacy_fields
            .iter()
            .map(|entry| {
                if entry == "version:u32" {
                    "layout:u32".to_owned()
                } else {
                    entry.clone()
                }
            })
            .collect();
        assert_eq!(
            normalized_legacy.as_slice(),
            &header_fields[..legacy_fields.len()],
            "LegacyGameSnapshotHeader field names and types must match GameSnapshotHeader prefix"
        );
        assert_eq!(
            legacy_compatible_fields.len(),
            header_fields.len() - 1,
            "LegacyCompatibleGameSnapshotHeader must keep its frozen 10-field v1 prefix"
        );
        assert_eq!(
            legacy_compatible_fields.as_slice(),
            &header_fields[..legacy_compatible_fields.len()],
            "LegacyCompatibleGameSnapshotHeader field names and types must match GameSnapshotHeader prefix"
        );
    });
}
