//! Phobos `AnimTypeExt` fire spawning and water-impact behavior.
use super::super::*;
use crate::map::resolved_terrain::{test_flat_cell, test_grid};
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::terrain_rules::LandType;
use crate::sim::anim_class::lifecycle::set_anim_owner_object;
use crate::sim::anim_class::spawn::{
    NamedAnimOwner, phobos_water_splash, spawn_named_anim_with_owner,
};
use crate::sim::house_state::HouseState;
use crate::sim::intern::StringInterner;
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
        NamedAnimOwner::Direct(owner_house),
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

/// The clients' Phobos rolls the chance, the pick from the list and the loop
/// count with the match's own random numbers; the newer one with copies.
#[test]
fn a_recorded_fire_draws_from_the_match() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    let coord = AnimWorldCoord {
        x: 8 * 256 + 128,
        y: 8 * 256 + 128,
        z: 0,
    };
    let clients = [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)];
    for (chance, anims, children) in [(0, "", 0), (1, "", 1), (1, "SMALL_A,SMALL_B", 1)] {
        let mut rules = fire_rules(&format!(
            "[FIRE]\nScorch=yes\nRate=1\nSmallFireAnims={anims}\nSmallFireChances={chance}\n\
             [SMALLFIRE]\nRate=1\n[SMALL_A]\nRate=1\n[SMALL_B]\nRate=1\n"
        ));
        rules.set_phobos_for_test(true);
        for client in clients {
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let mut sim = fire_sim();
            spawn_fire_anim(&mut sim, &rules, "FIRE", coord, None);
            let parent = *sim.anims().next().unwrap().0;
            let mut expected = sim.scenario_rng.clone();
            trigger_middle(&mut sim, &rules, parent, InternedId::from_index(3));
            assert_eq!(child_types(&sim, parent).len(), children);
            if client.is_some() {
                let _ = expected.random_double();
                if !anims.is_empty() {
                    expected.next_range_i32_inclusive(0, 1);
                }
                if children > 0 {
                    expected.next_range_i32_inclusive(1, 2);
                }
            }
            assert_eq!(
                sim.scenario_rng.native_state_hex(),
                expected.native_state_hex(),
                "{client:?} {chance} {anims}"
            );
        }
    }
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

fn register_test_houses(sim: &mut Simulation, names: &[&str]) -> Vec<InternedId> {
    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let id = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(id, index as i32, None, index == 0, 0, 10));
            id
        })
        .collect()
}

fn spawn_named_with_owner(
    sim: &mut Simulation,
    rules: &RuleSet,
    name: &str,
    owner: Option<InternedId>,
    phobos_owner_kind: bool,
) -> AnimId {
    let before: Vec<AnimId> = sim.anims().map(|(&id, _)| id).collect();
    let owner = if phobos_owner_kind {
        NamedAnimOwner::PhobosSetAnimOwnerHouseKind {
            owner,
            houses: &sim.houses,
        }
    } else {
        NamedAnimOwner::Direct(owner)
    };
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
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        name,
        AnimWorldCoord {
            x: 8 * 256 + 128,
            y: 8 * 256 + 128,
            z: 0,
        },
        0,
        0x600,
        0,
        owner,
    ));
    sim.anims()
        .find(|(id, _)| !before.contains(id))
        .map(|(&id, _)| id)
        .expect("spawned anim")
}

