use super::*;
use crate::rules::ini_parser::IniFile;

fn rules(extra: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[BuildingTypes]\n0=B\n[B]\nStrength=100\n{extra}"
    )))
    .unwrap()
}

#[test]
fn turret_anim_frames_are_building_only_phobos_inputs() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.IdleFrames=4\n\
         TurretAnim.LowPowerIdleFrames=3\n\
         TurretAnim.FiringFrames=2\n\
         TurretAnim.LowPowerFiringFrames=5\n\
         TurretAnim.IdleRate=6\n\
         TurretAnim.FiringRate=7\n",
    );
    let object = building.object("B").unwrap();
    assert_eq!(object.turret_anim_idle_frames, 4);
    assert_eq!(object.turret_anim_low_power_idle_frames, 3);
    assert_eq!(object.turret_anim_firing_frames, 2);
    assert_eq!(object.turret_anim_low_power_firing_frames, 5);
    assert_eq!(object.turret_anim_idle_rate, 6);
    assert_eq!(object.turret_anim_firing_rate, 7);
    assert!(building.phobos());

    // A stock TurretAnim name alone must not turn Phobos on; a vehicle's
    // same extension keys are ignored rather than opening its scope.
    let stock_name = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=B\n[B]\nTurretAnim=GUN\n",
    ))
    .unwrap();
    assert!(!stock_name.phobos());
    let vehicle = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=V\n[V]\nTurretAnim.IdleFrames=9\nTurretAnim.FiringFrames=8\n",
    ))
    .unwrap();
    let object = vehicle.object("V").unwrap();
    assert_eq!(object.turret_anim_idle_frames, 1);
    assert_eq!(object.turret_anim_firing_frames, 0);
    assert!(!vehicle.phobos());
}

#[test]
fn turret_anim_defaults_keep_the_stock_single_frame() {
    let building = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=B\n[B]\nTurret=yes\nTurretAnim=GUN\n",
    ))
    .unwrap();
    let object = building.object("B").unwrap();
    assert_eq!(object.turret_anim_idle_frames, 1);
    assert_eq!(object.turret_anim_low_power_idle_frames, 0);
    assert_eq!(object.turret_anim_firing_frames, 0);
    assert_eq!(object.turret_anim_low_power_firing_frames, 0);
    assert_eq!(object.turret_anim_idle_rate, 1);
    assert_eq!(object.turret_anim_firing_rate, 1);
    let mut art = BuildingArt::default();
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 7);
    assert_eq!(art.turret_anim_mut_for_test().frame(7, true, object), 7);
}

#[test]
fn turret_anim_state_uses_block_order_and_per_block_rates() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.IdleFrames=2\n\
         TurretAnim.LowPowerIdleFrames=3\n\
         TurretAnim.FiringFrames=4\n\
         TurretAnim.LowPowerFiringFrames=5\n\
         TurretAnim.IdleRate=2\n\
         TurretAnim.FiringRate=3\n",
    );
    let object = building.object("B").unwrap();
    let mut art = BuildingArt::default();

    // High-power idle: 2 frames per facing, rate 2; shape 7 selects 14/15.
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 14);
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 14);
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 15);
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 15);

    // Low-power idle starts after the idle block: 32*2 + 7*3 = 85.
    assert_eq!(art.turret_anim_mut_for_test().frame(7, true, object), 85);

    // High-power firing starts after idle + low-power idle:
    // 32*2 + 32*3 + 7*4 = 188; rate 3 holds it there for three calls.
    assert!(art.begin_turret_anim_firing(false, object));
    assert!(!art.begin_turret_anim_firing(false, object));
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 188);
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 188);
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 188);
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 189);

    // Low-power firing is last: 32*(2+3+4) + 7*5 = 323.
    *art.turret_anim_mut_for_test() =
        vera20k_sim_world::sim::building_art_state::TurretAnimState::default();
    assert!(art.begin_turret_anim_firing(true, object));
    assert_eq!(art.turret_anim_mut_for_test().frame(7, true, object), 323);
}

#[test]
fn turret_anim_firing_ignores_a_zero_frame_block() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.FiringFrames=0\n\
         TurretAnim.LowPowerFiringFrames=2\n",
    );
    let object = building.object("B").unwrap();
    let mut art = BuildingArt::default();
    assert!(!art.begin_turret_anim_firing(false, object));
    assert!(art.begin_turret_anim_firing(true, object));
}

#[test]
fn turret_anim_firing_returns_to_the_idle_block_after_its_last_frame() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.IdleFrames=3\n\
         TurretAnim.FiringFrames=2\n",
    );
    let object = building.object("B").unwrap();
    let mut art = BuildingArt::default();
    assert!(art.begin_turret_anim_firing(false, object));

    // The firing block starts after the three-frame idle block:
    // 32*3 + 7*2 = 110, then its second frame is 111.
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 110);
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 111);

    // Its last frame clears the block; the next visit is idle frame 0:
    // 7*3 = 21.
    assert_eq!(art.turret_anim_mut_for_test().frame(7, false, object), 21);
}

