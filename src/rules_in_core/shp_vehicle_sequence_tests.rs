//! The tests of `rules::shp_vehicle_sequence` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::rules::animation_sequence::FootBodyCadence;
use crate::rules::animation_sequence::SequenceKind;
use crate::rules::animation_sequence::SequenceSet;
use crate::rules::animation_sequence::ShpVehicleTurret;
use crate::rules::art_data::ArtEntry;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerKind;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;
use crate::rules::shp_vehicle_sequence::*;
use crate::rules_in_core::mirage_disguise_tests::cached_sections;

const TEST_CADENCE: FootBodyCadence = FootBodyCadence {
    walk_rate: 3,
    idle_rate: 1,
};

fn native_corpus() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/mirage_disguise.json")
}

#[test]
fn mirage_unit_art_reader_matches_original_retained_controls() {
    let corpus = native_corpus();
    let controls = corpus["unit_art_controls"].as_array().unwrap();
    assert_eq!(controls.len(), 17);
    for row in controls {
        let prior = &row["input"]["prior"];
        assert_eq!(prior, &row["before"], "declared native supplied boundary");
        let mut state: UnitShpReadState = serde_json::from_value(prior.clone()).unwrap();
        let art = cached_sections(&row["input"]["sections"]);
        state.read_pass(
            art.section_or_empty("RTNK"),
            prior["turret"].as_i64().unwrap() != 0,
        );
        let expected: UnitShpReadState = serde_json::from_value(row["after"].clone()).unwrap();
        assert_eq!(state, expected, "{}", row["name"]);
    }
}

#[test]
fn mirage_unit_art_constructor_and_ordered_layers_match_original() {
    let corpus = native_corpus();
    let initialization = &corpus["initialization"];
    let expected: UnitShpReadState =
        serde_json::from_value(initialization["unit_art_constructor"].clone()).unwrap();
    assert_eq!(UnitShpReadState::default(), expected);
    let art = cached_sections(&initialization["art_input"]["sections"]);
    // The original fixture constructed MGTK before its recorded reads.
    // A registry-only pass produces that same no-body boundary in VERA.
    let mut layers = RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=MGTK\n"));
    for source in initialization["layers"].as_array().unwrap() {
        if source["absent"] == true {
            continue;
        }
        let kind = match source["file"].as_str().unwrap() {
            "RULESMD.INI" => RulesLayerKind::RulesMd,
            "LANGRULE.INI" => RulesLayerKind::LangRule,
            "MPBattleMD.ini" => RulesLayerKind::GameMode,
            "XMP03T4.MAP" => RulesLayerKind::Scenario,
            other => panic!("unknown recorded Unit rules source {other}"),
        };
        layers.push(kind, cached_sections(&source["sections"]));
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        let expected: UnitShpReadState =
            serde_json::from_value(source["unit_art"].clone()).unwrap();
        assert_eq!(
            rules.unit_shp_read_state("MGTK"),
            Some(&expected),
            "{}",
            source["file"]
        );
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        assert_eq!(
            rules.unit_shp_read_state("MGTK"),
            Some(&expected),
            "asset installation cannot execute another Unit ART read"
        );
        assert_eq!(
            i32::from(
                rules
                    .animation_sequence("MGTK")
                    .unwrap()
                    .get(&SequenceKind::Stand)
                    .unwrap()
                    .facings
            ),
            expected.facings,
            "catalog uses retained type layout"
        );
    }
}

#[test]
fn mirage_unit_art_retains_defaults_across_turret_image_and_absent_body_passes() {
    let art = IniFile::from_str("[FIRST]\nVoxel=yes\n[SECOND]\nVoxel=yes\n");
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nImage=FIRST\nTurret=no\n",
    ));
    let first = layers.process_with_fixed_art(&art).unwrap();
    let first_state = *first.unit_shp_read_states().next().unwrap().1;
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[UNIT]\nImage=SECOND\nTurret=yes\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Other]\nKey=1\n"),
    );
    let final_pass = layers.process_with_fixed_art(&art).unwrap();
    assert_eq!(
        final_pass.unit_shp_read_states().next().unwrap().1,
        &first_state,
        "later turret and omitted ART keys retain current defaults; absent Rules body skips ART"
    );
}

fn build_test(art: &ArtEntry) -> SequenceSet {
    build_test_with_turret(art, false)
}

fn build_test_with_turret(art: &ArtEntry, has_turret: bool) -> SequenceSet {
    let mut source = format!("[IMAGE]\nFacings={}\n", art.shp_facings);
    for (key, value) in [
        ("WalkFrames", art.walk_frames),
        ("FiringFrames", art.firing_frames),
        ("StandingFrames", art.standing_frames),
    ] {
        if let Some(value) = value {
            source.push_str(&format!("{key}={value}\n"));
        }
    }
    let ini = IniFile::from_str(&source);
    let mut native = UnitShpReadState::default();
    native.read_pass(ini.section_or_empty("IMAGE"), has_turret);
    build_shp_vehicle_sequences(art, TEST_CADENCE, Some(&native), has_turret)
}

