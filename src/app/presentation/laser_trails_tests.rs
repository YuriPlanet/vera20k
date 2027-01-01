//! Pure-data and geometry tests for the Phobos LaserTrail presentation owner.
//! Native Phobos behavior: `New/Entity/LaserTrailClass.cpp` (`Update`) and
//! `New/Type/LaserTrailTypeClass.{h,cpp}` (defaults and EBolt/RadBeam births).

use super::test_support::*;
use super::*;
use crate::map::tube_facts::TubeId;
use crate::rules::laser_trail_type::{LaserTrailDrawType, LaserTrailType};
use crate::sim::attach_effect::{
    AttachEffectDurationFactors, AttachEffectParams, AttachOutcome, AttachPolicy,
};
use crate::sim::combat::laser::LaserColor;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::rng::MainRng;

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
fn laser_draw_type_birth_preserves_authored_thickness() {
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
    // Phobos `LaserTrailTypeClass::Thickness` is a plain `Valueable<int>`;
    // there is no 64 cap. Extreme values are bounded by the render loop's
    // fade `break`, not by rewriting the authored width.
    assert_eq!(birth.width, 999);
    assert!(birth.supported);
    assert_eq!(birth.duration, 12);

    let mut negative = LaserTrailType::with_defaults("N");
    negative.thickness = -5;
    assert_eq!(laser_birth_for_test(&negative, segment, 0).width, -5);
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
    let main = MainRng::new(1).draws();
    trails.update_from_sim(
        &sim,
        &rules,
        0,
        &|_| [0, 0, 0],
        &BTreeMap::new(),
        &mut lasers,
        &mut bolts,
        &mut beams,
        &main,
        false,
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
        &BTreeMap::new(),
        &mut lasers,
        &mut bolts,
        &mut beams,
        &main,
        false,
    );
    assert!(trails.is_empty());
}

const BASE_RULES: &str = "[VehicleTypes]\n0=MTNK\n1=HTNK\n2=HTNK2\n\
    [MTNK]\nPrimary=GUN\n[HTNK]\n[HTNK2]\n\
    [GUN]\nProjectile=ROCKET\n[ROCKET]\n";

const BASE_ART: &str = "[LaserTrailTypes]\n0=Red\n1=Blue\n2=House\n3=Solid\n4=Drop\n5=Detect\n6=NoCloak\n7=Keep\n8=Bolt\n\
    [Red]\nColor=255,0,0\n[Blue]\nColor=0,0,255\n\
    [House]\nIsHouseColor=yes\nColor=1,2,3\n[Solid]\nColor=9,8,7\n\
    [Keep]\nColor=9,8,7\nIsHideable=no\n\
    [Bolt]\nDrawType=ebolt\nColor=10,20,30\n\
    [Drop]\nColor=1,1,1\nDropPodOnly=yes\n\
    [Detect]\nColor=2,2,2\nCloakVisible=yes\nCloakVisible.DetectedOnly=yes\n\
    [NoCloak]\nColor=3,3,3\nCloakVisible=no\n";

fn rules_for(extra_rules: &str, extra_art: &str) -> RuleSet {
    let rules_ini =
        crate::rules::ini_parser::IniFile::from_str(&format!("{BASE_RULES}\n{extra_rules}"));
    let art_ini = crate::rules::ini_parser::IniFile::from_str(&format!("{BASE_ART}\n{extra_art}"));
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).expect("fixture rules");
    rules.set_phobos_for_test(true);
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    rules
}

fn simulation_with_terrain() -> Simulation {
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    let mut sim = Simulation::new();
    let cells: Vec<_> = (0..128)
        .flat_map(|y| (0..128).map(move |x| ResolvedTerrainCell::clear_for_test(x, y)))
        .collect();
    *sim.resolved_terrain_mut_for_test() =
        Some(ResolvedTerrainGrid::from_cells(128, 128, cells).test_mark_decks_structural());
    sim.install_playfield_from_map_header(&crate::map::map_file::MapHeader {
        theater: "TEMPERATE".into(),
        fill: "Clear".into(),
        level: 0,
        width: 128,
        height: 128,
        local_left: 0,
        local_top: 0,
        local_width: 128,
        local_height: 128,
    });
    sim.session_mut_for_test().set_binary_frame_for_test(100);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(128, 128);
    sim
}

fn add_vehicle(sim: &mut Simulation, stable_id: u64, type_name: &str) -> u64 {
    let owner = sim.intern("Americans");
    let type_id = sim.intern(type_name);
    let mut entity = GameEntity::test_default(stable_id, type_name, "Americans", 10, 10);
    entity.set_owner_for_test(owner);
    entity.set_type_ref_for_test(type_id);
    let id = sim.entities_mut_for_test().insert(entity);
    sim.entities_mut_for_test()
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    id
}

fn move_vehicle(sim: &mut Simulation, id: u64, x: i32, y: i32, z: i32) {
    sim.entities_mut_for_test()
        .get_mut(id)
        .expect("entity")
        .position
        .put_location(DriveCoord { x, y, z });
}

fn entity_cell(sim: &Simulation, id: u64) -> (u16, u16) {
    let position = sim.entities().get(id).expect("entity").position;
    (position.rx(), position.ry())
}

fn update(
    trails: &mut LaserTrails,
    sim: &Simulation,
    rules: &RuleSet,
    samples: &BTreeMap<u64, ProjectileLaserTrailSample>,
    house_color: &impl Fn(InternedId) -> [u8; 3],
) -> (Lasers, ElectricBolts, RadiationBeams) {
    update_with_hide(trails, sim, rules, samples, house_color, false)
}

fn update_with_main(
    trails: &mut LaserTrails,
    sim: &Simulation,
    rules: &RuleSet,
    samples: &BTreeMap<u64, ProjectileLaserTrailSample>,
    house_color: &impl Fn(InternedId) -> [u8; 3],
    main: &MainRngDraws,
) -> (Lasers, ElectricBolts, RadiationBeams) {
    let mut lasers = Lasers::default();
    let mut bolts = ElectricBolts::default();
    let mut beams = RadiationBeams::default();
    trails.update_from_sim(
        sim,
        rules,
        0,
        house_color,
        samples,
        &mut lasers,
        &mut bolts,
        &mut beams,
        main,
        false,
    );
    (lasers, bolts, beams)
}

