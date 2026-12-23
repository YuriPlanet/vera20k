//! Pure-data and geometry tests for the Phobos LaserTrail presentation owner.
//! Native Phobos behavior: `New/Entity/LaserTrailClass.cpp` (`Update`) and
//! `New/Type/LaserTrailTypeClass.{h,cpp}` (defaults and EBolt/RadBeam births).

use super::test_support::*;
use super::*;
use crate::rules::laser_trail_type::{LaserTrailDrawType, LaserTrailType};
use crate::sim::combat::laser::LaserColor;

fn at(x: i32, y: i32, z: i32) -> ProjectileCoord {
    ProjectileCoord::new(x, y, z)
}

fn velocity(x: f64, y: f64, z: f64) -> ProjectileVelocity {
    ProjectileVelocity::from_native([x, y, z].map(|v| NativeF64Bits::from_bits(v.to_bits())))
}

#[test]
fn first_update_records_location_then_spacing_is_strictly_greater() {
    let trail_type = LaserTrailType::with_defaults("T");
    let mut trail = new_trail(0, [1, 2, 3], [0, 0, 0], false);
    assert_eq!(advance(&mut trail, at(100, 100, 0), &trail_type), None);
    assert_eq!(last_location(&trail), Some(at(100, 100, 0)));

    // Exactly SegmentLength = 128 is not enough; 129 is.
    assert_eq!(advance(&mut trail, at(228, 100, 0), &trail_type), None);
    assert_eq!(last_location(&trail), Some(at(100, 100, 0)));
    let segment = advance(&mut trail, at(229, 100, 0), &trail_type).expect("segment");
    assert_eq!(
        segment_parts(segment),
        (0, at(100, 100, 0), at(229, 100, 0), [1, 2, 3])
    );
    assert_eq!(last_location(&trail), Some(at(229, 100, 0)));
}

#[test]
fn ignore_vertical_blocks_vertical_only_moves_and_still_updates_history() {
    let mut trail_type = LaserTrailType::with_defaults("T");
    trail_type.ignore_vertical = true;
    let mut trail = new_trail(0, [9, 8, 7], [0, 0, 0], false);
    assert_eq!(advance(&mut trail, at(0, 0, 0), &trail_type), None);

    assert_eq!(advance(&mut trail, at(0, 0, 500), &trail_type), None);
    assert_eq!(last_location(&trail), Some(at(0, 0, 500)));
    // Up to 16 px of horizontal drift still counts as vertical.
    assert_eq!(advance(&mut trail, at(16, 16, 900), &trail_type), None);
    // A long horizontal move with more than 16 px on either axis emits.
    let segment = advance(&mut trail, at(200, 16, 900), &trail_type).expect("segment");
    assert_eq!(
        segment_parts(segment),
        (0, at(16, 16, 900), at(200, 16, 900), [9, 8, 7])
    );

    // Without IgnoreVertical the same vertical jump emits.
    let normal = LaserTrailType::with_defaults("T");
    let mut trail = new_trail(0, [1, 1, 1], [0, 0, 0], false);
    assert_eq!(advance(&mut trail, at(0, 0, 0), &normal), None);
    assert!(advance(&mut trail, at(0, 0, 200), &normal).is_some());
}

#[test]
fn hidden_and_cloaked_trails_spend_history_without_emitting() {
    let trail_type = LaserTrailType::with_defaults("T");
    for (visible, cloaked) in [(false, false), (true, true), (false, true)] {
        let mut trail = new_trail(0, [255, 0, 0], [0, 0, 0], false);
        assert_eq!(advance(&mut trail, at(0, 0, 0), &trail_type), None);
        set_visibility(&mut trail, visible, cloaked);
        assert_eq!(advance(&mut trail, at(300, 0, 0), &trail_type), None);
        assert_eq!(last_location(&trail), Some(at(300, 0, 0)));
    }
}

#[test]
fn laser_draw_type_birth_uses_phobos_defaults_and_clamps_thickness() {
    let trail_type = LaserTrailType::with_defaults("T");
    let segment = make_segment(0, at(1, 2, 3), at(140, 2, 3), [10, 20, 30]);
    let birth = laser_birth_for_test(&trail_type, segment, 42);
    assert_eq!(birth.frame, 42);
    assert_eq!(birth.from, at(1, 2, 3));
    assert_eq!(birth.to, at(140, 2, 3));
    assert_eq!(birth.duration, 64);
    assert_eq!(birth.width, 4);
    assert!(!birth.supported);
    assert_eq!(birth.color, LaserColor::SingleColor([10, 20, 30]));
    assert_eq!(birth.fade_start, NativeF32Bits::ONE);
    assert_eq!(birth.fade_end, NativeF32Bits::POSITIVE_ZERO);
    assert_eq!(birth.z_adjust, 0);
    assert!(birth.follow.is_none());

    let mut intense = LaserTrailType::with_defaults("I");
    intense.thickness = 999;
    intense.is_intense = true;
    intense.fade_duration = Some(12);
    let birth = laser_birth_for_test(&intense, segment, 7);
    assert_eq!(birth.width, MAX_LASER_TRAIL_THICKNESS);
    assert!(birth.supported);
    assert_eq!(birth.duration, 12);

    let mut negative = LaserTrailType::with_defaults("N");
    negative.thickness = -5;
    assert_eq!(laser_birth_for_test(&negative, segment, 0).width, 0);
}