#[test]
fn phobos_owner_kind_uses_make_infantry_and_create_unit_rules_for_fire() {
    let art = "[INF_OWNED]\nStart=0\nRate=1\nMakeInfantry=0\nMakeInfantryOwner=Random\n\
               [CREATE_OWNED]\nStart=0\nRate=1\nCreateUnit=PLAIN\n\
               CreateUnit.Owner=Random\nCreateUnit.RemapAnim=no\n\
               [FIRE]\nScorch=yes\nRate=1\nFireAnimDisallowedLandTypes=none\n\
               ConstrainFireAnimsToCellSpots=no\nAttachFireAnimsToParent=no\n\
               SmallFireCount=1\nSmallFireAnims=INF_OWNED\nSmallFireChances=1\n\
               SmallFireDistances=0\n\
               [SMALLFIRE]\nStart=0\nRate=1\n[LARGEFIRE]\nStart=0\nRate=1\n\
               [WAKE]\nStart=0\nRate=1\n[SPLASH1]\nStart=0\nRate=1\n\
               [SPLASH2]\nStart=0\nRate=1\n";
    let mut rules = fire_rules(art);
    rules.set_phobos_for_test(true);
    let mut sim = fire_sim();
    let houses = register_test_houses(&mut sim, &["Americans", "Russians"]);

    let inf = spawn_named_with_owner(&mut sim, &rules, "INF_OWNED", Some(houses[0]), true);
    let inf_owner = sim
        .substrate
        .anims
        .get(inf)
        .unwrap()
        .owner_house
        .expect("MakeInfantry owner");
    assert!(houses.contains(&inf_owner));
    assert_eq!(
        sim.substrate.anims.get(inf).unwrap().remap,
        Some(AnimRemap::House(inf_owner)),
        "MakeInfantryOwner resolution applies the owner's house remap"
    );

    let created = spawn_named_with_owner(&mut sim, &rules, "CREATE_OWNED", Some(houses[0]), true);
    let created_anim = sim.substrate.anims.get(created).unwrap();
    let created_owner = created_anim.owner_house.expect("CreateUnit owner");
    assert!(houses.contains(&created_owner));
    assert_eq!(
        created_anim.remap, None,
        "CreateUnit.RemapAnim=no leaves the anim unremapped"
    );

    let mut sim = fire_sim();
    let houses = register_test_houses(&mut sim, &["Americans", "Russians"]);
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
        .unwrap();
    trigger_middle(&mut sim, &rules, parent, houses[0]);
    let child = sim
        .anims()
        .find(|&(id, anim)| *id != parent && sim.interner.resolve(anim.type_id) == "INF_OWNED")
        .map(|(_, anim)| anim)
        .expect("fire child");
    let child_owner = child.owner_house.expect("fire child owner-kind");
    assert!(houses.contains(&child_owner));
    assert_eq!(
        child.remap,
        Some(AnimRemap::House(child_owner)),
        "fire children resolve MakeInfantryOwner and remap"
    );
}

#[test]
fn phobos_water_splash_handles_pick_random_custom_none_and_default() {
    let art = "[SPLASH1]\nStart=0\nRate=1\n[SPLASH2]\nStart=0\nRate=1\n\
               [C1]\nStart=0\nRate=1\n[C2]\nStart=0\nRate=1\n\
               [CUSTOM]\nSplashAnims=C1,C2\nSplashAnims.PickRandom=yes\n\
               [CUSTOM_NORANDOM]\nSplashAnims=C1,C2\nSplashAnims.PickRandom=no\n\
               [NONE]\nSplashAnims=<none>\n\
               [DEFAULT]\nSplashAnims=<default>\n\
               [UNRESOLVED]\nSplashAnims=NO_SUCH_ANIM\n";
    let mut rules = fire_rules(art);
    rules.set_phobos_for_test(true);
    let mut interner = StringInterner::new();
    let mut rng = crate::sim::rng::SimRng::new(7);
    let config = |name| {
        rules
            .art()
            .anim_runtime_config(name)
            .expect("test anim config")
    };
    let custom = config("CUSTOM");
    let mut picked = Vec::new();
    for _ in 0..4 {
        picked.push(
            phobos_water_splash(
                &mut interner,
                &mut rng,
                &rules,
                custom.phobos_splash_anims.as_deref(),
                custom.phobos_splash_anims_pick_random,
                false,
            )
            .expect("custom splash"),
        );
    }
    assert!(
        picked
            .iter()
            .all(|name| interner.resolve(*name) == "C1" || interner.resolve(*name) == "C2"),
        "PickRandom=yes stays inside the resolved custom list"
    );
    let no_random = config("CUSTOM_NORANDOM");
    let picked = phobos_water_splash(
        &mut interner,
        &mut rng,
        &rules,
        no_random.phobos_splash_anims.as_deref(),
        no_random.phobos_splash_anims_pick_random,
        false,
    )
    .unwrap();
    assert_eq!(
        interner.resolve(picked),
        "C1",
        "PickRandom=no takes the first custom entry for a non-meteor"
    );
    let picked = phobos_water_splash(
        &mut interner,
        &mut rng,
        &rules,
        no_random.phobos_splash_anims.as_deref(),
        no_random.phobos_splash_anims_pick_random,
        true,
    )
    .unwrap();
    assert_eq!(
        interner.resolve(picked),
        "C2",
        "PickRandom=no takes the last custom entry for a meteor"
    );
    let none = config("NONE");
    assert_eq!(none.phobos_splash_anims, Some(Vec::new()));
    assert_eq!(
        phobos_water_splash(
            &mut interner,
            &mut rng,
            &rules,
            none.phobos_splash_anims.as_deref(),
            true,
            false,
        ),
        None,
        "SplashAnims=<none> replaces SplashList with an empty list"
    );
    let default = config("DEFAULT");
    assert_eq!(default.phobos_splash_anims, None);
    let picked = phobos_water_splash(
        &mut interner,
        &mut rng,
        &rules,
        default.phobos_splash_anims.as_deref(),
        false,
        false,
    )
    .unwrap();
    assert_eq!(
        interner.resolve(picked),
        "SPLASH1",
        "SplashAnims=<default> uses [CombatDamage] SplashList="
    );
    let unresolved = config("UNRESOLVED");
    assert_eq!(
        phobos_water_splash(
            &mut interner,
            &mut rng,
            &rules,
            unresolved.phobos_splash_anims.as_deref(),
            true,
            false,
        ),
        None,
        "an unresolved custom list does not fall back to SplashList"
    );
}