fn update_with_hide(
    trails: &mut LaserTrails,
    sim: &Simulation,
    rules: &RuleSet,
    samples: &BTreeMap<u64, ProjectileLaserTrailSample>,
    house_color: &impl Fn(InternedId) -> [u8; 3],
    hide_laser_trail_effects: bool,
) -> (Lasers, ElectricBolts, RadiationBeams) {
    let mut lasers = Lasers::default();
    let mut bolts = ElectricBolts::default();
    let mut beams = RadiationBeams::default();
    let main = MainRng::new(1).draws();
    trails.update_from_sim(
        sim,
        rules,
        0,
        house_color,
        samples,
        &mut lasers,
        &mut bolts,
        &mut beams,
        &main,
        hide_laser_trail_effects,
    );
    (lasers, bolts, beams)
}

fn attach_effect(
    sim: &mut Simulation,
    entity_id: u64,
    rules: &RuleSet,
    name: &str,
) -> AttachOutcome {
    let catalog = rules.attach_effect_types();
    let type_index = catalog.index_of(name).expect("attach effect type");
    let effect = catalog.types()[type_index].clone();
    let entity = sim
        .entities_mut_for_test()
        .get_mut(entity_id)
        .expect("entity");
    entity.phobos_attach_effects_mut().attach(
        type_index,
        AttachEffectParams::default(),
        &effect,
        AttachPolicy::default(),
        None,
        &[],
        AttachEffectDurationFactors::default(),
    )
}

fn techno_trails<'a>(trails: &'a LaserTrails, id: u64) -> Option<&'a OwnerTrails> {
    trails.owners.get(&TrailOwnerKey::Techno(id))
}

fn trail_tuple(trail: &TrailRuntime) -> (u32, [i32; 3], bool, TrailOrigin) {
    (trail.type_index, trail.flh, trail.on_turret, trail.origin)
}

#[test]
fn type_change_rebuilds_intrinsic_trails_and_preserves_attach_effect_trails() {
    let rules = rules_for(
        "[AttachEffectTypes]\n0=AE_TRAIL\n1=AE_ONCE\n[AE_TRAIL]\nLaserTrail.Type=Red\nCumulative=yes\n\
         [AE_ONCE]\nLaserTrail.Type=Red\n",
        "[MTNK]\nLaserTrail0.Type=Red\nLaserTrail0.FLH=10,20,30\nLaserTrail0.IsOnTurret=yes\n\
         [HTNK]\nLaserTrail0.Type=Blue\nLaserTrail0.FLH=100,0,0\n",
    );
    assert!(rules.attach_effect_types().index_of("AE_TRAIL").is_some());
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    attach_effect(&mut sim, id, &rules, "AE_TRAIL");
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();
    update(&mut trails, &sim, &rules, &empty, &color);

    let owner = techno_trails(&trails, id).expect("techno trails");
    assert_eq!(owner.object_type, Some(sim.intern("MTNK")));
    assert_eq!(owner.trails.len(), 2);
    assert_eq!(
        trail_tuple(&owner.trails[0]),
        (0, [10, 20, 30], true, TrailOrigin::Intrinsic)
    );
    assert_eq!(
        trail_tuple(&owner.trails[1]),
        (
            0,
            [0, 0, 0],
            false,
            TrailOrigin::AttachEffect {
                attach_type_index: 0
            }
        )
    );

    let htnk = sim.intern("HTNK");
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .set_type_ref_for_test(htnk);
    update(&mut trails, &sim, &rules, &empty, &color);
    let owner = techno_trails(&trails, id).unwrap();
    assert_eq!(owner.object_type, Some(sim.intern("HTNK")));
    assert_eq!(owner.trails.len(), 2);
    assert_eq!(
        trail_tuple(&owner.trails[0]),
        (1, [100, 0, 0], false, TrailOrigin::Intrinsic)
    );
    assert_eq!(
        trail_tuple(&owner.trails[1]),
        (
            0,
            [0, 0, 0],
            false,
            TrailOrigin::AttachEffect {
                attach_type_index: 0
            }
        )
    );

    // The next type has no LaserTrailN slots: the old intrinsic trail goes,
    // while the AttachEffect-owned trail survives.
    let htnk2 = sim.intern("HTNK2");
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .set_type_ref_for_test(htnk2);
    update(&mut trails, &sim, &rules, &empty, &color);
    let owner = techno_trails(&trails, id).unwrap();
    assert_eq!(owner.trails.len(), 1);
    assert_eq!(
        owner.trails[0].origin,
        TrailOrigin::AttachEffect {
            attach_type_index: 0
        }
    );

    // Removing the Techno retires its presentation owner on the next frame.
    sim.entities_mut_for_test()
        .remove(id)
        .expect("remove entity");
    update(&mut trails, &sim, &rules, &empty, &color);
    assert!(techno_trails(&trails, id).is_none());
}