#[test]
fn ebolt_draw_type_birth_matches_phobos_defaults_and_lifetime_clamp() {
    let mut trail_type = LaserTrailType::with_defaults("B");
    trail_type.draw_type = LaserTrailDrawType::EBolt;
    let segment = make_segment(1, at(0, 0, 0), at(200, 0, 0), [1, 2, 3]);
    let birth = ebolt_birth_for_test(&trail_type, segment, 9, 77);
    assert_eq!(birth.frame, 9);
    assert_eq!(birth.from, at(0, 0, 0));
    assert_eq!(birth.to, at(200, 0, 0));
    assert_eq!(birth.z_adjust, 0);
    assert_eq!(birth.phase, 77);
    assert!(!birth.alternate_color);
    assert_eq!(birth.colors, [None; 3]);
    assert_eq!(birth.disable, [false; 3]);
    assert_eq!(birth.arcs, 8);
    assert_eq!(birth.lifetime, 1 << 16);
    assert!(!birth.one_owner_per_techno);
    assert!(birth.owner.is_none());

    trail_type.fade_duration = Some(0);
    assert_eq!(ebolt_birth_for_test(&trail_type, segment, 0, 0).lifetime, 1);
    trail_type.fade_duration = Some(99);
    assert_eq!(
        ebolt_birth_for_test(&trail_type, segment, 0, 0).lifetime,
        1 << 30
    );

    trail_type.fade_duration = Some(5);
    trail_type.is_alternate_color = true;
    trail_type.bolt_z_adjust = -3;
    trail_type.bolt_arcs = 4;
    trail_type.bolt_colors = [Some([9, 0, 0]), None, Some([0, 0, 9])];
    trail_type.bolt_disable = [false, true, false];
    let birth = ebolt_birth_for_test(&trail_type, segment, 0, 0);
    assert_eq!(birth.lifetime, 1 << 4);
    assert!(birth.alternate_color);
    assert_eq!(birth.z_adjust, -3);
    assert_eq!(birth.arcs, 4);
    assert_eq!(birth.colors, [Some([9, 0, 0]), None, Some([0, 0, 9])]);
    assert_eq!(birth.disable, [false, true, false]);
}

#[test]
fn radbeam_draw_type_birth_uses_rad_color_default_and_amplitude() {
    let mut trail_type = LaserTrailType::with_defaults("R");
    trail_type.draw_type = LaserTrailDrawType::RadBeam;
    let segment = make_segment(2, at(0, 0, 0), at(300, 0, 0), [0, 0, 0]);
    let birth = radbeam_birth_for_test(&trail_type, segment, 5, &[0, 255, 0]);
    assert_eq!(birth.frame, 5);
    assert_eq!(birth.from, at(0, 0, 0));
    assert_eq!(birth.to, at(300, 0, 0));
    assert_eq!(birth.color, [0, 255, 0]);
    assert_eq!(birth.duration, 15);
    assert_eq!(
        birth.amplitude,
        NativeF64Bits::from_bits(40.0_f64.to_bits())
    );
    assert_eq!(birth.house_color, BeamHouseColor::None);
    assert!(!birth.eruption);

    trail_type.beam_color = Some([4, 5, 6]);
    trail_type.beam_amplitude = 55.5;
    trail_type.fade_duration = Some(20);
    let birth = radbeam_birth_for_test(&trail_type, segment, 5, &[0, 255, 0]);
    assert_eq!(birth.color, [4, 5, 6]);
    assert_eq!(birth.duration, 20);
    assert_eq!(
        birth.amplitude,
        NativeF64Bits::from_bits(55.5_f64.to_bits())
    );
}

#[test]
fn house_color_resolves_once_from_owner_and_falls_back_without_owner() {
    let mut trail_type = LaserTrailType::with_defaults("H");
    trail_type.is_house_color = true;
    trail_type.color = [1, 2, 3];
    let house = |_owner: InternedId| [40, 50, 60];
    assert_eq!(trail_color_for_test(&trail_type, None, &house), [1, 2, 3]);

    // A synthetic interned owner is enough for the colour callback.
    let mut interner = crate::sim::intern::StringInterner::new();
    let owner = interner.intern("Americans");
    assert_eq!(
        trail_color_for_test(&trail_type, Some(owner), &house),
        [40, 50, 60]
    );

    trail_type.is_house_color = false;
    assert_eq!(
        trail_color_for_test(&trail_type, Some(owner), &house),
        [1, 2, 3]
    );
}