#[test]
fn a_turreted_shp_unit_appends_its_thirty_two_facing_frames() {
    // A walker: Voxel=no, Turret=yes, Facings=8, WalkFrames=22,
    // no standing or firing block. Its SHP carries the walk block in
    // 0..175 and a 32-frame turret rotation in 176..207 before the shadow
    // half, the layout the unit SHP convention puts after the body blocks.
    let walker = make_art_entry(Some(22), None);
    let turreted = build_test_with_turret(&walker, true);
    assert_eq!(
        turreted.shp_vehicle_turret(),
        Some(ShpVehicleTurret {
            start_frame: 176,
            facings: 32,
        })
    );

    // A `Turret=no` body has no turret block. A standing block does not
    // move the ring: 0x0073CD03 adds only `WalkFrames * 8`.
    assert_eq!(build_test(&walker).shp_vehicle_turret(), None);
    let mut with_standing = make_art_entry(Some(22), None);
    with_standing.standing_frames = Some(4);
    assert_eq!(
        build_test_with_turret(&with_standing, true)
            .shp_vehicle_turret()
            .map(|turret| turret.start_frame),
        Some(176),
        "the ring starts at WalkFrames * 8 whatever else the layout holds"
    );
}

/// A still body whose Foot occupation enable (`+0x6B6`) is clear draws
/// its bare facing bucket, not its Stand image (`0x0073C6D5..0x0073C6DD`).
#[test]
fn a_still_body_off_its_occupation_draws_the_bare_bucket() {
    let mut set = build_test(&make_art_entry(Some(2), None));
    // A nonzero IdleRate walks first (`0x0073C69D..0x0073C6AB`).
    set.set_shp_vehicle_cadence(FootBodyCadence {
        walk_rate: 3,
        idle_rate: 0,
    });
    let image = |occupation| {
        crate::sim::animation::resolve_shp_vehicle_body_frame(&set, 3, 0, -1, -1, false, occupation)
    };
    assert_eq!(
        image(true),
        Some(6),
        "Stand: StartWalkFrame + WalkFrames * bucket"
    );
    assert_eq!(image(false), Some(3));
}

fn make_art_entry(walk: Option<u16>, firing: Option<u16>) -> ArtEntry {
    ArtEntry {
        picture: None,
        picture_size: None,
        model: None,
        image: None,
        cameo: None,
        alt_cameo: None,
        cameo_pcx: None,
        alt_cameo_pcx: None,
        cameo_picture: None,
        alt_cameo_picture: None,
        cameo_palette: None,
        new_theater: false,
        theater: false,
        scorch: false,
        crater: false,
        force_big_craters: false,
        frame_width: 30,
        frame_height: 30,
        voxel: false,
        turret_offset: [0, 0, 0],
        y_draw_offset: 0,
        x_draw_offset: 0,
        use_turret_shadow: false,
        weapon1_turret_locked: false,
        building_anims: Vec::new(),
        building_anim_power: [Default::default(); 21],
        building_gate_stages: 9,
        building_body_ranges: [[0, 1, 0]; 4],
        buildup: None,
        foundation: None,
        bib_shape: None,
        factory_door: Default::default(),
        palette: None,
        sequence: None,
        second_spawn_offset: Default::default(),
        primary_fire_pixel_offset: None,
        secondary_fire_pixel_offset: None,
        primary_fire_dual_offset: false,
        is_anim_delayed_fire: false,
        is_anim_delayed_burst: true,
        silo_damage: false,
        phobos_aircraft_docking_dir_default_to_pose_dir: None,
        refinery_use_normal_active_anim: false,
        z_shape_point_move_on_buildup: false,
        delayed_fire_delay: 0,
        walk_frames: walk,
        firing_frames: firing,
        standing_frames: None,
        shp_facings: 8,
        extra_light: 0,
        terrain_palette: false,
        use_buffer: false,
        disable_voxel_cache: false,
        disable_shadow_cache: false,
        can_be_hidden: true,
        queueing_cell: [0, 0],
        pads: Vec::new(),
        damage_fire_offsets: Vec::new(),
        height: 0,
        muzzle_flash_positions: Vec::new(),
        add_occupy: [None; crate::rules::object_type::HIDDEN_OCCUPY_SLOT_COUNT],
        remove_occupy: [None; crate::rules::object_type::HIDDEN_OCCUPY_SLOT_COUNT],
        deploy_frames: None,
        undeploy_frames: None,
        deployed_fire_frames: None,
        z_shape_point_move: (0, 0),
        normal_z_adjust: 0,
        building_double_thick: false,
        phobos_turret_shadow: None,
        phobos_shadow_indices: Vec::new(),
        phobos_shadow_index_frame: 0,
        phobos_shadow_indices_frames: Vec::new(),
        phobos_shadow_size_characteristic_height: None,
        kratos_extra_fire_flh: Default::default(),
        laser_trail_types: Vec::new(),
        laser_trail_attachments: Vec::new(),
    }
}

