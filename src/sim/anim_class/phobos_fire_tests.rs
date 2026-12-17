//! Phobos `AnimTypeExt` fire spawning and water-impact behavior.
use super::super::*;
use crate::map::resolved_terrain::{test_flat_cell, test_grid};
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::terrain_rules::LandType;
use crate::sim::anim_class::spawn::spawn_named_anim_with_owner;
use crate::sim::world::Simulation;

fn fire_rules(art_text: &str) -> RuleSet {
    let art_ini = IniFile::from_str(art_text);
    let animations: String = art_ini
        .section_names()
        .iter()
        .enumerate()
        .map(|(index, name)| format!("{index}={name}\n"))
        .collect();
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(&format!(
            "[General]\nDamageFireTypes=\nWake=WAKE\n\
             [AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n\
             SmallFire=SMALLFIRE\nLargeFire=LARGEFIRE\n\
             [CombatDamage]\nSplashList=SPLASH1,SPLASH2\n\
             [Animations]\n{animations}"
        )),
        &art_ini,
        &[],
    )
    .unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    for name in art_ini.section_names() {
        // Two frames put Middle at 1, reached by the second visit.
        art.bind_anim_frame_count_for_test(name, 2);
    }
    rules.install_art_fixture(art);
    rules
}

fn fire_sim() -> Simulation {
    let mut sim = Simulation::with_seed(7);
    let terrain = test_grid(32, 32, |x, y| test_flat_cell(x, y));
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.session.set_map_width_for_test(32);
    sim.session.set_map_height_for_test(32);
    sim
}