#[test]
fn projectile_pre_draw_adds_velocity_and_truncates_like_coordstruct() {
    assert_eq!(
        add_velocity_for_test(at(100, 200, 300), velocity(10.9, -5.9, 0.2)),
        at(110, 194, 300)
    );
    assert_eq!(
        add_velocity_for_test(at(i32::MAX, i32::MIN, 0), velocity(1e12, -1e12, 0.0)),
        at(i32::MAX, i32::MIN, 0)
    );
}

#[test]
fn spawn_routes_each_draw_type_to_its_own_effect_owner() {
    let segment = make_segment(0, at(0, 0, 0), at(200, 0, 0), [10, 20, 30]);

    let laser_type = LaserTrailType::with_defaults("L");
    let mut lasers = Lasers::default();
    let mut bolts = ElectricBolts::default();
    let mut beams = RadiationBeams::default();
    spawn_for_test(
        &laser_type,
        segment,
        0,
        0,
        &[0, 255, 0],
        &mut lasers,
        &mut bolts,
        &mut beams,
    );
    assert!(!lasers.is_empty());
    assert!(bolts.is_empty());
    assert!(beams.is_empty());

    let mut ebolt_type = LaserTrailType::with_defaults("B");
    ebolt_type.draw_type = LaserTrailDrawType::EBolt;
    let mut lasers = Lasers::default();
    let mut bolts = ElectricBolts::default();
    let mut beams = RadiationBeams::default();
    spawn_for_test(
        &ebolt_type,
        segment,
        0,
        0,
        &[0, 255, 0],
        &mut lasers,
        &mut bolts,
        &mut beams,
    );
    assert!(lasers.is_empty());
    assert!(!bolts.is_empty());
    assert!(beams.is_empty());

    let mut rad_type = LaserTrailType::with_defaults("R");
    rad_type.draw_type = LaserTrailDrawType::RadBeam;
    let mut lasers = Lasers::default();
    let mut bolts = ElectricBolts::default();
    let mut beams = RadiationBeams::default();
    spawn_for_test(
        &rad_type,
        segment,
        0,
        0,
        &[0, 255, 0],
        &mut lasers,
        &mut bolts,
        &mut beams,
    );
    assert!(lasers.is_empty());
    assert!(bolts.is_empty());
    assert!(!beams.is_empty());
}

#[test]
fn techno_and_object_associations_build_their_slot_runtime() {
    let art = crate::rules::ini_parser::IniFile::from_str(
        "[LaserTrailTypes]\n0=Red\n1=Blue\n2=House\n\n\
         [Red]\nColor=255,0,0\n\n[Blue]\nColor=0,0,255\n\n\
         [House]\nIsHouseColor=yes\n\n\
         [MTNK]\n\
         LaserTrail0.Type=Red\nLaserTrail0.FLH=10,20,30\nLaserTrail0.IsOnTurret=yes\n\
         LaserTrail1.Type=Blue\n\
         LaserTrail2.Type=House\n\
         [V3ROCKET]\nLaserTrail.Types=Red, Blue\n",
    );
    let art = crate::rules::art_data::ArtRegistry::from_ini(&art);
    let registry = art.laser_trails();
    let mut interner = crate::sim::intern::StringInterner::new();
    let owner = interner.intern("Americans");
    let house = |_owner: InternedId| [40, 50, 60];

    let unit = art.get("MTNK").unwrap();
    let techno =
        techno_runtime_for_test(&unit.laser_trail_attachments, registry, Some(owner), &house);
    assert_eq!(
        techno,
        vec![
            (0, [255, 0, 0], [10, 20, 30], true),
            (1, [0, 0, 255], [0, 0, 0], false),
            (2, [40, 50, 60], [0, 0, 0], false),
        ]
    );

    let projectile = art.get("V3ROCKET").unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    let owner = interner.intern("Americans");
    let runtime =
        type_runtime_for_test(&projectile.laser_trail_types, registry, Some(owner), &house);
    assert_eq!(
        runtime,
        vec![
            (0, [255, 0, 0], [0, 0, 0], false),
            (1, [0, 0, 255], [0, 0, 0], false),
        ]
    );
}

#[test]
fn empty_laser_trail_registry_keeps_the_presentation_state_empty_without_phobos() {
    let mut trails = LaserTrails::default();
    let sim = Simulation::new();
    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(""))
        .expect("empty rules INI");
    let mut lasers = Lasers::default();
    let mut bolts = ElectricBolts::default();
    let mut beams = RadiationBeams::default();
    trails.update_from_sim(
        &sim,
        &rules,
        0,
        &|_| [0, 0, 0],
        &mut lasers,
        &mut bolts,
        &mut beams,
    );
    assert!(trails.is_empty());
    assert!(lasers.is_empty());
    assert!(bolts.is_empty());
    assert!(beams.is_empty());

    // A nonempty ART registry still does nothing while Phobos is off.
    let art =
        crate::rules::ini_parser::IniFile::from_str("[LaserTrailTypes]\n0=TRAIL\n\n[TRAIL]\n");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    trails.update_from_sim(
        &sim,
        &rules,
        0,
        &|_| [0, 0, 0],
        &mut lasers,
        &mut bolts,
        &mut beams,
    );
    assert!(trails.is_empty());
}