/// Last frame the derived layout occupies, i.e. the first frame of the
/// death block. For a body with no death frames this must land exactly on
/// the retail file's body-half boundary — the layout is contiguous, so any
/// orphan frames left over mean a block was mis-sized.
fn body_frames_used(set: &SequenceSet, facings: u16) -> u16 {
    let block_end = |kind: &SequenceKind| {
        set.get(kind)
            .map(|d| d.start_frame + d.facing_multiplier * facings)
            .unwrap_or(0)
    };
    block_end(&SequenceKind::Walk)
        .max(block_end(&SequenceKind::Stand))
        .max(block_end(&SequenceKind::Attack))
}

#[test]
fn test_dolphin_sequences() {
    // DLPH: WalkFrames=6, FiringFrames=6, 8 facings, no StandingFrames key.
    // FiringFrames > 0 forces StandingFrames to 1, so:
    //   StartWalkFrame=0, StartStandFrame=6*8=48, StartFiringFrame=(6+1)*8=56.
    // Layout: walk 0..=47, stand 48..=55, firing 56..=103. DLPH.SHP has 232
    // frames = 116 body, leaving 104..=115 for the death block — which is
    // exactly the native StartDeathFrame of (6+6+1)*8 = 104.
    let art = make_art_entry(Some(6), Some(6));
    let set = build_test(&art);
    assert_eq!(set.shp_vehicle_cadence(), Some(TEST_CADENCE));

    let walk = set.get(&SequenceKind::Walk).expect("Walk");
    assert_eq!(walk.start_frame, 0, "walk block must occupy frame 0");
    assert_eq!(walk.frame_count, 6);
    assert_eq!(walk.facing_multiplier, 6);
    assert_eq!(walk.facings, 8);
    assert_eq!(walk.frame_delay, 1);

    let stand = set.get(&SequenceKind::Stand).expect("Stand");
    assert_eq!(stand.start_frame, 48, "WalkFrames * Facings");
    assert_eq!(stand.frame_count, 1);
    assert_eq!(stand.facing_multiplier, 1);
    assert_eq!(stand.frame_delay, 1);

    let attack = set.get(&SequenceKind::Attack).expect("Attack");
    assert_eq!(
        attack.start_frame, 56,
        "(WalkFrames + StandingFrames) * Facings"
    );
    assert_eq!(attack.frame_count, 6);
    assert_eq!(attack.facing_multiplier, 6);

    assert_eq!(body_frames_used(&set, 8), 104, "native StartDeathFrame");
}

#[test]
fn test_explicit_standing_frames_overrides_the_forced_one() {
    // No stock SHP vehicle declares StandingFrames, but an explicit value
    // replaces the forced 1 and widens the block between walk and firing.
    let mut art = make_art_entry(Some(6), Some(4));
    art.standing_frames = Some(2);
    let set = build_test(&art);

    let stand = set.get(&SequenceKind::Stand).expect("Stand");
    assert_eq!(stand.start_frame, 48, "WalkFrames * Facings");
    assert_eq!(stand.frame_count, 2);
    assert_eq!(stand.facing_multiplier, 2);

    let attack = set.get(&SequenceKind::Attack).expect("Attack");
    assert_eq!(attack.start_frame, 64, "(6 + 2) * 8");
}

#[test]
fn test_non_firing_body_gets_no_standing_block() {
    // The standing count is only forced to 1 for bodies that can fire. With
    // FiringFrames absent it stays 0, standing falls back to the walk block,
    // and no Attack sequence is emitted.
    let art = make_art_entry(Some(4), None);
    let set = build_test(&art);

    let stand = set.get(&SequenceKind::Stand).expect("Stand");
    assert_eq!(stand.start_frame, 0);
    assert_eq!(stand.frame_count, 1);
    assert_eq!(stand.facing_multiplier, 4, "strides by WalkFrames");
    assert!(set.get(&SequenceKind::Walk).is_some());
    assert!(set.get(&SequenceKind::Attack).is_none());
}

/// The Aircraft projection refuses a layout past `u16` instead of
/// overflowing its start frames.
#[test]
fn an_aircraft_layout_past_u16_is_refused() {
    let mut art = make_art_entry(Some(3000), Some(1));
    art.shp_facings = 32;
    let set = build_shp_vehicle_sequences(&art, TEST_CADENCE, None, false);
    assert!(set.is_empty());
}

#[test]
fn test_walk_frames_absent_uses_native_default() {
    // WalkFrames absent keeps the constructor's 12, so standing lands at
    // 12*8 and firing at (12+1)*8 rather than at 0.
    let art = make_art_entry(None, Some(4));
    let set = build_test(&art);

    let walk = set.get(&SequenceKind::Walk).expect("Walk");
    assert_eq!(walk.frame_count, 12);
    assert_eq!(
        set.get(&SequenceKind::Stand).expect("Stand").start_frame,
        96
    );
    assert_eq!(
        set.get(&SequenceKind::Attack).expect("Attack").start_frame,
        104
    );
}
