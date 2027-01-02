//! Phobos `CreateUnit=` animation completion.

use super::super::*;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::sim::anim_class::anim_phobos_visible_to;
use crate::sim::anim_class::lifecycle::set_anim_owner_object;
use crate::sim::anim_class::spawn::{NamedAnimOwner, spawn_named_anim_with_owner};
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::mission::{MissionId, MissionType};

fn create_rules(art_text: &str) -> RuleSet {
    create_rules_with_building(art_text, "", "", "")
}

fn create_rules_with_building(
    art_text: &str,
    building_list: &str,
    building_rules: &str,
    building_art: &str,
) -> RuleSet {
    let anim_ini = IniFile::from_str(art_text);
    let animations: String = anim_ini
        .section_names()
        .iter()
        .enumerate()
        .map(|(index, name)| format!("{index}={name}\n"))
        .collect();
    let all_art_text = if building_art.is_empty() {
        art_text.to_string()
    } else {
        format!("{art_text}\n{building_art}")
    };
    let art_ini = IniFile::from_str(&all_art_text);
    let rules_text = "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\n\
         [General]\nDamageFireTypes=\n\
         [AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n\
         [InfantryTypes]\n0=E1\n\
         [VehicleTypes]\n0=HTK\n1=TANK\n\
         [AircraftTypes]\n0=ZEP\n1=FLYER\n\
         [BuildingTypes]\n__BUILDING_LIST__\n\
         [E1]\nImage=GI\nStrength=100\nArmor=none\nSpeed=4\nCost=100\nSight=5\n\
         [HTK]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nSight=6\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [TANK]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nSight=6\nTurret=yes\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [ZEP]\nStrength=300\nArmor=heavy\nSpeed=8\nSight=8\nBalloonHover=yes\n\
         JumpJet=yes\nJumpjetSpeed=30\nJumpjetClimb=10\nJumpjetHeight=500\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\nMovementZone=Fly\n\
         [FLYER]\nStrength=300\nArmor=heavy\nSpeed=8\nSight=8\nAirportBound=no\n\
         Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Fly\n\
         [ParticleSystems]\n0=ATTACHEDSMOKE\n1=ATTACHEDFIRE\n2=FIREPARTICLE\n\
         [ATTACHEDSMOKE]\nBehavesLike=Smoke\nHoldsWhat=ATTACHEDP\n\
         SpawnFrames=1\nSpawnCutoff=99\nLifetime=2\n\
         [ATTACHEDFIRE]\nBehavesLike=Fire\nHoldsWhat=FIREPARTICLE\n\
         SpawnFrames=1\nSpawnCutoff=99\nLifetime=2\n\
         [Particles]\n0=ATTACHEDP\n1=FIREPARTICLE\n\
         [ATTACHEDP]\nBehavesLike=Smoke\nMaxEC=0\n\
         [FIREPARTICLE]\nBehavesLike=Fire\nMaxEC=1\nMaxDC=1\nVelocity=1.0\n\
         [Animations]\n__BUILDING_RULES__\n"
        .replace("__BUILDING_LIST__", building_list)
        .replace("__BUILDING_RULES__", building_rules);
    let mut rules_ini = IniFile::from_str(&rules_text);
    rules_ini.merge(&IniFile::from_str(&format!("[Animations]\n{animations}")));
    let mut rules =
        RuleSet::from_ini_with_fixed_art_and_sounds_for_test(&rules_ini, &art_ini, &[]).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    for name in anim_ini.section_names() {
        art.bind_anim_frame_count_for_test(name, 2);
    }
    rules.install_art_fixture(art);
    rules.set_phobos_for_test(true);
    rules
}

fn create_sim_with_art(art_text: &str) -> (Simulation, RuleSet, Vec<InternedId>) {
    let rules = create_rules(art_text);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let houses = vec![
        sim.interner.intern("Americans"),
        sim.interner.intern("Russians"),
    ];
    (sim, rules, houses)
}

fn create_sim() -> (Simulation, RuleSet, Vec<InternedId>) {
    create_sim_with_art(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=E1\nCreateUnit.Owner=Invoker\nCreateUnit.Facing=64\n\
         CreateUnit.RandomFacing=no\nCreateUnit.Mission=Move\n\
         CreateUnit.SpawnAnim=SPAWN_FX\n\
         [SPAWN_FX]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n",
    )
}

fn request_create_unit(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    invoker: u64,
) -> AnimId {
    request_create_unit_at(sim, rules, owner, invoker, 8, 8, 0)
}

fn request_create_unit_at(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    invoker: u64,
    rx: i32,
    ry: i32,
    z: i32,
) -> AnimId {
    let before = sim.anims().map(|(&id, _)| id).collect::<Vec<_>>();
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
        "SPAWN_UNIT",
        AnimWorldCoord {
            x: rx * 256 + 128,
            y: ry * 256 + 128,
            z,
        },
        0,
        0x600,
        0,
        NamedAnimOwner::Direct(Some(owner)),
    ));
    let anim = sim
        .anims()
        .find(|(id, _)| !before.contains(id))
        .map(|(&id, _)| id)
        .expect("spawned SPAWN_UNIT anim");
    sim.substrate
        .set_anim_invoker(anim, Some(invoker), Some(owner));
    anim
}