#[test]
fn phobos_fire_scatter_respects_constrain_fire_anims_to_cell_spots() {
    let base = "[FIRE]\nScorch=yes\nRate=1\nFireAnimDisallowedLandTypes=none\n\
                AttachFireAnimsToParent=no\nSmallFireCount=1\nSmallFireChances=1\n\
                SmallFireDistances=0.5\n%CONSTRAIN%\n\
                [SMALLFIRE]\nStart=0\nRate=1\n[LARGEFIRE]\nStart=0\nRate=1\n\
                [WAKE]\nStart=0\nRate=1\n[SPLASH1]\nStart=0\nRate=1\n\
                [SPLASH2]\nStart=0\nRate=1\n";
    let coord = AnimWorldCoord {
        x: 8 * 256 + 10,
        y: 8 * 256 + 10,
        z: 0,
    };
    let child_coord = |constrain: &str| {
        let art = base.replace("%CONSTRAIN%", constrain);
        let mut rules = fire_rules(&art);
        rules.set_phobos_for_test(true);
        let mut sim = Simulation::with_seed(7);
        let terrain = test_grid(32, 32, |x, y| test_flat_cell(x, y));
        sim.install_resolved_terrain_for_new_map(terrain);
        sim.session.set_map_width_for_test(32);
        sim.session.set_map_height_for_test(32);
        spawn_fire_anim(&mut sim, &rules, "FIRE", coord, None);
        let parent = sim
            .anims()
            .find(|(_, anim)| sim.interner.resolve(anim.type_id) == "FIRE")
            .map(|(&id, _)| id)
            .unwrap();
        trigger_middle(&mut sim, &rules, parent, InternedId::from_index(3));
        sim.anims()
            .find(|&(id, _)| *id != parent)
            .map(|(_, anim)| anim.world_coord)
            .expect("fire child")
    };
    let free = child_coord("ConstrainFireAnimsToCellSpots=no");
    assert_ne!(
        (free.x, free.y),
        (coord.x, coord.y),
        "a positive distance scatters a non-constrained child"
    );
    assert!(
        !crate::util::lepton::SUBCELL_OFFSETS.contains(&((free.x & 0xff), (free.y & 0xff))),
        "without constraint the child keeps the scattered coordinate: {free:?}"
    );
    let snapped = child_coord("ConstrainFireAnimsToCellSpots=yes");
    assert!(
        crate::util::lepton::SUBCELL_OFFSETS.contains(&((snapped.x & 0xff), (snapped.y & 0xff))),
        "ConstrainFireAnimsToCellSpots=yes snaps the child to a cell spot: {snapped:?}"
    );
}