fn trigger_middle(sim: &mut Simulation, rules: &RuleSet, parent: AnimId, owner_house: InternedId) {
    sim.substrate.set_anim_owner_house(parent, owner_house);
    let overlays = rules.overlay_registry().clone();
    // First visit clears the first-AI guard; the next one advances frame 0 to
    // the middle frame 1 and runs AnimClass::Middle. The frame timer duration
    // is in the session's binary-frame units (900 per logic frame at Rate=1).
    let duration = sim
        .substrate
        .anims
        .get(parent)
        .map(|anim| anim.runtime.frame_timer.duration().max(1) as u32)
        .unwrap_or(1);
    for frame in [0u32, duration] {
        sim.session.set_binary_frame_for_test(frame);
        sim.visit_anim(
            parent,
            rules,
            Some(&overlays),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    }
}

fn spawn_fire_anim(
    sim: &mut Simulation,
    rules: &RuleSet,
    name: &str,
    coord: AnimWorldCoord,
    owner_house: Option<InternedId>,
) {
    assert!(spawn_named_anim_with_owner(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        name,
        coord,
        0,
        0x600,
        0,
        owner_house,
    ));
}

fn child_types(sim: &Simulation, parent: AnimId) -> Vec<(String, Option<InternedId>, Option<u64>)> {
    sim.anims()
        .filter(|&(id, _)| *id != parent)
        .map(|(_, anim)| {
            (
                sim.interner.resolve(anim.type_id).to_string(),
                anim.owner_house,
                anim.owner_entity,
            )
        })
        .collect()
}

#[test]
fn phobos_scorch_and_flamer_spawn_fire_anims_with_custom_lists() {
    let art = "[FIRE]\nScorch=yes\nRate=1\nFireAnimDisallowedLandTypes=none\n\
               ConstrainFireAnimsToCellSpots=no\nAttachFireAnimsToParent=no\n\
               SmallFireCount=2\nSmallFireAnims=SMALL_A\nSmallFireChances=1,0\n\
               SmallFireDistances=0\n\
               [FLAME]\nFlamer=yes\nRate=1\nFireAnimDisallowedLandTypes=none\n\
               ConstrainFireAnimsToCellSpots=no\nAttachFireAnimsToParent=no\n\
               SmallFireCount=2\nSmallFireChances=1,1\nSmallFireDistances=0,0\n\
               LargeFireCount=1\nLargeFireChances=1\nLargeFireDistances=0\n\
               [SMALLFIRE]\nStart=0\nRate=1\n[LARGEFIRE]\nStart=0\nRate=1\n\
               [SMALL_A]\nStart=0\nRate=1\n[WAKE]\nStart=0\nRate=1\n\
               [SPLASH1]\nStart=0\nRate=1\n[SPLASH2]\nStart=0\nRate=1\n";
    let mut rules = fire_rules(art);
    rules.set_phobos_for_test(true);
    let house_id = InternedId::from_index(3);
    let mut sim = fire_sim();
    let coord = AnimWorldCoord {
        x: 8 * 256 + 128,
        y: 8 * 256 + 128,
        z: 0,
    };
    spawn_fire_anim(&mut sim, &rules, "FIRE", coord, None);
    let parent = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id) == "FIRE")
        .map(|(&id, _)| id)
        .expect("parent anim");
    trigger_middle(&mut sim, &rules, parent, house_id);
    let spawned = child_types(&sim, parent);
    assert_eq!(
        spawned.len(),
        1,
        "chances=1,0 spawns one child: {spawned:?}"
    );
    assert_eq!(spawned[0].0, "SMALL_A");
    assert_eq!(spawned[0].1, Some(house_id), "owner house is copied");
    let child = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id) == "SMALL_A")
        .map(|(_, anim)| anim)
        .unwrap();
    assert_eq!(child.draw_flags, 0x600);
    assert!(child.runtime.loop_remaining == 1 || child.runtime.loop_remaining == 2);

    // Flamer: two default SmallFire children and one default LargeFire child.
    let mut sim = fire_sim();
    spawn_fire_anim(&mut sim, &rules, "FLAME", coord, None);
    let parent = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id) == "FLAME")
        .map(|(&id, _)| id)
        .unwrap();
    trigger_middle(&mut sim, &rules, parent, house_id);
    let spawned: Vec<String> = child_types(&sim, parent)
        .into_iter()
        .map(|(name, owner, _)| {
            assert_eq!(owner, Some(house_id));
            name
        })
        .collect();
    assert_eq!(
        spawned.iter().filter(|name| *name == "SMALLFIRE").count(),
        2
    );
    assert_eq!(
        spawned.iter().filter(|name| *name == "LARGEFIRE").count(),
        1
    );
    assert_eq!(spawned.len(), 3);

    // Stock (Phobos off) spawns no fire children even when Scorch/Flamer is set.
    let mut stock = rules.clone();
    stock.set_phobos_for_test(false);
    let mut sim = fire_sim();
    spawn_fire_anim(&mut sim, &stock, "FIRE", coord, None);
    let parent = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id) == "FIRE")
        .map(|(&id, _)| id)
        .unwrap();
    trigger_middle(&mut sim, &stock, parent, house_id);
    assert_eq!(sim.anims().count(), 1);

    // Default Scorch disallowed land types: a water cell spawns nothing.
    let mut sim = fire_sim();
    let mut water_rules = fire_rules("[FIRE]\nScorch=yes\n[SMALLFIRE]\nStart=0\n");
    water_rules.set_phobos_for_test(true);
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(8, 8)
        .unwrap()
        .land_type = LandType::Water.as_index();
    spawn_fire_anim(&mut sim, &water_rules, "FIRE", coord, None);
    assert_eq!(sim.anims().count(), 1, "scorch refuses water by default");
}

fn spawn_landing_anim(
    world: &mut Simulation,
    rules: &RuleSet,
    name: &str,
    coord: AnimWorldCoord,
) -> AnimId {
    let before_ids: Vec<_> = world.anims().map(|(&id, _)| id).collect();
    assert!(
        world.spawn_named_anim(rules, name, coord, 0, 0, 0),
        "spawn {name}"
    );
    let anim_id = world
        .anims()
        .map(|(&id, _)| id)
        .find(|id| !before_ids.contains(id))
        .expect("landing anim");
    if let Some(anim) = world.substrate.anims.get_mut(anim_id) {
        anim.bounce = None;
        anim.world_coord = coord;
    }
    anim_id
}