fn complete_create_anim(sim: &mut Simulation, rules: &RuleSet, anim: AnimId) {
    let overlays = rules.overlay_registry().clone();
    sim.session.set_binary_frame_for_test(0);
    sim.visit_anim(
        anim,
        rules,
        Some(&overlays),
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.session.set_binary_frame_for_test(1);
    sim.visit_anim(
        anim,
        rules,
        Some(&overlays),
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
}

#[test]
fn phobos_create_unit_spawns_unit_with_owner_facing_mission_and_spawn_anim() {
    let (mut sim, rules, houses) = create_sim();
    let e1 = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .expect("E1 rules")
        .clone();
    let invoker = sim
        .construct_resolved_object_limbo_at_height(
            &e1,
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("invoker entity");
    let anim = request_create_unit(&mut sim, &rules, houses[1], invoker);
    let before_entities = sim.entities().keys_sorted();
    complete_create_anim(&mut sim, &rules, anim);

    let created = sim
        .entities()
        .keys_sorted()
        .into_iter()
        .filter(|id| !before_entities.contains(id))
        .collect::<Vec<_>>();
    assert_eq!(created.len(), 1, "CreateUnit spawns exactly one techno");
    let unit = created[0];
    {
        let entity = sim.substrate.entities.get(unit).unwrap();
        assert_eq!(sim.interner.resolve(entity.type_ref()), "E1");
        assert_eq!(entity.owner(), houses[1]);
        assert_eq!((entity.position.rx(), entity.position.ry()), (8, 8));
    }
    let frame = sim.session.binary_frame();
    assert_eq!(
        sim.substrate.entities.body_facing_dir(unit, frame),
        Some(64),
        "CreateUnit.Facing with RandomFacing=no"
    );
    let mission = sim
        .substrate
        .entities
        .mission(unit)
        .expect("created mission");
    assert_eq!(mission.queued(), MissionId::from_known(MissionType::Move));

    let spawn_anims = sim
        .anims()
        .map(|(&id, object)| (id, sim.interner.resolve(object.type_id).to_string()))
        .filter(|(id, name)| *id != anim && name == "SPAWN_FX")
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    assert_eq!(spawn_anims.len(), 1, "CreateUnit.SpawnAnim child");
    let spawn = sim
        .anims()
        .find(|(id, _)| **id == spawn_anims[0])
        .map(|(_, object)| object)
        .expect("SPAWN_FX object");
    assert_eq!(spawn.owner_house, Some(houses[1]));
    assert_eq!(
        spawn.owner_entity, None,
        "CreateRandomAnim passes invoker=true but ownedObject=false"
    );
    assert_eq!(spawn.invoker, Some(invoker));
    assert_eq!(spawn.invoker_house, Some(houses[1]));
}

#[test]
fn phobos_create_unit_defaults_to_facing_zero_and_guard_when_not_configured() {
    let (mut sim, rules, houses) = create_sim_with_art(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=E1\nCreateUnit.Owner=Invoker\nCreateUnit.RandomFacing=no\n",
    );
    let e1 = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .expect("E1 rules")
        .clone();
    let invoker = sim
        .construct_resolved_object_limbo_at_height(
            &e1,
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("invoker entity");
    let anim = request_create_unit(&mut sim, &rules, houses[1], invoker);
    let before_entities = sim.entities().keys_sorted();
    complete_create_anim(&mut sim, &rules, anim);
    let unit = sim
        .entities()
        .keys_sorted()
        .into_iter()
        .find(|id| !before_entities.contains(id))
        .expect("CreateUnit spawns one techno");
    let frame = sim.session.binary_frame();
    assert_eq!(
        sim.substrate.entities.body_facing_dir(unit, frame),
        Some(0),
        "CreateUnit.Facing defaults to 0"
    );
    let mission = sim
        .substrate
        .entities
        .mission(unit)
        .expect("created mission");
    assert_eq!(
        mission.effective(),
        MissionId::from_known(MissionType::Guard),
        "CreateUnit.Mission defaults to Guard; a guard-constructed unit already runs it"
    );
}

#[test]
fn phobos_create_unit_balloon_hover_jumpjet_sets_straight_ascend_and_facing() {
    let (mut sim, rules, houses) = create_sim_with_art(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=ZEP\nCreateUnit.Owner=Invoker\nCreateUnit.Facing=192\n\
         CreateUnit.RandomFacing=no\nCreateUnit.Mission=Guard\n",
    );
    let invoker_type = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .expect("E1 rules")
        .clone();
    let invoker = sim
        .construct_resolved_object_limbo_at_height(
            &invoker_type,
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("invoker entity");
    let anim = request_create_unit(&mut sim, &rules, houses[1], invoker);
    let before_entities = sim.entities().keys_sorted();
    complete_create_anim(&mut sim, &rules, anim);
    let created = sim
        .entities()
        .keys_sorted()
        .into_iter()
        .filter(|id| !before_entities.contains(id))
        .collect::<Vec<_>>();
    assert_eq!(created.len(), 1, "CreateUnit spawns exactly one aircraft");
    let unit = created[0];
    let frame = sim.session.binary_frame();
    let entity = sim.substrate.entities.get(unit).unwrap();
    assert_eq!(sim.interner.resolve(entity.type_ref()), "ZEP");
    let current = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let runtime = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.jumpjet_runtime())
        .expect("ZEP jumpjet runtime");
    assert!(runtime.moving(), "BalloonHover CreateUnit starts moving");
    assert!(
        runtime.straight_ascend(),
        "BalloonHover CreateUnit sets JumpjetStraightAscend"
    );
    assert_eq!(runtime.destination(), current);
    assert_eq!(
        runtime.flight().facing().current(frame),
        192 << 8,
        "LocomotionFacing takes CreateUnit.Facing"
    );
}

#[test]
fn phobos_create_unit_inherits_death_facing_and_turret_facing() {
    let turret_of = |sim: &Simulation, unit| {
        sim.substrate
            .entities
            .get(unit)
            .unwrap()
            .barrel_facing
            .expect("TANK has a turret")
            .current(sim.session().binary_frame())
    };
    for turret_raw in [0x4000, 0x4080] {
        let (mut sim, rules, houses) = create_sim_with_art(
            "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
             CreateUnit=TANK\nCreateUnit.Owner=Invoker\nCreateUnit.Facing=64\n\
             CreateUnit.RandomFacing=no\nCreateUnit.InheritFacings=yes\n\
             CreateUnit.InheritTurretFacings=yes\nCreateUnit.Mission=Guard\n",
        );
        let invoker_type = rules
            .object_in_category(ObjectCategory::Infantry, "E1")
            .expect("E1 rules")
            .clone();
        let invoker = sim
            .construct_resolved_object_limbo_at_height(
                &invoker_type,
                "Americans",
                10,
                10,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("invoker entity");
        let anim = request_create_unit(&mut sim, &rules, houses[1], invoker);
        assert!(
            sim.substrate
                .set_anim_death_facts(anim, true, Some(200), true, Some(turret_raw))
        );
        let before_entities = sim.entities().keys_sorted();
        complete_create_anim(&mut sim, &rules, anim);
        let created = sim
            .entities()
            .keys_sorted()
            .into_iter()
            .filter(|id| !before_entities.contains(id))
            .collect::<Vec<_>>();
        assert_eq!(created.len(), 1);
        let unit = created[0];
        let frame = sim.session().binary_frame();
        assert_eq!(
            sim.substrate.entities.body_facing_dir(unit, frame),
            Some(200),
            "CreateUnit.InheritFacings takes the destroyed unit's facing"
        );
        assert_eq!(
            turret_of(&sim, unit),
            (turret_raw >> 8) << 8,
            "CreateUnit.InheritTurretFacings truncates the 16-bit raw facing through DirType::GetDir"
        );
    }
}

#[test]
fn phobos_create_unit_consider_pathfinding_moves_off_a_blocked_cell() {
    let (mut sim, rules, houses) = create_sim_with_art(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=E1\nCreateUnit.Owner=Invoker\nCreateUnit.Facing=64\n\
         CreateUnit.RandomFacing=no\nCreateUnit.ConsiderPathfinding=yes\n\
         CreateUnit.Mission=Guard\n",
    );
    {
        let terrain = sim.map.resolved_terrain.as_mut().expect("terrain");
        let cell = terrain.cell_mut_for_test(8, 8).expect("cell (8,8)");
        cell.speed_costs.foot = Some(crate::util::native_x87::NativeF32Bits::from_bits(
            0.0f32.to_bits(),
        ));
    }
    let invoker_type = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .expect("E1 rules")
        .clone();
    let invoker = sim
        .construct_resolved_object_limbo_at_height(
            &invoker_type,
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("invoker entity");
    let anim = request_create_unit(&mut sim, &rules, houses[1], invoker);
    let before_entities = sim.entities().keys_sorted();
    complete_create_anim(&mut sim, &rules, anim);
    let created = sim
        .entities()
        .keys_sorted()
        .into_iter()
        .filter(|id| !before_entities.contains(id))
        .collect::<Vec<_>>();
    assert_eq!(created.len(), 1);
    let entity = sim.substrate.entities.get(created[0]).unwrap();
    assert_ne!(
        (entity.position.rx(), entity.position.ry()),
        (8, 8),
        "ConsiderPathfinding relocates away from the blocked cell"
    );
}

#[test]
fn phobos_create_unit_is_inert_when_phobos_is_off() {
    let (mut sim, mut rules, houses) = create_sim();
    let e1 = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .expect("E1 rules")
        .clone();
    let invoker = sim
        .construct_resolved_object_limbo_at_height(
            &e1,
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("invoker entity");
    let anim = request_create_unit(&mut sim, &rules, houses[1], invoker);
    let before_entities = sim.entities().keys_sorted();
    let before_anims = sim.anims().map(|(&id, _)| id).collect::<Vec<_>>();
    rules.set_phobos_for_test(false);
    complete_create_anim(&mut sim, &rules, anim);
    assert_eq!(
        sim.entities().keys_sorted(),
        before_entities,
        "CreateUnit must not spawn with Phobos off"
    );
    assert!(
        !sim.anims().any(|(&id, _)| !before_anims.contains(&id)),
        "CreateUnit.SpawnAnim must not run with Phobos off"
    );
}

#[test]
fn phobos_create_unit_require_owner_with_absent_owner_spawns_nothing() {
    let rules = create_rules(
        "[SPAWN_REQ]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=E1\nCreateUnit.Owner=Victim\nCreateUnit.RequireOwner=yes\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let before = sim.entities().keys_sorted();
    let before_anims = sim.anims().map(|(&id, _)| id).collect::<Vec<_>>();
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
        &rules,
        "SPAWN_REQ",
        AnimWorldCoord {
            x: 8 * 256 + 128,
            y: 8 * 256 + 128,
            z: 0,
        },
        0,
        0x600,
        0,
        NamedAnimOwner::Direct(None),
    ));
    let anim = sim
        .anims()
        .find(|(id, _)| !before_anims.contains(id))
        .map(|(&id, _)| id)
        .expect("spawned SPAWN_REQ anim");
    complete_create_anim(&mut sim, &rules, anim);
    assert_eq!(sim.entities().keys_sorted(), before);
}

fn spawn_anim(
    sim: &mut Simulation,
    rules: &RuleSet,
    name: &str,
    owner: Option<InternedId>,
) -> AnimId {
    let before = sim.anims().map(|(&id, _)| id).collect::<Vec<_>>();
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
        NamedAnimOwner::Direct(owner),
    ));
    sim.anims()
        .find(|(id, _)| !before.contains(id))
        .map(|(&id, _)| id)
        .expect("spawned anim")
}

#[test]
fn phobos_attached_system_follows_and_is_deleted_with_the_anim() {
    let rules = create_rules(
        "[SPAWN_ATTACH]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         AttachedSystem=ATTACHEDSMOKE\n\
         [SPAWN_BOUNCE]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         Bouncer=yes\nMinZVel=10\nAttachedSystem=ATTACHEDSMOKE\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let owner = sim.interner.intern("Americans");
    let anim = spawn_anim(&mut sim, &rules, "SPAWN_ATTACH", Some(owner));
    let systems = sim
        .particle_systems()
        .iter()
        .filter(|(_, system)| system.owner_anim() == Some(anim))
        .map(|(&id, system)| (id, system.coords()))
        .collect::<Vec<_>>();
    assert_eq!(systems.len(), 1, "AttachedSystem is created at spawn");
    let (system_id, coords) = systems[0];
    let expected = sim
        .anims()
        .find(|(id, _)| **id == anim)
        .unwrap()
        .1
        .world_coord;
    assert_eq!(coords, glam::IVec3::new(expected.x, expected.y, expected.z));

    let expiring = spawn_anim(&mut sim, &rules, "SPAWN_ATTACH", Some(owner));
    let expiring_system = sim
        .particle_systems()
        .iter()
        .find(|(_, system)| system.owner_anim() == Some(expiring))
        .map(|(&id, _)| id)
        .expect("second attached system");
    {
        let system = sim
            .substrate
            .particle_systems
            .get_mut(expiring_system)
            .expect("second attached system remains live");
        system.set_done_spawning_for_test(true);
        system.particles_mut_for_test().clear();
    }
    sim.retire_particle_system(
        expiring_system,
        crate::sim::world::UninitContext::new(&rules),
    );
    assert!(
        sim.substrate
            .anims
            .get(expiring)
            .unwrap()
            .attached_system
            .is_none(),
        "natural particle-system expiry clears the animation's attached pointer"
    );

    complete_create_anim(&mut sim, &rules, anim);
    sim.apply_call_follow_ups(&rules, &mut crate::sim::world::FrameEffects::default());
    assert!(
        sim.particle_systems().get(system_id).is_none(),
        "attached system is torn down with its animation"
    );

    // Phobos defers creation for `Bouncer=` anims until BounceAI runs.
    let bouncer = spawn_anim(&mut sim, &rules, "SPAWN_BOUNCE", Some(owner));
    assert!(
        sim.particle_systems()
            .iter()
            .all(|(_, system)| system.owner_anim() != Some(bouncer)),
        "Bouncer anims do not create their attached system in the constructor"
    );
    let overlays = rules.overlay_registry().clone();
    sim.session.set_binary_frame_for_test(0);
    sim.visit_anim(
        bouncer,
        &rules,
        Some(&overlays),
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        sim.particle_systems()
            .iter()
            .filter(|(_, system)| system.owner_anim() == Some(bouncer))
            .count(),
        1,
        "BounceAI creates the deferred attached system"
    );
}

#[test]
fn phobos_attached_non_smoke_system_follows_moving_anim() {
    let rules = create_rules(
        "[SPAWN_ATTACH_FIRE]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         AttachedSystem=ATTACHEDFIRE\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let owner = sim.interner.intern("Americans");
    let anim = spawn_anim(&mut sim, &rules, "SPAWN_ATTACH_FIRE", Some(owner));
    let (system_id, initial) = sim
        .particle_systems()
        .iter()
        .find(|(_, system)| system.owner_anim() == Some(anim))
        .map(|(&id, system)| (id, system.coords()))
        .expect("AttachedSystem fire system is created at spawn");
    let moved = AnimWorldCoord {
        x: 12 * 256 + 128,
        y: 8 * 256 + 128,
        z: 0,
    };
    sim.substrate.anims.get_mut(anim).unwrap().world_coord = moved;
    assert_ne!(initial, glam::IVec3::new(moved.x, moved.y, moved.z));
    assert!(crate::sim::particles::system_ai::tick_particle_system(
        &mut sim,
        &rules,
        system_id,
        crate::sim::world::UninitContext::new(&rules),
    ));
    assert_eq!(
        sim.particle_systems()
            .get(system_id)
            .expect("attached fire system remains live with its spawned particle")
            .coords(),
        glam::IVec3::new(moved.x, moved.y, moved.z),
        "non-Smoke AttachedSystem follows its owning animation"
    );
}

#[test]
fn phobos_anim_visible_to_honours_owner_invoker_and_cloak_restrictions() {
    let rules = create_rules(
        "[SPAWN_VISIBLE_OWNER]\nStart=0\nRate=900\nEnd=100\nLoopCount=1\n\
         VisibleTo=owner\n\
         [SPAWN_VISIBLE_INVOKER]\nStart=0\nRate=900\nEnd=100\nLoopCount=1\n\
         VisibleTo=owner\nVisibleTo.ConsiderInvokerAsOwner=yes\n\
         [SPAWN_VISIBLE_CLOAK]\nStart=0\nRate=900\nEnd=100\nLoopCount=1\n\
         RestrictVisibilityIfCloaked=yes\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    let visible = |sim: &Simulation, anim: AnimId, viewer: InternedId, observer, attached| {
        let object = sim.anims().find(|(id, _)| **id == anim).unwrap().1;
        anim_phobos_visible_to(
            object,
            Some(viewer),
            observer,
            &rules,
            &sim.substrate.entities,
            &sim.houses,
            &sim.house_alliances,
            &sim.interner,
            &sim.fog,
            attached,
        )
    };

    let owner_only = spawn_anim(&mut sim, &rules, "SPAWN_VISIBLE_OWNER", Some(americans));
    assert!(visible(&sim, owner_only, americans, false, None));
    assert!(!visible(&sim, owner_only, russians, false, None));
    assert!(visible(&sim, owner_only, russians, true, None));

    let e1 = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .unwrap()
        .clone();
    let russian_unit = sim
        .construct_resolved_object_limbo_at_height(
            &e1,
            "Russians",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("Russian invoker");
    let invoker_owned = spawn_anim(&mut sim, &rules, "SPAWN_VISIBLE_INVOKER", Some(americans));
    sim.substrate
        .set_anim_invoker(invoker_owned, Some(russian_unit), Some(russians));
    assert!(
        visible(&sim, invoker_owned, russians, false, None),
        "ConsiderInvokerAsOwner uses the invoker's house"
    );
    assert!(!visible(&sim, invoker_owned, americans, false, None));

    let htk = rules
        .object_in_category(ObjectCategory::Vehicle, "HTK")
        .unwrap()
        .clone();
    let cloaked = sim
        .construct_resolved_object_limbo_at_height(
            &htk,
            "Americans",
            12,
            12,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("cloaked unit");
    let mut cloak = CloakRuntime::new(0);
    cloak.establish_unlimbo_fully_cloaked();
    sim.substrate.entities.install_cloak_record(cloaked, cloak);
    let cloak_anim = spawn_anim(&mut sim, &rules, "SPAWN_VISIBLE_CLOAK", Some(americans));
    assert!(
        !visible(&sim, cloak_anim, russians, false, Some(cloaked)),
        "an enemy viewer does not see an attached anim on a cloaked unit"
    );
    assert!(visible(&sim, cloak_anim, americans, false, Some(cloaked)));
    assert!(visible(&sim, cloak_anim, russians, true, Some(cloaked)));

    // `CanTargetHouse(All, ...)` answers true before inspecting a House, so
    // the default VisibleTo stays visible without an owner or attached Techno
    // even though RestrictVisibilityIfCloaked is set.
    let unowned_all = spawn_anim(&mut sim, &rules, "SPAWN_VISIBLE_CLOAK", None);
    assert!(
        visible(&sim, unowned_all, russians, false, None),
        "VisibleTo=all does not require an owner house"
    );

    // A Techno trailer animation without an OwnerObject reads its Invoker as
    // the Techno for RestrictVisibilityIfCloaked (Phobos hook 0x423061).
    let trailer = spawn_anim(&mut sim, &rules, "SPAWN_VISIBLE_CLOAK", None);
    sim.substrate
        .set_anim_invoker(trailer, Some(cloaked), Some(americans));
    assert!(sim.substrate.anims.mark_techno_trailer_anim(trailer));
    assert!(
        !visible(&sim, trailer, russians, false, None),
        "an enemy does not see the invoker-cloaked trailer"
    );
    assert!(
        visible(&sim, trailer, americans, false, None),
        "the invoker's house sees its own cloaked trailer"
    );
    assert!(visible(&sim, trailer, russians, true, None));
}

#[test]
fn phobos_cloak_visibility_sensor_uses_building_foundation_center_cell() {
    let rules = create_rules_with_building(
        "[SPAWN_VISIBLE_CLOAK]\nStart=0\nRate=900\nEnd=100\nLoopCount=1\n\
         RestrictVisibilityIfCloaked=yes\n",
        "0=BIGBLDG",
        "[BIGBLDG]\nStrength=1000\nArmor=concrete\nCost=500\nSight=8\n",
        "[BIGBLDG]\nFoundation=3x3\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    sim.fog = crate::sim::vision::FogState::new(48, 48);
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    let building_type = rules
        .object_in_category(ObjectCategory::Building, "BIGBLDG")
        .expect("BIGBLDG rules")
        .clone();
    let building = sim
        .construct_resolved_object_limbo_at_height(
            &building_type,
            "Americans",
            8,
            8,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("3x3 building");
    assert_eq!(
        sim.place_building_with_cleared_foundation(
            building,
            crate::sim::components::DriveCoord::cell(8, 8, 0),
            0,
            &rules,
            Some(rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        ),
        Some(building),
        "3x3 building is placed at its anchor cell"
    );
    let [cx, cy] = {
        let entity = sim.substrate.entities.get(building).unwrap();
        assert_eq!((entity.position.rx(), entity.position.ry()), (8, 8));
        crate::sim::movement::ground_pose::object_center_xy(entity)
    };
    let center_cell = (
        crate::util::lepton::lepton_to_cell(cx) as u16,
        crate::util::lepton::lepton_to_cell(cy) as u16,
    );
    assert_eq!(
        center_cell,
        (9, 9),
        "foundation center cell differs from the anchor cell"
    );
    let mut cloak = CloakRuntime::new(0);
    cloak.establish_unlimbo_fully_cloaked();
    sim.substrate.entities.install_cloak_record(building, cloak);
    let anim = spawn_anim(&mut sim, &rules, "SPAWN_VISIBLE_CLOAK", Some(americans));
    let visible = |sim: &Simulation| {
        let object = sim.anims().find(|(id, _)| **id == anim).unwrap().1;
        anim_phobos_visible_to(
            object,
            Some(russians),
            false,
            &rules,
            &sim.substrate.entities,
            &sim.houses,
            &sim.house_alliances,
            &sim.interner,
            &sim.fog,
            Some(building),
        )
    };
    assert!(!visible(&sim));
    sim.fog.increment_sensor_at(russians, 8, 8);
    assert!(
        !visible(&sim),
        "a sensor covering only the anchor cell does not reveal the building's anim"
    );
    sim.fog
        .increment_sensor_at(russians, center_cell.0, center_cell.1);
    assert!(
        visible(&sim),
        "a sensor covering the foundation center cell reveals the building's anim"
    );
}

#[test]
fn phobos_detach_on_cloak_keeps_only_exempt_attached_anims() {
    let rules = create_rules(
        "[ATTACH_KEEP]\nStart=0\nRate=900\nEnd=100\nLoopCount=1\nDetachOnCloak=no\n\
         [ATTACH_DROP]\nStart=0\nRate=900\nEnd=100\nLoopCount=1\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let americans = sim.interner.intern("Americans");
    let e1 = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .unwrap()
        .clone();
    let unit = sim
        .construct_resolved_object_limbo_at_height(
            &e1,
            "Americans",
            8,
            8,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("unit");
    let keep = spawn_anim(&mut sim, &rules, "ATTACH_KEEP", Some(americans));
    let drop = spawn_anim(&mut sim, &rules, "ATTACH_DROP", Some(americans));
    for anim in [keep, drop] {
        assert!(set_anim_owner_object(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            anim,
            Some(unit),
            &rules,
        ));
    }
    crate::sim::world::techno_ai_cloak::detach_all_for_cloak_for_test(
        &mut sim,
        unit,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.apply_call_follow_ups(&rules, &mut crate::sim::world::FrameEffects::default());
    let keep_anim = sim.anims().find(|(id, _)| **id == keep).map(|(_, a)| a);
    assert!(
        keep_anim.is_some_and(|anim| anim.owner_entity == Some(unit)),
        "DetachOnCloak=no keeps the anim attached through Detach_All"
    );
    let drop_attached = sim
        .anims()
        .find(|(id, _)| **id == drop)
        .is_some_and(|(_, anim)| anim.owner_entity == Some(unit));
    assert!(
        !drop_attached,
        "default DetachOnCloak=yes detaches on cloak"
    );
}

#[test]
fn phobos_create_unit_unknown_type_drops_owner_and_remap_overrides() {
    let rules = create_rules(
        "[UNKNOWN_CREATE]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=DOES_NOT_EXIST\nCreateUnit.Owner=Invoker\n\
         CreateUnit.RemapAnim=yes\nCreateUnit.Facing=64\n\
         CreateUnit.InheritFacings=yes\nCreateUnit.InheritTurretFacings=yes\n",
    );
    let config = rules
        .art()
        .anim_runtime_config("UNKNOWN_CREATE")
        .expect("UNKNOWN_CREATE runtime config");
    assert!(
        config.phobos_create_unit_type.is_none(),
        "unknown CreateUnit= leaves no resolved type"
    );
    assert!(
        config.phobos_create_unit.is_none(),
        "an unresolved CreateUnitType must not apply its owner selector or remap"
    );
    assert_eq!(
        config.phobos_create_unit_facing, 0,
        "CreateUnit.* scalars are not read without a resolved CreateUnit="
    );
    assert!(
        !config.phobos_create_unit_inherit_facings
            && !config.phobos_create_unit_inherit_turret_facings,
        "an unresolved CreateUnitType also clears its inherited-facing flags"
    );
}

fn spawn_single_created_unit(art: &str, z: i32) -> (Simulation, RuleSet, u64) {
    spawn_single_created_unit_at(art, z, 8, 8)
}

fn spawn_single_created_unit_at(art: &str, z: i32, rx: i32, ry: i32) -> (Simulation, RuleSet, u64) {
    let (mut sim, rules, houses) = create_sim_with_art(art);
    let invoker_type = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .expect("E1 rules")
        .clone();
    let invoker = sim
        .construct_resolved_object_limbo_at_height(
            &invoker_type,
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("invoker entity");
    let anim = request_create_unit_at(&mut sim, &rules, houses[1], invoker, rx, ry, z);
    let before_entities = sim.entities().keys_sorted();
    complete_create_anim(&mut sim, &rules, anim);
    let created = sim
        .entities()
        .keys_sorted()
        .into_iter()
        .filter(|id| !before_entities.contains(id))
        .collect::<Vec<_>>();
    assert_eq!(created.len(), 1, "CreateUnit spawns exactly one techno");
    (sim, rules, created[0])
}

#[test]
fn phobos_create_unit_fly_locomotor_sets_location_and_moves_to_cell() {
    let (sim, _rules, unit) = spawn_single_created_unit(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=FLYER\nCreateUnit.Owner=Invoker\nCreateUnit.Facing=64\n\
         CreateUnit.RandomFacing=no\nCreateUnit.Mission=Guard\n",
        500,
    );
    let entity = sim.substrate.entities.get(unit).unwrap();
    assert_eq!(sim.interner.resolve(entity.type_ref()), "FLYER");
    let fly = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.fly_runtime())
        .expect("FLYER uses the Fly locomotor");
    let destination = fly.destination();
    assert_eq!(
        (destination.x, destination.y),
        (8 * 256 + 128, 8 * 256 + 128),
        "CreateUnit Fly branch calls foot_set_location and Move_To(cell centre)"
    );
    assert_eq!(
        sim.substrate.entities.last_map_coords(unit),
        None,
        "Fly loco does not write Jumpjet LastMapCoords"
    );
}

#[test]
fn phobos_create_unit_jumpjet_writes_last_map_coords() {
    let (sim, _rules, unit) = spawn_single_created_unit(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=ZEP\nCreateUnit.Owner=Invoker\nCreateUnit.Facing=192\n\
         CreateUnit.RandomFacing=no\nCreateUnit.Mission=Guard\n",
        0,
    );
    assert_eq!(
        sim.substrate.entities.last_map_coords(unit),
        Some((8, 8)),
        "Phobos CreateUnit Jumpjet branch stores CellClass::Coord2Cell(location)"
    );
    let entity = sim.substrate.entities.get(unit).unwrap();
    let runtime = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.jumpjet_runtime())
        .expect("ZEP jumpjet runtime");
    assert!(runtime.straight_ascend());
}

#[test]
fn phobos_create_unit_spawn_parachuted_in_air_drops_non_aircraft() {
    let (sim, _rules, unit) = spawn_single_created_unit(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=E1\nCreateUnit.Owner=Invoker\nCreateUnit.RandomFacing=no\n\
         CreateUnit.SpawnParachutedInAir=yes\nCreateUnit.Mission=Guard\n",
        500,
    );
    let entity = sim.substrate.entities.get(unit).unwrap();
    assert!(
        entity.is_falling_down(),
        "SpawnParachutedInAir places an airborne non-aircraft through SpawnParachuted"
    );
}

#[test]
fn phobos_create_unit_spawn_height_and_always_on_ground_override_z() {
    let (sim, _rules, raised) = spawn_single_created_unit(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=E1\nCreateUnit.Owner=Invoker\nCreateUnit.RandomFacing=no\n\
         CreateUnit.SpawnHeight=100\nCreateUnit.Mission=Guard\n",
        600,
    );
    let raised_z = crate::sim::movement::ground_pose::position_world_coord(
        &sim.substrate.entities.get(raised).unwrap().position,
    )
    .z;
    assert_eq!(raised_z, 100, "SpawnHeight replaces the animation's Z");
    assert!(
        !sim.substrate
            .entities
            .get(raised)
            .unwrap()
            .is_falling_down(),
        "SpawnHeight=100 is below the air threshold"
    );

    let (sim, _rules, grounded) = spawn_single_created_unit(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=E1\nCreateUnit.Owner=Invoker\nCreateUnit.RandomFacing=no\n\
         CreateUnit.SpawnHeight=100\nCreateUnit.AlwaysSpawnOnGround=yes\n\
         CreateUnit.Mission=Guard\n",
        600,
    );
    let grounded_z = crate::sim::movement::ground_pose::position_world_coord(
        &sim.substrate.entities.get(grounded).unwrap().position,
    )
    .z;
    assert_eq!(
        grounded_z, 0,
        "AlwaysSpawnOnGround overrides SpawnHeight and clamps to the cell floor"
    );
    assert!(
        !sim.substrate
            .entities
            .get(grounded)
            .unwrap()
            .is_falling_down(),
        "grounded spawn does not fall"
    );
}

#[test]
fn phobos_create_unit_ai_mission_applies_only_to_computer_houses() {
    let art = "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=E1\nCreateUnit.Owner=Invoker\nCreateUnit.RandomFacing=no\n\
         CreateUnit.Mission=Guard\nCreateUnit.AIMission=Move\n";
    let spawn = |owner_index: usize| {
        let (mut sim, rules, houses) = create_sim_with_art(art);
        let e1 = rules
            .object_in_category(ObjectCategory::Infantry, "E1")
            .expect("E1 rules")
            .clone();
        let invoker = sim
            .construct_resolved_object_limbo_at_height(
                &e1,
                "Americans",
                10,
                10,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("invoker entity");
        let anim = request_create_unit(&mut sim, &rules, houses[owner_index], invoker);
        let before = sim.entities().keys_sorted();
        complete_create_anim(&mut sim, &rules, anim);
        let unit = sim
            .entities()
            .keys_sorted()
            .into_iter()
            .find(|id| !before.contains(id))
            .expect("created unit");
        let mission = sim.substrate.entities.mission(unit).expect("mission");
        (mission.queued(), mission.effective())
    };
    let move_id = MissionId::from_known(MissionType::Move);
    let guard_id = MissionId::from_known(MissionType::Guard);

    let (queued, effective) = spawn(1);
    assert!(
        queued == move_id || effective == move_id,
        "CreateUnit.AIMission overrides CreateUnit.Mission for a computer house: queued={queued:?} effective={effective:?}"
    );

    let (queued, effective) = spawn(0);
    assert!(
        queued != move_id && effective != move_id,
        "CreateUnit.AIMission must not override a human house's mission: queued={queued:?} effective={effective:?}"
    );
    assert!(queued == guard_id || effective == guard_id);
}

#[test]
fn phobos_create_unit_in_limbo_skips_movement_and_mission() {
    let (mut sim, rules, houses) = create_sim_with_art(
        "[SPAWN_UNIT]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
         CreateUnit=E1\nCreateUnit.Owner=Invoker\nCreateUnit.RandomFacing=no\n\
         CreateUnit.Mission=Move\n",
    );
    let e1 = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .expect("E1 rules")
        .clone();
    let invoker = sim
        .construct_resolved_object_limbo_at_height(
            &e1,
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("invoker entity");
    let anim = request_create_unit(&mut sim, &rules, houses[1], invoker);
    let before = sim.entities().keys_sorted();
    super::super::create_unit::force_create_unit_in_limbo_for_test(|| {
        complete_create_anim(&mut sim, &rules, anim);
    });
    let unit = sim
        .entities()
        .keys_sorted()
        .into_iter()
        .find(|id| !before.contains(id))
        .expect("created unit");
    assert!(sim.substrate.entities.in_limbo(unit));
    let move_id = MissionId::from_known(MissionType::Move);
    let mission = sim.substrate.entities.mission(unit).unwrap();
    assert!(
        mission.queued() != move_id && mission.effective() != move_id,
        "the native !pTechno->InLimbo guard skips CreateUnit's mission queue"
    );
}