#[test]
fn phobos_fire_uses_absolute_land_type_and_parent_owner_object_attachment() {
    let art = "[FIRE]\nScorch=yes\nRate=1\nAttachFireAnimsToParent=yes\n\
               SmallFireCount=1\nSmallFireChances=1\nSmallFireDistances=0\n\
               [FIRE_NOATTACH]\nScorch=yes\nRate=1\n\
               FireAnimDisallowedLandTypes=none\nAttachFireAnimsToParent=no\n\
               SmallFireCount=1\nSmallFireChances=1\nSmallFireDistances=0\n\
               [SMALLFIRE]\nStart=0\nRate=1\n[LARGEFIRE]\nStart=0\nRate=1\n\
               [WAKE]\nStart=0\nRate=1\n[SPLASH1]\nStart=0\nRate=1\n\
               [SPLASH2]\nStart=0\nRate=1\n";
    let mut rules = super::super::meteor_tests::formed_rules_with_ini(
        "[Animations]\n0=FIRE\n1=FIRE_NOATTACH\n2=SMALLFIRE\n3=LARGEFIRE\n\
         4=WAKE\n5=SPLASH1\n6=SPLASH2\n\
         [General]\nWake=WAKE\n[AudioVisual]\nSmallFire=SMALLFIRE\nLargeFire=LARGEFIRE\n\
         [CombatDamage]\nSplashList=SPLASH1,SPLASH2\n\
         [Warheads]\n0=HE\n[HE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         CellSpread=0\n[Clear]\nBuildable=yes\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nArmor=heavy\nSpeed=4\nSight=8\nCost=1\n",
        art,
    );
    rules.set_phobos_for_test(true);
    rules.bind_anim_frame_count_for_test("FIRE", 2);
    rules.bind_anim_frame_count_for_test("FIRE_NOATTACH", 2);
    rules.bind_anim_frame_count_for_test("SMALLFIRE", 2);
    let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    let tank = world
        .spawn_object("MTNK", "Americans", 20, 20, 0, &rules)
        .expect("parent owner tank");
    let owner = world.interner.intern("Americans");
    world
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(0, 0)
        .unwrap()
        .land_type = LandType::Water.as_index();
    let coord = AnimWorldCoord {
        x: 20 * 256 + 128,
        y: 20 * 256 + 128,
        z: 0,
    };
    let parent_for = |world: &mut Simulation, name: &str| {
        let anim_id = spawn_landing_anim(world, &rules, name, coord);
        assert!(set_anim_owner_object(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            anim_id,
            Some(tank),
            &rules,
        ));
        anim_id
    };
    let parent = parent_for(&mut world, "FIRE");
    assert_eq!(
        world.substrate.anims.get(parent).unwrap().owner_entity,
        Some(tank),
        "the parent is attached to the tank"
    );
    trigger_middle(&mut world, &rules, parent, owner);
    let child = world
        .anims()
        .find(|(_, anim)| world.interner.resolve(anim.type_id) == "SMALLFIRE")
        .map(|(_, anim)| anim)
        .expect("attached anim spawned a child on the absolute clear cell");
    assert_eq!(
        child.owner_entity,
        Some(tank),
        "AttachFireAnimsToParent=yes copies the parent owner object"
    );

    world.session.set_binary_frame_for_test(0);
    let parent_no = parent_for(&mut world, "FIRE_NOATTACH");
    let children_before: Vec<AnimId> = world
        .anims()
        .filter(|(_, anim)| world.interner.resolve(anim.type_id) == "SMALLFIRE")
        .map(|(&id, _)| id)
        .collect();
    trigger_middle(&mut world, &rules, parent_no, owner);
    let child_no = world
        .anims()
        .find(|&(id, anim)| {
            !children_before.contains(id) && world.interner.resolve(anim.type_id) == "SMALLFIRE"
        })
        .map(|(_, anim)| anim)
        .expect("unattached fire child");
    assert!(
        child_no.owner_entity.is_none(),
        "AttachFireAnimsToParent=no leaves the child unattached"
    );
}

#[test]
fn phobos_bounce_wake_splash_expire_use_owner_kind_for_custom_owned_types() {
    let art = "[MET]\nBouncer=yes\nIsMeteor=yes\nDamage=0\nWarhead=HE\n\
               ExpireAnim=EXPIRE_OWNED\nWakeAnim=WAKE_OWNED\n\
               SplashAnims=SPLASH_OWNED\nSplashAnims.PickRandom=no\n\
               [METLAND]\nBouncer=yes\nIsMeteor=yes\nDamage=0\nWarhead=HE\n\
               ExpireAnim=EXPIRE_OWNED\n\
               [EXPIRE_OWNED]\nStart=0\nRate=1\nMakeInfantry=0\n\
               MakeInfantryOwner=Random\n\
               [WAKE_OWNED]\nStart=0\nRate=1\nMakeInfantry=0\n\
               MakeInfantryOwner=Random\n\
               [SPLASH_OWNED]\nStart=0\nRate=1\nMakeInfantry=0\n\
               MakeInfantryOwner=Random\n";
    let mut rules = super::super::meteor_tests::formed_rules_with_ini(
        "[Animations]\n0=MET\n1=METLAND\n2=EXPIRE_OWNED\n3=WAKE_OWNED\n4=SPLASH_OWNED\n\
         [General]\nWake=WAKE_OWNED\n[CombatDamage]\nSplashList=SPLASH_OWNED\n\
         [Warheads]\n0=HE\n[HE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         CellSpread=0\n[Clear]\nBuildable=yes\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nArmor=heavy\nSpeed=4\nSight=8\nCost=1\n",
        art,
    );
    rules.set_phobos_for_test(true);
    rules.bind_anim_frame_count_for_test("MET", 16);
    rules.bind_anim_frame_count_for_test("METLAND", 16);
    rules.bind_anim_frame_count_for_test("EXPIRE_OWNED", 2);
    rules.bind_anim_frame_count_for_test("WAKE_OWNED", 2);
    rules.bind_anim_frame_count_for_test("SPLASH_OWNED", 2);
    let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    world
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = LandType::Water.as_index();
    let owner = world.interner.intern("Americans");
    let registered: Vec<InternedId> = world.houses.order().to_vec();
    let mut spawned = Vec::new();
    let mut spawn_and_land = |world: &mut Simulation, name: &str, x: i32, y: i32| {
        let anim_id = spawn_landing_anim(world, &rules, name, AnimWorldCoord { x, y, z: 0 });
        world.substrate.set_anim_owner_house(anim_id, owner);
        let before: Vec<AnimId> = world.anims().map(|(&id, _)| id).collect();
        let config = rules.art().anim_runtime_config(name).unwrap();
        let _ = world
            .anim_bounce_landing(
                anim_id,
                config,
                &rules,
                Some(rules.overlay_registry()),
                glam::IVec3::new(x, y, 0),
                &mut FrameEffects::empty(),
            )
            .unwrap();
        for (id, anim) in world.anims() {
            if !before.contains(id) {
                spawned.push((
                    world.interner.resolve(anim.type_id).to_string(),
                    anim.owner_house,
                    anim.remap,
                ));
            }
        }
    };
    spawn_and_land(&mut world, "MET", 10368, 10368);
    spawn_and_land(&mut world, "METLAND", 10624, 10368);
    for name in ["WAKE_OWNED", "SPLASH_OWNED", "EXPIRE_OWNED"] {
        let row = spawned
            .iter()
            .find(|(kind, _, _)| kind == name)
            .unwrap_or_else(|| panic!("{name} spawned: {spawned:?}"));
        let house = row.1.unwrap_or_else(|| panic!("{name} owner house"));
        assert!(
            registered.contains(&house),
            "{name} owner {house:?} is registered"
        );
        assert_eq!(
            row.2,
            Some(AnimRemap::House(house)),
            "{name} resolves MakeInfantryOwner and remaps"
        );
    }
}