#[test]
fn phobos_bounce_water_uses_custom_wake_splash_and_explode_on_water() {
    let art = "[METSMALL]\nBouncer=yes\nIsMeteor=yes\nDamage=100\nWarhead=HE\n\
               ExpireAnim=EXPLODE\nWakeAnim=WAKE\nSplashAnims=SPLASH1,SPLASH2\n\
               SplashAnims.PickRandom=no\n\
               [METBIG]\nBouncer=yes\nIsMeteor=yes\nDamage=100\nWarhead=HE\n\
               ExpireAnim=EXPLODE\nExplodeOnWater=yes\n\
               [METDET]\nBouncer=yes\nIsMeteor=yes\nDamage=100\nWarhead=HE\n\
               ExpireAnim=EXPLODE\nExplodeOnWater=yes\nWarhead.Detonate=yes\n";
    let mut rules = super::super::meteor_tests::formed_rules_with_ini(
        "[Animations]\n0=METSMALL\n1=CHILD\n2=EXPLODE\n3=WAKE\n4=SPLASH1\n5=SPLASH2\n\
         6=METBIG\n7=METDET\n\
         [General]\nWake=WAKE\n[CombatDamage]\nSplashList=SPLASH1,SPLASH2\n\
         [Warheads]\n0=HE\n[HE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         CellSpread=0\n[Clear]\nBuildable=yes\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nArmor=heavy\nSpeed=4\nSight=8\nCost=1\n",
        art,
    );
    rules.set_phobos_for_test(true);
    rules.bind_anim_frame_count_for_test("METBIG", 16);
    rules.bind_anim_frame_count_for_test("METDET", 16);
    let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    world
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = LandType::Water.as_index();
    let target = world
        .spawn_object("MTNK", "Americans", 40, 40, 0, &rules)
        .expect("target tank");
    let owner = world.interner.intern("Americans");
    let before_health = world
        .substrate
        .entities
        .get_with_hot(target)
        .unwrap()
        .1
        .health()
        .current();
    let config = rules.art().anim_runtime_config("METSMALL").unwrap();
    assert!(!config.phobos_explode_on_water);
    let anim_id = spawn_landing_anim(
        &mut world,
        &rules,
        "METSMALL",
        AnimWorldCoord {
            x: 10368,
            y: 10368,
            z: 0,
        },
    );
    world.substrate.set_anim_owner_house(anim_id, owner);
    assert!(
        !world
            .anim_bounce_landing(
                anim_id,
                config,
                &rules,
                None,
                glam::IVec3::new(10368, 10368, 0),
                &mut FrameEffects::empty(),
            )
            .unwrap()
    );
    let spawned: Vec<(String, Option<InternedId>)> = world
        .anims()
        .filter(|&(id, _)| *id != anim_id)
        .map(|(_, anim)| {
            (
                world.interner.resolve(anim.type_id).to_string(),
                anim.owner_house,
            )
        })
        .collect();
    assert!(
        spawned.contains(&("WAKE".to_string(), Some(owner))),
        "custom WakeAnim spawns with owner: {spawned:?}"
    );
    assert!(
        spawned.contains(&("SPLASH2".to_string(), Some(owner))),
        "meteor + PickRandom=no picks SplashList's last entry: {spawned:?}"
    );
    assert_eq!(
        world
            .substrate
            .entities
            .get_with_hot(target)
            .unwrap()
            .1
            .health()
            .current(),
        before_health,
        "ExplodeOnWater=no deals no landing damage on water"
    );
    assert!(
        !spawned.iter().any(|(name, _)| name == "EXPLODE"),
        "no ExpireAnim on a silent water landing: {spawned:?}"
    );

    // ExplodeOnWater=yes uses the dry landing block on water: warhead damage
    // (plain area damage or Warhead.Detonate=yes) before the ExpireAnim.
    for name in ["METBIG", "METDET"] {
        let health_before = world
            .substrate
            .entities
            .get_with_hot(target)
            .unwrap()
            .1
            .health()
            .current();
        let explode_before = world
            .anims()
            .filter(|(_, anim)| world.interner.resolve(anim.type_id) == "EXPLODE")
            .count();
        let anim_id = spawn_landing_anim(
            &mut world,
            &rules,
            name,
            AnimWorldCoord {
                x: 10368,
                y: 10368,
                z: 0,
            },
        );
        world.substrate.set_anim_owner_house(anim_id, owner);
        let config = rules.art().anim_runtime_config(name).unwrap();
        let _ = world
            .anim_bounce_landing(
                anim_id,
                config,
                &rules,
                Some(rules.overlay_registry()),
                glam::IVec3::new(10368, 10368, 0),
                &mut FrameEffects::empty(),
            )
            .unwrap();
        let explode_after = world
            .anims()
            .filter(|(_, anim)| world.interner.resolve(anim.type_id) == "EXPLODE")
            .count();
        assert!(
            explode_after > explode_before,
            "{name} spawns ExpireAnim on a water explosion"
        );
        assert!(
            world
                .substrate
                .entities
                .get_with_hot(target)
                .unwrap()
                .1
                .health()
                .current()
                < health_before,
            "{name} applies Warhead.Detonate={} damage on water",
            config.phobos_warhead_detonate
        );
    }
}