#[test]
fn attach_effect_trails_are_per_instance_and_removed_with_their_instance() {
    let rules = rules_for(
        "[AttachEffectTypes]\n0=AE_TRAIL\n1=AE_ONCE\n[AE_TRAIL]\nLaserTrail.Type=Red\nCumulative=yes\n\
         [AE_ONCE]\nLaserTrail.Type=Red\n",
        "",
    );
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();

    // The type-only entity has no intrinsic trail; the AE alone creates one.
    attach_effect(&mut sim, id, &rules, "AE_TRAIL");
    update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(techno_trails(&trails, id).unwrap().trails.len(), 1);

    // Second cumulative instance gets its own history (the first trail had
    // already recorded the previous location).
    move_vehicle(&mut sim, id, 3000, 2560, 0);
    update(&mut trails, &sim, &rules, &empty, &color);
    assert!(
        attach_effect(&mut sim, id, &rules, "AE_TRAIL")
            .attached_index()
            .is_some()
    );
    move_vehicle(&mut sim, id, 3300, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(!lasers.is_empty());
    let owner = techno_trails(&trails, id).unwrap();
    assert_eq!(owner.trails.len(), 2);
    assert_eq!(owner.trails[0].last_location, Some(at(3300, 2560, 0)));
    assert_eq!(owner.trails[1].last_location, Some(at(3300, 2560, 0)));

    // Removing the first instance keeps the second one's history: moving
    // immediately after removal still emits from its old sample.
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .phobos_attach_effects_mut()
        .remove(0);
    move_vehicle(&mut sim, id, 3600, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(!lasers.is_empty());
    assert_eq!(techno_trails(&trails, id).unwrap().trails.len(), 1);

    // Refreshing a non-cumulative AE does not replace its trail.
    attach_effect(&mut sim, id, &rules, "AE_ONCE");
    update(&mut trails, &sim, &rules, &empty, &color);
    let once_count = techno_trails(&trails, id).unwrap().trails.len();
    let refreshed = attach_effect(&mut sim, id, &rules, "AE_ONCE");
    assert!(matches!(refreshed, AttachOutcome::Refreshed { .. }));
    update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(techno_trails(&trails, id).unwrap().trails.len(), once_count);

    // Removing every instance removes the owner.
    let entity = sim.entities_mut_for_test().get_mut(id).unwrap();
    while !entity.phobos_attach_effects_mut().is_empty() {
        entity.phobos_attach_effects_mut().remove(0);
    }
    update(&mut trails, &sim, &rules, &empty, &color);
    assert!(techno_trails(&trails, id).is_none());
}

#[test]
fn tunnel_entry_hides_and_clears_history_and_exit_starts_fresh() {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=Red\n");
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();
    update(&mut trails, &sim, &rules, &empty, &color);

    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(!lasers.is_empty());

    // Enter the native TubeClass tunnel: the trail becomes invisible and its
    // last location is cleared; no segment is produced while inside.
    sim.entities_mut_for_test().set_low_bridge_tube_state(
        id,
        Some(LowBridgeTubeMovementState::for_test(
            TubeId(0),
            0,
            DriveCoord {
                x: 9000,
                y: 8000,
                z: 0,
            },
        )),
    );
    move_vehicle(&mut sim, id, 8000, 7000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());
    let trail = &techno_trails(&trails, id).unwrap().trails[0];
    assert!(!trail.visible);
    assert_eq!(trail.last_location, Some(at(8000, 7000, 0)));

    move_vehicle(&mut sim, id, 9000, 7000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());

    // Exit far away: the first outside sample only seeds the new history and
    // must not draw a line from the tunnel-side position.
    sim.entities_mut_for_test()
        .set_low_bridge_tube_state(id, None);
    move_vehicle(&mut sim, id, 20000, 20000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());
    let trail = &techno_trails(&trails, id).unwrap().trails[0];
    assert!(trail.visible);
    assert_eq!(trail.last_location, Some(at(20000, 20000, 0)));

    move_vehicle(&mut sim, id, 20300, 20000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(!lasers.is_empty());
}

#[test]
fn owner_change_updates_house_color_trails_only() {
    let rules = rules_for(
        "",
        "[MTNK]\nLaserTrail0.Type=House\nLaserTrail1.Type=Solid\n",
    );
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let americans = sim.intern("Americans");
    let russians = sim.intern("Russians");
    let house_color = move |owner: InternedId| {
        if owner == americans {
            [10, 20, 30]
        } else {
            [200, 100, 50]
        }
    };
    let mut trails = LaserTrails::default();
    let empty = BTreeMap::new();
    update(&mut trails, &sim, &rules, &empty, &house_color);
    let owner = techno_trails(&trails, id).unwrap();
    assert_eq!(owner.trails[0].current_color, [10, 20, 30]);
    assert_eq!(owner.trails[1].current_color, [9, 8, 7]);

    sim.entities_mut_for_test().change_owner(id, russians);
    update(&mut trails, &sim, &rules, &empty, &house_color);
    let owner = techno_trails(&trails, id).unwrap();
    assert_eq!(owner.owner_house, Some(russians));
    assert_eq!(owner.trails[0].current_color, [200, 100, 50]);
    assert_eq!(owner.trails[1].current_color, [9, 8, 7]);
}

#[test]
fn projectile_samples_use_pre_move_location_plus_velocity_and_clear_after_destruction() {
    let rules = rules_for("", "[ROCKET]\nLaserTrail.Types=Red\n");
    let mut sim = simulation_with_terrain();
    let owner = sim.intern("Americans");
    let projectile_type = sim.intern("ROCKET");
    let mut samples = BTreeMap::new();
    samples.insert(
        7,
        ProjectileLaserTrailSample {
            id: 7,
            projectile_type: Some(projectile_type),
            owner: Some(owner),
            position: at(1000, 1000, 0),
            velocity: velocity(200.0, 0.0, 0.0),
        },
    );
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &samples, &color);
    assert!(!lasers.is_empty());
    let owner_trails = trails
        .owners
        .get(&TrailOwnerKey::Projectile(7))
        .expect("projectile trails");
    assert_eq!(owner_trails.trails.len(), 1);
    assert_eq!(owner_trails.trails[0].type_index, 0);
    assert_eq!(
        owner_trails.trails[0].last_location,
        Some(at(1200, 1000, 0))
    );

    // A projectile destroyed during the same flight phase has no sample next
    // frame; its presentation trail owner is retired.
    let empty = BTreeMap::new();
    update(&mut trails, &sim, &rules, &empty, &color);
    assert!(trails.owners.get(&TrailOwnerKey::Projectile(7)).is_none());
}

#[test]
fn projectile_type_change_rebuilds_trails_and_inviso_removes_them() {
    let rules = rules_for(
        "[HTNK]\nPrimary=GUN2\n[HTNK2]\nPrimary=GUN3\n\
         [GUN2]\nProjectile=ROCKET2\n[GUN3]\nProjectile=INVISIBLE\n\
         [ROCKET2]\nImage=ROCKET2\n[INVISIBLE]\nInviso=yes\n",
        "[ROCKET]\nLaserTrail.Types=Red\n\
         [ROCKET2]\nLaserTrail.Types=Blue\n[INVISIBLE]\nLaserTrail.Types=Red\n",
    );
    let mut sim = simulation_with_terrain();
    let owner = sim.intern("Americans");
    let rocket = sim.intern("ROCKET");
    let rocket2 = sim.intern("ROCKET2");
    let invisible = sim.intern("INVISIBLE");
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let sample = |projectile_type, x| {
        let mut samples = BTreeMap::new();
        samples.insert(
            7,
            ProjectileLaserTrailSample {
                id: 7,
                projectile_type: Some(projectile_type),
                owner: Some(owner),
                position: at(x, 1000, 0),
                velocity: velocity(200.0, 0.0, 0.0),
            },
        );
        samples
    };
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &sample(rocket, 1000), &color);
    assert!(!lasers.is_empty());
    assert_eq!(
        trails
            .owners
            .get(&TrailOwnerKey::Projectile(7))
            .unwrap()
            .trails[0]
            .type_index,
        0
    );

    let (lasers, _, _) = update(&mut trails, &sim, &rules, &sample(rocket2, 1200), &color);
    assert!(
        !lasers.is_empty(),
        "{:?}",
        trails.owners.get(&TrailOwnerKey::Projectile(7))
    );
    let owner_trails = trails.owners.get(&TrailOwnerKey::Projectile(7)).unwrap();
    assert_eq!(owner_trails.projectile_type, Some(rocket2));
    assert_eq!(owner_trails.trails.len(), 1);
    assert_eq!(owner_trails.trails[0].type_index, 1);

    let _ = update(&mut trails, &sim, &rules, &sample(invisible, 1400), &color);
    assert!(trails.owners.get(&TrailOwnerKey::Projectile(7)).is_none());
}

#[test]
fn hide_laser_trail_effects_suppresses_only_is_hideable_trails() {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=Red\nLaserTrail1.Type=Keep\n");
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();

    // Default (switch off): both trails run and keep history.
    update_with_hide(&mut trails, &sim, &rules, &empty, &color, false);
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let (lasers, _, _) = update_with_hide(&mut trails, &sim, &rules, &empty, &color, false);
    assert_eq!(lasers.observations().count(), 2);
    for trail in &techno_trails(&trails, id).unwrap().trails {
        assert_eq!(trail.last_location, Some(at(2860, 2560, 0)));
    }

    // Switch on: the IsHideable trail (Red) returns before touching history;
    // the IsHideable=no trail (Solid) still updates and emits.
    move_vehicle(&mut sim, id, 3160, 2560, 0);
    let (lasers, _, _) = update_with_hide(&mut trails, &sim, &rules, &empty, &color, true);
    assert_eq!(lasers.observations().count(), 1);
    let owner = techno_trails(&trails, id).unwrap();
    assert_eq!(owner.trails[0].last_location, Some(at(2860, 2560, 0)));
    assert_eq!(owner.trails[1].last_location, Some(at(3160, 2560, 0)));

    // A trail that starts hidden never seeds history while the switch is on.
    let mut hidden_from_start = LaserTrails::default();
    update_with_hide(&mut hidden_from_start, &sim, &rules, &empty, &color, true);
    move_vehicle(&mut sim, id, 3460, 2560, 0);
    let (lasers, _, _) =
        update_with_hide(&mut hidden_from_start, &sim, &rules, &empty, &color, true);
    assert_eq!(lasers.observations().count(), 1);
    let owner = techno_trails(&hidden_from_start, id).unwrap();
    assert_eq!(owner.trails[0].last_location, None);
    assert_eq!(owner.trails[1].last_location, Some(at(3460, 2560, 0)));
}

#[test]
fn hide_laser_trail_effects_applies_to_projectiles_and_voxel_anims() {
    let rules = rules_for(
        "[VoxelAnims]\n0=SPARK\n[SPARK]\nImage=SPARKIMG\nDuration=75\nElasticity=0\n\
         MinAngularVelocity=5.0\nMaxAngularVelocity=9.0\nMinZVel=24.0\nMaxZVel=28.0\nMaxXYVel=15.0\n\
         LaserTrail.Types=Red,Keep\n",
        "[ROCKET]\nLaserTrail.Types=Red,Keep\n",
    );
    let mut sim = simulation_with_terrain();
    let owner = sim.intern("Americans");
    let projectile_type = sim.intern("ROCKET");
    let samples = |x| {
        let mut samples = BTreeMap::new();
        samples.insert(
            7,
            ProjectileLaserTrailSample {
                id: 7,
                projectile_type: Some(projectile_type),
                owner: Some(owner),
                position: at(x, 1000, 0),
                velocity: velocity(200.0, 0.0, 0.0),
            },
        );
        samples
    };
    let color = |_| [0, 0, 0];

    // Projectile: the IsHideable trail still receives its pre-Update seed
    // (Bullet hook), while only the IsHideable=no trail advances and emits.
    let mut trails = LaserTrails::default();
    let (lasers, _, _) = update_with_hide(&mut trails, &sim, &rules, &samples(1000), &color, true);
    assert_eq!(lasers.observations().count(), 1);
    let owner_trails = trails.owners.get(&TrailOwnerKey::Projectile(7)).unwrap();
    assert_eq!(
        owner_trails.trails[0].last_location,
        Some(at(1000, 1000, 0))
    );
    assert_eq!(
        owner_trails.trails[1].last_location,
        Some(at(1200, 1000, 0))
    );

    // With the switch off both projectile trails emit from the first sample.
    let mut all_trails = LaserTrails::default();
    let (lasers, _, _) =
        update_with_hide(&mut all_trails, &sim, &rules, &samples(1000), &color, false);
    assert_eq!(lasers.observations().count(), 2);

    // VoxelAnim: the VoxelAnim hook seeds LastLocation before the early
    // return; on movement the hidden trail stays put and the other emits.
    let type_id = rules
        .voxel_anim_type_id_by_name("SPARK")
        .expect("voxel type");
    let mut rng = crate::sim::rng::SimRng::new(1);
    let mut voxel_trails = LaserTrails::default();
    let spawn = |rng: &mut crate::sim::rng::SimRng, x| {
        crate::sim::voxel_anim::spawn_debris_piece(
            1,
            1,
            type_id,
            rules.voxel_anim_type(type_id),
            Some(owner),
            glam::IVec3::new(x, 1000, 0),
            rng,
        )
        .expect("debris piece")
    };
    let mut piece = spawn(&mut rng, 1000);
    piece.set_in_limbo_for_test(false);
    sim.insert_voxel_anim_for_test(piece);
    let empty = BTreeMap::new();
    let (lasers, _, _) = update_with_hide(&mut voxel_trails, &sim, &rules, &empty, &color, true);
    assert!(lasers.is_empty());
    let mut moved = sim.remove_voxel_anim_for_test(1).expect("debris piece");
    moved.set_location_for_test(glam::IVec3::new(1300, 1000, 0));
    sim.insert_voxel_anim_for_test(moved);
    let (lasers, _, _) = update_with_hide(&mut voxel_trails, &sim, &rules, &empty, &color, true);
    assert_eq!(lasers.observations().count(), 1);
    let owner = voxel_trails
        .owners
        .get(&TrailOwnerKey::VoxelAnim(1))
        .unwrap();
    assert_eq!(owner.trails[0].last_location, Some(at(1000, 1000, 0)));
    assert_eq!(owner.trails[1].last_location, Some(at(1300, 1000, 0)));
}

#[test]
fn load_reset_drops_stale_history_and_rebuilds_from_live_objects() {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=Red\n");
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();
    update(&mut trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(!lasers.is_empty());

    // MatchEffectsPresentation::reset_for_load clears presentation history.
    trails.clear_on_load();
    assert!(trails.is_empty());

    // The loaded live object at a new position only seeds history; the first
    // post-load movement draws from that loaded position, not the old one.
    move_vehicle(&mut sim, id, 20000, 20000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());
    assert_eq!(
        techno_trails(&trails, id).unwrap().trails[0].last_location,
        Some(at(20000, 20000, 0))
    );
    move_vehicle(&mut sim, id, 20300, 20000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(!lasers.is_empty());
}

#[test]
fn drop_pod_landing_erases_droppod_only_trails_and_restores_them_on_next_drop() {
    let rules = rules_for(
        "[AttachEffectTypes]\n0=AE_DROP\n1=AE_KEEP\n[AE_DROP]\nLaserTrail.Type=Drop\n\
         [AE_KEEP]\nLaserTrail.Type=Blue\n",
        "[MTNK]\nLaserTrail0.Type=Drop\nLaserTrail1.Type=Red\n",
    );
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    attach_effect(&mut sim, id, &rules, "AE_DROP");
    attach_effect(&mut sim, id, &rules, "AE_KEEP");
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();

    // On the ground, DropPodOnly trails are skipped; Red and Blue run.
    update(&mut trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 2);
    let owner = techno_trails(&trails, id).unwrap();
    assert_eq!(owner.trails.len(), 4);
    assert_eq!(owner.trails[0].last_location, None);
    assert_eq!(owner.trails[2].last_location, None);

    // On the DropPod, the intrinsic and AttachEffect DropPodOnly trails run.
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .begin_ares_drop_pod(0);
    update(&mut trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 3160, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 4);

    // Landing physically removes both DropPodOnly trails (intrinsic and AE)
    // while Red and Blue keep their history.
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .end_ares_drop_pod();
    update(&mut trails, &sim, &rules, &empty, &color);
    let owner = techno_trails(&trails, id).unwrap();
    assert_eq!(owner.trails.len(), 2);
    assert_eq!(owner.trails[0].origin, TrailOrigin::Intrinsic);
    assert_eq!(
        owner.trails[1].origin,
        TrailOrigin::AttachEffect {
            attach_type_index: 1
        }
    );
    assert_eq!(owner.trails[0].last_location, Some(at(3160, 2560, 0)));

    // The next frame does not recreate the erased AttachEffect trail.
    move_vehicle(&mut sim, id, 3460, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 2);
    assert_eq!(techno_trails(&trails, id).unwrap().trails.len(), 2);

    // A later drop restores the type's intrinsic DropPodOnly slot with fresh
    // history at the new location; the suppressed AE trail stays gone.
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .begin_ares_drop_pod(100);
    move_vehicle(&mut sim, id, 20000, 20000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 2);
    let owner = techno_trails(&trails, id).unwrap();
    assert_eq!(owner.trails.len(), 3);
    assert_eq!(owner.trails[0].last_location, Some(at(20000, 20000, 0)));
    move_vehicle(&mut sim, id, 20300, 20000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 3);
    let observed: Vec<_> = lasers
        .observations()
        .map(|obs| serde_json::to_value(obs).unwrap())
        .collect();
    assert!(observed.iter().any(|obs| {
        obs["from"] == serde_json::json!([20000, 20000, 0])
            && obs["to"] == serde_json::json!([20300, 20000, 0])
    }));
}

#[test]
fn limbo_and_uncloaking_reset_trail_history() {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=NoCloak\n");
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();
    update(&mut trails, &sim, &rules, &empty, &color);

    sim.entities_mut_for_test()
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    move_vehicle(&mut sim, id, 20000, 20000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());
    let trail = &techno_trails(&trails, id).unwrap().trails[0];
    assert!(!trail.visible);
    assert_eq!(trail.last_location, None);

    // Leaving limbo starts from the new location without a cross-map line.
    sim.entities_mut_for_test()
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    move_vehicle(&mut sim, id, 25000, 25000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());

    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
    cloak.set_state_for_test(3);
    sim.entities_mut_for_test().install_cloak_record(id, cloak);
    move_vehicle(&mut sim, id, 25300, 25000, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());
    assert_eq!(
        techno_trails(&trails, id).unwrap().trails[0].last_location,
        Some(at(25300, 25000, 0))
    );
}

#[test]
fn detected_only_cloak_visible_checks_viewer_ally_sensor_and_observer() {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=Detect\n");
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let viewer = sim.intern("Russians");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(viewer));
    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
    cloak.set_state_for_test(2);
    sim.entities_mut_for_test().install_cloak_record(id, cloak);
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();
    update(&mut trails, &sim, &rules, &empty, &color);

    // Enemy viewer without a sensor: cloaked.
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());
    assert!(techno_trails(&trails, id).unwrap().trails[0].cloaked);

    // The viewer's sensor at the object's cell reveals it.
    move_vehicle(&mut sim, id, 3160, 2560, 0);
    let (sensor_rx, sensor_ry) = entity_cell(&sim, id);
    sim.fog_mut_for_test()
        .increment_sensor_at(viewer, sensor_rx, sensor_ry);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(!lasers.is_empty());
    assert!(!techno_trails(&trails, id).unwrap().trails[0].cloaked);

    // An allied viewer is not gated by DetectedOnly.
    sim.fog_mut_for_test()
        .decrement_sensor_at_if_positive(viewer, sensor_rx, sensor_ry);
    sim.house_alliances_mut_for_test()
        .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
    move_vehicle(&mut sim, id, 3460, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(!lasers.is_empty());

    // The current-player observer sees every cloaked trail.
    sim.house_alliances_mut_for_test().clear();
    sim.session_mut_for_test().set_current_house_for_test(None);
    move_vehicle(&mut sim, id, 3760, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(!lasers.is_empty());
}

#[test]
fn cloak_visible_false_stays_hidden_for_observer() {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=NoCloak\n");
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
    cloak.set_state_for_test(2);
    sim.entities_mut_for_test().install_cloak_record(id, cloak);
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();
    update(&mut trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());
    assert!(techno_trails(&trails, id).unwrap().trails[0].cloaked);
}

#[test]
fn voxel_anim_prefers_art_trail_types_then_rules_fallback_and_retires_deleted_pieces() {
    let rules = rules_for(
        "[VoxelAnims]\n0=SPARK\n1=SPARK2\n\
         [SPARK]\nImage=SPARKIMG\nDuration=75\nElasticity=0\n\
         MinAngularVelocity=5.0\nMaxAngularVelocity=9.0\nMinZVel=24.0\nMaxZVel=28.0\nMaxXYVel=15.0\n\
         LaserTrail.Types=Blue\n\
         [SPARK2]\nDuration=75\nElasticity=0\n\
         MinAngularVelocity=5.0\nMaxAngularVelocity=9.0\nMinZVel=24.0\nMaxZVel=28.0\nMaxXYVel=15.0\n\
         LaserTrail.Types=Blue\n",
        "[SPARKIMG]\nLaserTrail.Types=Red\n",
    );
    let mut sim = simulation_with_terrain();
    let owner = sim.intern("Americans");
    let mut rng = crate::sim::rng::SimRng::new(1);
    for (stable_id, name) in [(1, "SPARK"), (2, "SPARK2")] {
        let type_id = rules.voxel_anim_type_id_by_name(name).expect("voxel type");
        let piece = crate::sim::voxel_anim::spawn_debris_piece(
            stable_id,
            stable_id as i32,
            type_id,
            rules.voxel_anim_type(type_id),
            Some(owner),
            glam::IVec3::new(1000, 1000, 0),
            &mut rng,
        )
        .expect("debris piece");
        sim.insert_voxel_anim_for_test(piece);
    }
    let mut trails = LaserTrails::default();
    let color = |_| [0, 0, 0];
    let empty = BTreeMap::new();
    update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(
        trails
            .owners
            .get(&TrailOwnerKey::VoxelAnim(1))
            .unwrap()
            .trails[0]
            .type_index,
        0,
        "ART LaserTrail.Types overrides the Rules fallback"
    );
    assert_eq!(
        trails
            .owners
            .get(&TrailOwnerKey::VoxelAnim(2))
            .unwrap()
            .trails[0]
            .type_index,
        1,
        "without ART trails the VoxelAnimType Rules list is used"
    );

    sim.remove_voxel_anim_for_test(1);
    update(&mut trails, &sim, &rules, &empty, &color);
    assert!(trails.owners.get(&TrailOwnerKey::VoxelAnim(1)).is_none());
    assert!(trails.owners.get(&TrailOwnerKey::VoxelAnim(2)).is_some());
}

fn observation_phase(
    observation: &crate::app::presentation::electric_bolts::ElectricBoltObservation,
) -> i32 {
    serde_json::to_value(observation).expect("observation json")["phase"]
        .as_i64()
        .expect("phase") as i32
}

fn observation_point(value: &serde_json::Value, field: &str) -> [i32; 3] {
    let values = value[field].as_array().expect("coordinate");
    [0, 1, 2].map(|index| values[index].as_i64().expect("coordinate word") as i32)
}

fn ebolt_phase_run(seed: u64, steps: usize) -> (Vec<i32>, u64) {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=Bolt\n");
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let empty = BTreeMap::new();
    let color = |_| [0, 0, 0];
    let main = MainRng::new(seed);
    let mut phases = Vec::with_capacity(steps);
    let sim_hash = sim.state_hash();
    let sim_main_before = sim.main_rng().state();
    update_with_main(&mut trails, &sim, &rules, &empty, &color, &main.draws());
    assert_eq!(sim.state_hash(), sim_hash);
    assert_eq!(sim.main_rng().state(), sim_main_before);
    for step in 1..=steps {
        move_vehicle(&mut sim, id, 2560 + step as i32 * 300, 2560, 0);
        let hash_before_update = sim.state_hash();
        let main_before_update = sim.main_rng().state();
        let (_, bolts, _) =
            update_with_main(&mut trails, &sim, &rules, &empty, &color, &main.draws());
        assert_eq!(sim.state_hash(), hash_before_update);
        assert_eq!(sim.main_rng().state(), main_before_update);
        for observation in bolts.observations() {
            phases.push(observation_phase(&observation));
        }
    }
    (phases, main.state())
}

#[test]
fn ebolt_phase_matches_isolated_process_main_stream_without_touching_sim_rng() {
    const STEPS: usize = 300;
    let (phases, final_main_state) = ebolt_phase_run(0x5EED_1234, STEPS);
    assert_eq!(phases.len(), STEPS);
    assert!(
        phases.iter().all(|&phase| (0..=256).contains(&phase)),
        "EBoltClass::Init draws phase in 0..=256 inclusive"
    );
    assert!(
        phases
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            > 100,
        "process Main must vary the phase across bolts"
    );

    // This checks the isolated local stream only: VERA's app process Main is
    // separate from the simulation Main and shared with audio/UI/compositing,
    // so it does not assert native's one-global-Main sequence across threads
    // or modules, nor same-frame owner ordering.
    let expected = MainRng::new(0x5EED_1234);
    let expected_phases: Vec<i32> = (0..STEPS)
        .map(|_| expected.draws().ranged(0, 256))
        .collect();
    assert_eq!(phases, expected_phases);
    assert_eq!(final_main_state, expected.state());

    // The same seed reproduces the same local visual phase sequence.
    let (again, again_state) = ebolt_phase_run(0x5EED_1234, STEPS);
    assert_eq!(again, phases);
    assert_eq!(again_state, final_main_state);
}

#[test]
fn non_ebolt_trail_spawn_does_not_draw_process_main() {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=Red\nLaserTrail1.Type=Bolt\n");
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let empty = BTreeMap::new();
    let color = |_| [0, 0, 0];
    // A laser-only object never touches process Main.
    let laser_rules = rules_for("", "[MTNK]\nLaserTrail0.Type=Red\n");
    let main = MainRng::new(9);
    let before = main.state();
    update_with_main(
        &mut trails,
        &sim,
        &laser_rules,
        &empty,
        &color,
        &main.draws(),
    );
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let (lasers, bolts, _) = update_with_main(
        &mut trails,
        &sim,
        &laser_rules,
        &empty,
        &color,
        &main.draws(),
    );
    assert!(!lasers.is_empty());
    assert!(bolts.is_empty());
    assert_eq!(main.state(), before);

    // A mixed object draws exactly once for its EBolt segment, never for the
    // laser segment.
    let mut trails = LaserTrails::default();
    let main = MainRng::new(9);
    let before = main.state();
    update_with_main(&mut trails, &sim, &rules, &empty, &color, &main.draws());
    move_vehicle(&mut sim, id, 3160, 2560, 0);
    let (lasers, bolts, _) =
        update_with_main(&mut trails, &sim, &rules, &empty, &color, &main.draws());
    assert_eq!(lasers.observations().count(), 1);
    assert_eq!(bolts.observations().count(), 1);
    let expected = MainRng::new(9);
    let phase = bolts
        .observations()
        .next()
        .map(|observation| observation_phase(&observation));
    assert_eq!(phase, Some(expected.draws().ranged(0, 256)));
    assert_eq!(main.state(), expected.state());
    assert_ne!(main.state(), before);
}

#[test]
fn over_sixty_four_intrinsic_laser_trails_all_spawn_without_panic() {
    let mut extra = String::from("[MTNK]\n");
    for slot in 0..70 {
        extra.push_str(&format!("LaserTrail{slot}.Type=Red\n"));
    }
    let rules = rules_for("", &extra);
    let attachments = &rules
        .art()
        .get("MTNK")
        .expect("MTNK ART entry")
        .laser_trail_attachments;
    assert_eq!(attachments.len(), 70);

    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let empty = BTreeMap::new();
    let color = |_| [0, 0, 0];
    update(&mut trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 70);
    assert_eq!(techno_trails(&trails, id).unwrap().trails.len(), 70);
}

#[test]
fn saved_laser_trails_survive_envelope_and_restore_last_location_and_droppod_state() {
    let rules = rules_for(
        "[AttachEffectTypes]\n0=AE_DROP\n[AE_DROP]\nLaserTrail.Type=Drop\n",
        "[MTNK]\nLaserTrail0.Type=Drop\nLaserTrail1.Type=Red\n",
    );
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    attach_effect(&mut sim, id, &rules, "AE_DROP");
    let mut trails = LaserTrails::default();
    let empty = BTreeMap::new();
    let color = |_| [0, 0, 0];

    // Land from a drop so every DropPodOnly trail is erased before saving.
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .begin_ares_drop_pod(0);
    update(&mut trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    update(&mut trails, &sim, &rules, &empty, &color);
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .end_ares_drop_pod();
    update(&mut trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 3160, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 1);

    let saved = trails.saved_state().expect("saved trail state");
    assert!(saved.owners.iter().any(
        |owner| owner.droppod_intrinsics_removed && owner.suppressed_attach_droppod.len() == 1
    ));
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated_with_presentation_and_laser_trails(
            &sim,
            0,
            0,
            "laser-trail",
            0,
            &[],
            &[],
            None,
            None,
            None,
            None,
            Some(&saved),
        )
        .expect("serialize snapshot with trails");
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&bytes).expect("decode snapshot");
    let decoded = loaded
        .take_saved_laser_trails()
        .expect("saved trails survive the envelope");
    assert_eq!(decoded, saved);

    // The load path first resets effects, then installs the saved history.
    trails.clear_on_load();
    assert!(trails.is_empty());
    trails.restore_saved(&decoded, &sim, &rules);
    let restored = techno_trails(&trails, id).expect("restored owner");
    assert_eq!(
        restored.trails.len(),
        1,
        "erased DropPodOnly trails stay gone"
    );
    assert_eq!(restored.trails[0].last_location, Some(at(3160, 2560, 0)));
    assert!(restored.droppod_intrinsics_removed);

    // Same location: only the history is kept, no line is drawn.
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    assert!(lasers.is_empty());
    // Moving from the saved point draws from LastLocation across the load.
    move_vehicle(&mut sim, id, 3460, 2560, 0);
    let (lasers, _, _) = update(&mut trails, &sim, &rules, &empty, &color);
    let observations: Vec<_> = lasers
        .observations()
        .map(|observation| serde_json::to_value(&observation).expect("laser json"))
        .collect();
    assert_eq!(observations.len(), 1);
    assert_eq!(observation_point(&observations[0], "from"), [3160, 2560, 0]);
    assert_eq!(observation_point(&observations[0], "to"), [3460, 2560, 0]);
}

#[test]
fn restore_saved_without_phobos_or_with_stale_owner_is_safe() {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=Red\n");
    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let empty = BTreeMap::new();
    let color = |_| [0, 0, 0];
    update(&mut trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    update(&mut trails, &sim, &rules, &empty, &color);
    let saved = trails.saved_state().unwrap();

    // Save/load when the owner is gone: the first update retires it cleanly.
    let mut dead_sim = sim;
    dead_sim.entities_mut_for_test().remove(id);
    let mut restored = LaserTrails::default();
    restored.restore_saved(&saved, &dead_sim, &rules);
    let (lasers, _, _) = update(&mut restored, &dead_sim, &rules, &empty, &color);
    assert!(lasers.is_empty());
    assert!(restored.is_empty());

    // Phobos off ignores the saved trail payload.
    let mut off_rules = rules.clone();
    off_rules.set_phobos_for_test(false);
    restored.restore_saved(&saved, &dead_sim, &off_rules);
    assert!(restored.is_empty());
}

#[test]
fn extreme_coordinates_use_exact_distance_and_damaged_save_points_are_rejected() {
    let rules = rules_for("", "[MTNK]\nLaserTrail0.Type=Red\n");
    let trail_type = rules
        .art()
        .laser_trails()
        .get(0)
        .expect("Red trail type")
        .clone();
    let mut trail = TrailRuntime::new(0, [255, 0, 0], [0, 0, 0], false);
    trail.visible = true;
    trail.cloaked = false;
    trail.last_location = Some(ProjectileCoord::new(i32::MIN, i32::MIN, 0));
    let extreme = ProjectileCoord::new(i32::MAX, i32::MAX, i32::MAX);
    let segment = advance_trail(&mut trail, extreme, &trail_type)
        .expect("extreme coordinate delta must be a real, non-overflowing segment");
    assert_eq!(segment.from, ProjectileCoord::new(i32::MIN, i32::MIN, 0));
    assert_eq!(segment.to, extreme);

    // The old i64 sum overflowed at 2^63; i128 keeps the threshold honest even
    // for a segment length at the i32 boundary.
    let huge_length = crate::rules::laser_trail_type::LaserTrailType {
        segment_length: i32::MAX,
        ..trail_type
    };
    trail.last_location = Some(ProjectileCoord::new(i32::MIN, 0, 0));
    assert!(
        advance_trail(
            &mut trail,
            ProjectileCoord::new(i32::MAX, 0, 0),
            &huge_length
        )
        .is_some()
    );

    let mut sim = simulation_with_terrain();
    let id = add_vehicle(&mut sim, 1, "MTNK");
    let mut trails = LaserTrails::default();
    let empty = BTreeMap::new();
    let color = |_| [0, 0, 0];
    update(&mut trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let _ = update(&mut trails, &sim, &rules, &empty, &color);
    let mut saved = trails.saved_state().expect("saved trail state");
    let owner = &mut saved.owners[0];
    owner.trails[0].last_location = Some([i32::MIN, i32::MIN, 0]);
    owner.trails[0].flh = [i32::MAX, i32::MIN, 123];
    let unknown = SavedLaserTrail {
        type_index: u32::MAX,
        ..owner.trails[0].clone()
    };
    owner.trails.extend(std::iter::repeat_n(unknown, 1024));

    let mut restored = LaserTrails::default();
    restored.restore_saved(&saved, &sim, &rules);
    let restored_owner = techno_trails(&restored, id).expect("restored owner");
    assert_eq!(restored_owner.trails.len(), 1, "unknown types are dropped");
    assert_eq!(restored_owner.trails[0].last_location, None);
    assert_eq!(restored_owner.trails[0].flh, [1 << 26, -(1 << 26), 123]);
    let (lasers, _, _) = update(&mut restored, &sim, &rules, &empty, &color);
    assert!(
        lasers.is_empty(),
        "rejected point re-seeds at the live position"
    );
    move_vehicle(&mut sim, id, 3160, 2560, 0);
    let (lasers, _, _) = update(&mut restored, &sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 1);
}

#[test]
fn over_sixty_four_projectile_attach_effect_and_voxel_anim_trails_are_not_truncated() {
    let many = std::iter::repeat_n("Red", 70).collect::<Vec<_>>().join(",");
    let rules = rules_for(
        "[AttachEffectTypes]\n0=AE_MANY\n[AE_MANY]\nLaserTrail.Type=Red\nCumulative=yes\n\
         [VoxelAnims]\n0=SPARK\n[SPARK]\nImage=SPARKIMG\nDuration=75\nElasticity=0\n\
         MinAngularVelocity=5.0\nMaxAngularVelocity=9.0\nMinZVel=24.0\nMaxZVel=28.0\nMaxXYVel=15.0\n",
        &format!("[ROCKET]\nLaserTrail.Types={many}\n[SPARKIMG]\nLaserTrail.Types={many}\n"),
    );
    let color = |_| [0, 0, 0];
    let mut sim = simulation_with_terrain();
    let owner = sim.intern("Americans");
    let projectile_type = sim.intern("ROCKET");
    let samples = |x| {
        let mut samples = BTreeMap::new();
        samples.insert(
            7,
            ProjectileLaserTrailSample {
                id: 7,
                projectile_type: Some(projectile_type),
                owner: Some(owner),
                position: at(x, 1000, 0),
                velocity: velocity(200.0, 0.0, 0.0),
            },
        );
        samples
    };
    let mut projectile_trails = LaserTrails::default();
    let (_, _, _) = update(&mut projectile_trails, &sim, &rules, &samples(1000), &color);
    let (lasers, _, _) = update(&mut projectile_trails, &sim, &rules, &samples(1300), &color);
    assert_eq!(lasers.observations().count(), 70);
    assert_eq!(
        projectile_trails
            .owners
            .get(&TrailOwnerKey::Projectile(7))
            .unwrap()
            .trails
            .len(),
        70
    );

    let id = add_vehicle(&mut sim, 1, "MTNK");
    for _ in 0..65 {
        attach_effect(&mut sim, id, &rules, "AE_MANY");
    }
    let empty = BTreeMap::new();
    let mut attach_trails = LaserTrails::default();
    let _ = update(&mut attach_trails, &sim, &rules, &empty, &color);
    move_vehicle(&mut sim, id, 2860, 2560, 0);
    let (lasers, _, _) = update(&mut attach_trails, &sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 65);
    assert_eq!(techno_trails(&attach_trails, id).unwrap().trails.len(), 65);

    let mut voxel_sim = simulation_with_terrain();
    let voxel_owner = voxel_sim.intern("Americans");
    let type_id = rules
        .voxel_anim_type_id_by_name("SPARK")
        .expect("voxel type");
    let mut rng = crate::sim::rng::SimRng::new(1);
    let mut piece = crate::sim::voxel_anim::spawn_debris_piece(
        1,
        1,
        type_id,
        rules.voxel_anim_type(type_id),
        Some(voxel_owner),
        glam::IVec3::new(1000, 1000, 0),
        &mut rng,
    )
    .expect("debris piece");
    piece.set_in_limbo_for_test(false);
    voxel_sim.insert_voxel_anim_for_test(piece);
    let mut voxel_trails = LaserTrails::default();
    let _ = update(&mut voxel_trails, &voxel_sim, &rules, &empty, &color);
    let mut moved = voxel_sim.remove_voxel_anim_for_test(1).expect("piece");
    moved.set_location_for_test(glam::IVec3::new(1300, 1000, 0));
    voxel_sim.insert_voxel_anim_for_test(moved);
    let (lasers, _, _) = update(&mut voxel_trails, &voxel_sim, &rules, &empty, &color);
    assert_eq!(lasers.observations().count(), 70);
    assert_eq!(
        voxel_trails
            .owners
            .get(&TrailOwnerKey::VoxelAnim(1))
            .unwrap()
            .trails
            .len(),
        70
    );
}