#[test]
fn phobos_bounce_stopped_uses_owner_object_house_for_water_anims() {
    use crate::sim::bounce::BounceState;
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
    let art = "[METSMALL]\nIsMeteor=yes\nBouncer=yes\nDamage=0\nWarhead=HE\n\
               WakeAnim=WAKE\nSplashAnims=SPLASH\n\
               [WAKE]\nStart=0\nRate=1\n[SPLASH]\nStart=0\nRate=1\n";
    let mut rules = super::super::meteor_tests::formed_rules_with_ini(
        "[Animations]\n0=METSMALL\n1=WAKE\n2=SPLASH\n\
         [General]\nWake=WAKE\n[CombatDamage]\nSplashList=SPLASH\n\
         [Warheads]\n0=HE\n[HE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         CellSpread=0\n[Clear]\nBuildable=yes\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nArmor=heavy\nSpeed=4\nSight=8\nCost=1\n",
        art,
    );
    rules.set_phobos_for_test(true);
    rules.bind_anim_frame_count_for_test("METSMALL", 16);
    rules.bind_anim_frame_count_for_test("SPLASH", 2);
    let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    world
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = LandType::Water.as_index();
    let tank = world
        .spawn_object("MTNK", "Americans", 40, 40, 0, &rules)
        .expect("owner tank");
    let owner = world.interner.intern("Americans");
    let before_ids: Vec<AnimId> = world.anims().map(|(&id, _)| id).collect();
    let location = AnimWorldCoord {
        x: 10368,
        y: 10368,
        z: 0,
    };
    assert!(world.spawn_named_anim(&rules, "METSMALL", location, 0, 0, 0));
    let id = world
        .anims()
        .map(|(&id, _)| id)
        .find(|id| !before_ids.contains(id))
        .expect("bouncer anim");
    assert!(set_anim_owner_object(
        &mut world.substrate,
        &world.interner,
        &mut world.terrain_objects,
        world.map.resolved_terrain.as_ref(),
        id,
        Some(tank),
        &rules,
    ));
    assert_eq!(world.substrate.anims.get(id).unwrap().owner_house, None);
    assert_eq!(
        world.substrate.anims.get(id).unwrap().owner_entity,
        Some(tank)
    );
    let f32_bits = |value: f32| NativeF32Bits::from_bits(value.to_bits());
    let identity = f32_bits(1.0);
    let zero = NativeF32Bits::POSITIVE_ZERO;
    let body = BounceState::from_native_for_test(
        NativeF64Bits::POSITIVE_ZERO,
        NativeF64Bits::POSITIVE_ZERO,
        NativeF64Bits::POSITIVE_ZERO,
        [f32_bits(10368.0), f32_bits(10368.0), f32_bits(0.0)],
        [zero, zero, zero],
        [zero, zero, zero, identity],
        [zero, zero, zero, identity],
    );
    {
        let anim = world.substrate.anims.get_mut(id).unwrap();
        anim.bounce = Some(body);
        anim.world_coord = location;
    }
    let overlays = rules.overlay_registry().clone();
    world
        .visit_anim(id, &rules, Some(&overlays), &mut FrameEffects::empty())
        .unwrap();
    let spawned: Vec<_> = world
        .anims()
        .filter(|&(anim_id, _)| !before_ids.contains(anim_id) && *anim_id != id)
        .map(|(_, anim)| {
            (
                world.interner.resolve(anim.type_id).to_string(),
                anim.owner_house,
            )
        })
        .collect();
    assert_eq!(spawned.len(), 2, "wake and splash spawned: {spawned:?}");
    assert!(
        spawned.iter().all(|(_, house)| *house == Some(owner)),
        "the Stopped snapshot resolves the owner object's house: {spawned:?}"
    );
}