#[test]
fn turret_anim_zero_low_power_idle_uses_the_idle_block() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.IdleFrames=2\n\
         TurretAnim.LowPowerIdleFrames=0\n",
    );
    let object = building.object("B").unwrap();
    let mut art = BuildingArt::default();
    assert_eq!(art.turret_anim_mut_for_test().frame(7, true, object), 14);
}

/// Regression for C6: Phobos `TurretAnim.*` presentation frames advance on
/// `BuildingArt::turret_anim_draw_frame` without mutating the serialized/hashed
/// `AnimRuntime.current_frame`, so save/load never diverges `state_hash()`.
#[test]
fn turret_anim_save_load_preserves_state_hash_determinism() {
    use crate::sim::components::AnimClassSpawnDescriptor;

    let rules_ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Sides]\nGDI=Americans\nNod=Russians\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=B\n\
         [Animations]\n0=GUN\n\
         [GUN]\n\
         [B]\nStrength=300\nFoundation=1x1\nTurret=yes\nTurretAnim=GUN\n\
         TurretAnim.IdleFrames=3\nTurretAnim.IdleRate=1\n",
    );
    let art_ini = IniFile::from_str("[GUN]\nRate=1\nLoopCount=-1\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("GUN", 36);
    rules.install_art_data(art);
    assert!(rules.phobos());
    let object = rules.object("B").unwrap();

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC6);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let bld = sim
        .spawn_object("B", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let gun_type = sim.interner.intern("GUN");
    let anim_id = sim
        .spawn_anim_object(
            &rules,
            AnimClassSpawnDescriptor::new(
                gun_type,
                12,
                12,
                crate::util::fixed_math::SimFixed::ZERO,
                crate::util::fixed_math::SimFixed::ZERO,
                0,
            ),
        )
        .unwrap();
    sim.substrate
        .entities
        .get_mut(bld)
        .unwrap()
        .building_art
        .anim_slots_mut_for_test()[9] = Some(anim_id);
    // Sync the derived AnimClass.building_slot reverse index just as
    // open_turret_anim and restore_after_snapshot_load do.
    sim.restore_after_snapshot_load()
        .expect("sync building anim slot reverse index");

    let frame = sim.session.binary_frame();
    // Advance twice so TurretAnimState moves past its default frame.
    aim_building_turret_anim(
        &mut sim.substrate.entities,
        &mut sim.substrate.anims,
        frame,
        bld,
        true,
        object,
        false,
        true,
    );
    let draw0 = sim
        .substrate
        .entities
        .get(bld)
        .unwrap()
        .building_art
        .turret_anim_draw_frame()
        .expect("Phobos draw frame populated");
    aim_building_turret_anim(
        &mut sim.substrate.entities,
        &mut sim.substrate.anims,
        frame,
        bld,
        true,
        object,
        false,
        true,
    );
    let draw1 = sim
        .substrate
        .entities
        .get(bld)
        .unwrap()
        .building_art
        .turret_anim_draw_frame()
        .expect("Phobos draw frame advances");
    assert_eq!(draw1, draw0 + 1, "presentation turret frame advances");
    let facing_frame = sim.anim(anim_id).unwrap().runtime().current_frame;
    assert!(
        facing_frame < 32,
        "AnimRuntime.current_frame stays on stock 32-step facing frame"
    );

    let terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "turret_anim", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("load snapshot")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("restore snapshot");
    sim.map.zone_grid = None;
    restored.map.zone_grid = None;
    restored.rebuild_caches_after_load(terrain.clone(), Default::default(), &rules);
    sim.rebuild_caches_after_load(terrain, Default::default(), &rules);
    // Stock snapshot load reseeds Scenario/Main RNGs from Seed0; normalize the
    // original sim's RNGs identically so this isolates turret-anim determinism.
    sim.reseed_rngs_for_stock_load();
    assert_eq!(
        sim.state_hash_owners(),
        restored.state_hash_owners(),
        "snapshot restore owners must match before next turret anim tick"
    );
    assert_eq!(sim.state_hash(), restored.state_hash());

    // Next tick on both original and restored sims keeps identical state_hash.
    aim_building_turret_anim(
        &mut sim.substrate.entities,
        &mut sim.substrate.anims,
        frame,
        bld,
        true,
        object,
        false,
        true,
    );
    aim_building_turret_anim(
        &mut restored.substrate.entities,
        &mut restored.substrate.anims,
        frame,
        bld,
        true,
        object,
        false,
        true,
    );
    assert_eq!(
        sim.state_hash(),
        restored.state_hash(),
        "save/load must never diverge state_hash on the next turret anim tick"
    );
}