#[test]
fn phobos_bounce_water_above_deck_and_land_take_the_dry_impact_branch() {
    let art = "[MET]\nBouncer=yes\nIsMeteor=yes\nDamage=50\nWarhead=HE\n\
               ExpireAnim=EXPLODE\nWakeAnim=WAKE\nSplashAnims=SPLASH\n\
               [EXPLODE]\nStart=0\nRate=1\n[WAKE]\nStart=0\nRate=1\n\
               [SPLASH]\nStart=0\nRate=1\n";
    let mut rules = super::super::meteor_tests::formed_rules_with_ini(
        "[Animations]\n0=MET\n1=EXPLODE\n2=WAKE\n3=SPLASH\n\
         [General]\nWake=WAKE\n[CombatDamage]\nSplashList=SPLASH\n\
         [Warheads]\n0=HE\n[HE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         CellSpread=0\n[Clear]\nBuildable=yes\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nArmor=heavy\nSpeed=4\nSight=8\nCost=1\n",
        art,
    );
    rules.set_phobos_for_test(true);
    rules.bind_anim_frame_count_for_test("MET", 16);
    rules.bind_anim_frame_count_for_test("EXPLODE", 2);
    rules.bind_anim_frame_count_for_test("WAKE", 2);
    rules.bind_anim_frame_count_for_test("SPLASH", 2);
    let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    world
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = LandType::Water.as_index();
    let config = rules.art().anim_runtime_config("MET").unwrap();
    let launch = |world: &mut Simulation, x: i32, y: i32, z: i32| {
        let anim_id = spawn_landing_anim(world, &rules, "MET", AnimWorldCoord { x, y, z: 0 });
        let before: Vec<AnimId> = world.anims().map(|(&id, _)| id).collect();
        let _ = world
            .anim_bounce_landing(
                anim_id,
                config,
                &rules,
                Some(rules.overlay_registry()),
                glam::IVec3::new(x, y, z),
                &mut FrameEffects::empty(),
            )
            .unwrap();
        let spawned: Vec<String> = world
            .anims()
            .filter(|&(id, _)| !before.contains(id) && *id != anim_id)
            .map(|(_, anim)| world.interner.resolve(anim.type_id).to_string())
            .collect();
        (anim_id, spawned)
    };
    let deck = crate::sim::anim_class::bounce::bounce_landing_deck_z(
        world.map.resolved_terrain.as_ref(),
        &world.map.shared_cell_dummy,
        glam::IVec3::new(10368, 10368, 0),
    );
    let (_, above_deck) = launch(&mut world, 10368, 10368, deck);
    assert!(
        above_deck.iter().any(|name| name == "EXPLODE"),
        "a water cell above the deck takes the dry branch: {above_deck:?}"
    );
    assert!(
        !above_deck
            .iter()
            .any(|name| name == "WAKE" || name == "SPLASH"),
        "above-deck water spawns no wake or splash: {above_deck:?}"
    );
    let (_, land) = launch(&mut world, 10624, 10368, 0);
    assert!(
        land.iter().any(|name| name == "EXPLODE"),
        "a clear-land cell takes the dry branch regardless of ExplodeOnWater: {land:?}"
    );
    assert!(
        !land.iter().any(|name| name == "WAKE" || name == "SPLASH"),
        "land spawns no water splash: {land:?}"
    );
}

#[test]
fn phobos_bounce_warhead_detonate_has_no_source_house_while_plain_damage_keeps_owner() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let art = "[MET]\nBouncer=yes\nIsMeteor=yes\nDamage=50\nWarhead=EnemyOnlyWH\n\
               ExpireAnim=EXPLODE\nWarhead.Detonate=yes\n\
               [METPLAIN]\nBouncer=yes\nIsMeteor=yes\nDamage=50\n\
               Warhead=EnemyOnlyWH\nExpireAnim=EXPLODE\n\
               [EXPLODE]\nStart=0\nRate=1\n";
    let mut rules = super::super::meteor_tests::formed_rules_with_ini(
        "[General]\nAres=yes\nPhobos=yes\nWake=WAKE\n\
         [Sides]\nGDI=Americans\nNod=Russians\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Animations]\n0=MET\n1=METPLAIN\n2=EXPLODE\n3=WAKE\n\
         4=SPLASH1\n5=SPLASH2\n\
         [CombatDamage]\nSplashList=SPLASH1,SPLASH2\n\
         [Warheads]\n0=EnemyOnlyWH\n[EnemyOnlyWH]\nCellSpread=12.0\n\
         PercentAtMax=1.0\nAffectsAllies=no\nAffectsOwner=no\nAffectsEnemies=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Clear]\nBuildable=yes\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nArmor=heavy\nSpeed=4\nSight=8\nCost=1\n",
        art,
    );
    assert!(rules.ares(), "Ares must be active for AffectsOwner=no");
    rules.set_phobos_for_test(true);
    rules.bind_anim_frame_count_for_test("MET", 16);
    rules.bind_anim_frame_count_for_test("METPLAIN", 16);
    let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    let us = world.interner.intern("Americans");
    let target = world
        .spawn_object("MTNK", "Americans", 20, 20, 0, &rules)
        .expect("owner tank");
    let ally = world
        .spawn_object("MTNK", "Americans", 20, 21, 0, &rules)
        .expect("second owner tank");
    let enemy = world
        .spawn_object("MTNK", "Russians", 20, 22, 0, &rules)
        .expect("enemy tank");
    let health = |world: &Simulation, id| {
        world
            .substrate
            .entities
            .get_with_hot(id)
            .unwrap()
            .1
            .health()
            .current()
    };
    let launch = |world: &mut Simulation, name: &str| {
        let anim_id = spawn_landing_anim(
            world,
            &rules,
            name,
            AnimWorldCoord {
                x: 20 * 256 + 128,
                y: 20 * 256 + 128,
                z: 0,
            },
        );
        world.substrate.set_anim_owner_house(anim_id, us);
        let config = rules.art().anim_runtime_config(name).unwrap();
        let _ = world
            .anim_bounce_landing(
                anim_id,
                config,
                &rules,
                Some(rules.overlay_registry()),
                glam::IVec3::new(20 * 256 + 128, 20 * 256 + 128, 0),
                &mut FrameEffects::empty(),
            )
            .unwrap();
    };
    let before = [
        health(&world, target),
        health(&world, ally),
        health(&world, enemy),
    ];
    launch(&mut world, "MET");
    let after_detonate = [
        health(&world, target),
        health(&world, ally),
        health(&world, enemy),
    ];
    assert!(
        after_detonate[0] < before[0] && after_detonate[1] < before[1],
        "DetonateAt(..., nullptr, ...) has no source house, so AffectsOwner=no cannot spare the owner's tanks: {before:?} -> {after_detonate:?}"
    );
    assert!(
        after_detonate[2] < before[2],
        "DetonateAt still damages the enemy tank: {before:?} -> {after_detonate:?}"
    );
    let before_plain = after_detonate;
    launch(&mut world, "METPLAIN");
    let after_plain = [
        health(&world, target),
        health(&world, ally),
        health(&world, enemy),
    ];
    assert_eq!(
        after_plain[0], before_plain[0],
        "plain area damage with Warhead.Detonate=no keeps the landing owner house"
    );
    assert_eq!(
        after_plain[1], before_plain[1],
        "plain area damage spares the owner house's second tank"
    );
    assert!(
        after_plain[2] < before_plain[2],
        "plain area damage still damages the enemy tank: {before_plain:?} -> {after_plain:?}"
    );
}

#[test]
fn phobos_fire_rng_copy_keeps_global_stream_for_global_draws_only() {
    let art = "[FIRE]\nScorch=yes\nRate=1\nFireAnimDisallowedLandTypes=none\n\
               ConstrainFireAnimsToCellSpots=no\nAttachFireAnimsToParent=no\n\
               SmallFireCount=2\nSmallFireAnims=SMALL_A\nSmallFireChances=1,0\n\
               SmallFireDistances=0\n\
               [FIRE_OWNED]\nScorch=yes\nRate=1\nFireAnimDisallowedLandTypes=none\n\
               ConstrainFireAnimsToCellSpots=no\nAttachFireAnimsToParent=no\n\
               SmallFireCount=1\nSmallFireAnims=INF_OWNED\nSmallFireChances=1\n\
               SmallFireDistances=0\n\
               [SMALLFIRE]\nStart=0\nRate=1\n[LARGEFIRE]\nStart=0\nRate=1\n\
               [SMALL_A]\nStart=0\nRate=1\n\
               [INF_OWNED]\nStart=0\nRate=1\nMakeInfantry=0\n\
               MakeInfantryOwner=Random\n";
    let mut rules = fire_rules(art);
    rules.set_phobos_for_test(true);
    let coord = AnimWorldCoord {
        x: 8 * 256 + 128,
        y: 8 * 256 + 128,
        z: 0,
    };

    // Chance rolls, list picks and loop-count draws come from the copy taken at
    // `SpawnFireAnims` entry, so a spawn with no global-RNG step leaves the
    // Scenario stream untouched.
    let mut sim = fire_sim();
    let houses = register_test_houses(&mut sim, &["Americans", "Russians"]);
    spawn_fire_anim(&mut sim, &rules, "FIRE", coord, None);
    let parent = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id) == "FIRE")
        .map(|(&id, _)| id)
        .unwrap();
    let before = sim.scenario_rng.native_state_hex();
    trigger_middle(&mut sim, &rules, parent, houses[0]);
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        before,
        "fire child chance/list/loop draws must not advance the Scenario RNG"
    );

    // A `MakeInfantryOwner=Random` child resolves its house on the Scenario
    // stream (exactly one draw); the fire loop's own draws stay local.
    let mut sim = fire_sim();
    let houses = register_test_houses(&mut sim, &["Americans", "Russians"]);
    spawn_fire_anim(&mut sim, &rules, "FIRE_OWNED", coord, None);
    let parent = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id) == "FIRE_OWNED")
        .map(|(&id, _)| id)
        .unwrap();
    let mut expected = sim.scenario_rng.clone();
    let _ = expected.next_range_i32_inclusive(0, sim.houses.order().len() as i32 - 1);
    trigger_middle(&mut sim, &rules, parent, houses[0]);
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        expected.native_state_hex(),
        "only the global MakeInfantryOwner=Random house draw advances the Scenario RNG"
    );
    let child = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id) == "INF_OWNED")
        .map(|(_, anim)| anim)
        .expect("owned fire child");
    assert!(
        child
            .owner_house
            .is_some_and(|owner| houses.contains(&owner)),
        "MakeInfantryOwner=Random resolves a registered house"
    );
}

#[test]
fn phobos_fire_constructor_middle_resolves_owner_kind_with_houses() {
    let art = "[FIRE]\nScorch=yes\nRate=1\nFireAnimDisallowedLandTypes=none\n\
               ConstrainFireAnimsToCellSpots=no\nAttachFireAnimsToParent=no\n\
               SmallFireCount=1\nSmallFireAnims=INF_OWNED\nSmallFireChances=1\n\
               SmallFireDistances=0\n\
               [SMALLFIRE]\nStart=0\nRate=1\n[LARGEFIRE]\nStart=0\nRate=1\n\
               [INF_OWNED]\nStart=0\nRate=1\nMakeInfantry=0\n\
               MakeInfantryOwner=Random\n";
    let mut rules = fire_rules(art);
    rules.set_phobos_for_test(true);
    // Middle=0 makes `middle_frame(config)` None, so the constructor-time
    // `AnimClass::Start` calls `Middle` before returning.
    rules.bind_anim_frame_count_for_test("FIRE", 0);
    let mut sim = fire_sim();
    let houses = register_test_houses(&mut sim, &["Americans", "Russians"]);
    let type_name = sim.interner.intern("FIRE");
    sim.interner.cover_types(&rules);
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        ..crate::sim::components::AnimClassSpawnDescriptor::new(
            type_name,
            8,
            8,
            crate::util::fixed_math::SIM_ZERO,
            crate::util::fixed_math::SIM_ZERO,
            0,
        )
    };
    let coord = AnimWorldCoord {
        x: 8 * 256 + 128,
        y: 8 * 256 + 128,
        z: 0,
    };
    let parent = sim
        .spawn_anim_at_world(&rules, descriptor, coord)
        .expect("constructor-time fire anim");
    let child = sim
        .anims()
        .find(|&(id, anim)| *id != parent && sim.interner.resolve(anim.type_id) == "INF_OWNED")
        .map(|(_, anim)| anim)
        .expect("constructor-time fire child");
    let owner = child
        .owner_house
        .expect("constructor child resolves MakeInfantryOwner");
    assert!(houses.contains(&owner));
    assert_eq!(
        child.remap,
        Some(AnimRemap::House(owner)),
        "constructor child applies the owner's house remap"
    );
}
