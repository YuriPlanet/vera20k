//! Tests of what `RuleSet::simulation_config_hash` and
//! `RuleSet::file_inputs_hash` cover.

use super::*;

#[test]
fn allow_deploy_controlled_mcv_enters_the_match_digest_only_with_phobos() {
    let base = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    let mut stock_keyed = base.clone();
    stock_keyed.general.allow_deploy_controlled_mcv = true;
    assert_eq!(
        base.simulation_config_hash(),
        stock_keyed.simulation_config_hash(),
        "the key changes nothing while Phobos is off"
    );

    let mut phobos = base.clone();
    phobos.set_phobos_for_test(true);
    let mut phobos_keyed = phobos.clone();
    phobos_keyed.general.allow_deploy_controlled_mcv = true;
    assert_ne!(
        phobos.simulation_config_hash(),
        phobos_keyed.simulation_config_hash(),
        "an enabled key admits different deploy orders in a match"
    );
}

#[test]
fn phobos_berzerk_nonprovocative_and_threat_delay_enter_the_match_digest() {
    let base = RuleSet::from_ini(&IniFile::from_str("[Warheads]\n0=WH\n[WH]\n")).unwrap();
    let mut stock = base.clone();
    stock.phobos_globals.allow_berzerk_on_allies = true;
    stock.mind_control.mind_control_threat_delay = 120;
    stock
        .warhead_mut("WH")
        .unwrap()
        .set_nonprovocative_for_test(true);
    stock
        .warhead_mut("WH")
        .unwrap()
        .set_mind_control_threat_delay_for_test(Some(30));
    assert_eq!(
        base.simulation_config_hash(),
        stock.simulation_config_hash(),
        "the Phobos keys change nothing while the master switch is off"
    );

    let mut phobos = base.clone();
    phobos.set_phobos_for_test(true);
    let base_hash = phobos.simulation_config_hash();
    let changed = |mutate: &dyn Fn(&mut RuleSet)| {
        let mut rules = phobos.clone();
        mutate(&mut rules);
        rules.simulation_config_hash() != base_hash
    };
    assert!(changed(&|rules| {
        rules.phobos_globals.allow_berzerk_on_allies = true;
    }));
    assert!(changed(&|rules| {
        rules.mind_control.mind_control_threat_delay = 120;
    }));
    assert!(changed(&|rules| {
        rules
            .warhead_mut("WH")
            .unwrap()
            .set_nonprovocative_for_test(true);
    }));
    assert!(changed(&|rules| {
        rules
            .warhead_mut("WH")
            .unwrap()
            .set_mind_control_threat_delay_for_test(Some(0));
    }));
}

#[test]
fn phobos_nonprovocative_digest_is_case_and_order_insensitive() {
    let make = |list: &str, sections: &str| {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Warheads]\n{list}\n{sections}"
        )))
        .unwrap();
        rules.set_phobos_for_test(true);
        // The raw INI spelling and section order stay in the source hash;
        // this test isolates the resolved Nonprovocative digest block.
        rules.source_ini_hash = 0;
        rules
    };
    let canonical = make("0=WH\n1=Other\n", "[WH]\nNonprovocative=yes\n[Other]\n");
    let mixed_case = make("0=wH\n1=oThEr\n", "[wH]\nNonprovocative=yes\n[oThEr]\n");
    let reordered = make("0=Other\n1=WH\n", "[WH]\nNonprovocative=yes\n[Other]\n");
    assert_eq!(
        canonical.simulation_config_hash(),
        mixed_case.simulation_config_hash(),
        "the nonprovocative digest hashes upper-case IDs, not section spelling"
    );
    assert_eq!(
        canonical.simulation_config_hash(),
        reordered.simulation_config_hash(),
        "the nonprovocative digest sorts entries by ID"
    );
}

#[test]
fn simulation_config_hash_covers_registered_slot_names_offsets_and_runtime() {
    let ini = IniFile::from_str("[BuildingTypes]\n0=B\n[B]\nImage=BODY\n[Animations]\n0=N\n1=D\n");
    let make = |slot: &str, runtime: &str| {
        let art_ini = IniFile::from_str(&format!(
            "[BODY]\nActiveAnim=N\n{slot}\n[N]\n{runtime}\n[D]\n"
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini).unwrap();
        let art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
        rules.install_art_data(art);
        rules
    };
    let original = make("", "Rate=900");
    for (slot, runtime) in [
        ("ActiveAnimDamaged=D", "Rate=900"),
        ("ActiveAnimX=1", "Rate=900"),
        ("ActiveAnimY=-1", "Rate=900"),
        ("ActiveAnimZAdjust=7", "Rate=900"),
        ("ActiveAnimYSort=2", "Rate=900"),
        ("", "Rate=450"),
        ("", "RandomRate=900,300"),
        ("", "Next=D"),
    ] {
        let changed = make(slot, runtime);
        assert_eq!(original.source_ini_hash(), changed.source_ini_hash());
        assert_ne!(
            original.simulation_config_hash(),
            changed.simulation_config_hash(),
            "{slot}, {runtime}"
        );
    }
    let mut changed = make("", "Rate=900");
    changed.anim_type_names.insert("ADDED".into());
    assert_ne!(
        original.simulation_config_hash(),
        changed.simulation_config_hash()
    );
}

#[test]
fn simulation_config_hash_covers_effective_building_body_art() {
    use crate::rules::art_data::ArtRegistry;
    let ini = IniFile::from_str("[BuildingTypes]\n0=BUILD\n[BUILD]\nImage=BODY\nGate=yes\n");
    let make = |art: &str| {
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(art)));
        rules
    };
    let defaults =
        "GateStages=9\nAnimIdle=0,1,0\nAnimActive=0,1,0\nAnimAux1=0,1,0\nAnimAux2=0,1,0\n";
    let original = make(&format!("[BODY]\n{defaults}"));
    let reordered = make(&format!("[UNUSED]\nGateStages=-1\n[BODY]\n{defaults}"));
    assert_eq!(
        original.simulation_config_hash(),
        reordered.simulation_config_hash(),
        "unused art and section insertion order do not alter resolved body inputs"
    );
    assert_eq!(
        make("[UNUSED]\nGateStages=99\n").simulation_config_hash(),
        original.simulation_config_hash(),
        "missing metadata and explicit constructor defaults are equivalent"
    );
    assert_eq!(
        make(&format!(
            "[BODY]\n{defaults}PowerUp1Anim=UNCONSUMED\nPowerUp1LocXX=123\n"
        ))
        .simulation_config_hash(),
        original.simulation_config_hash(),
        "flat PowerUp declarations cannot replace the retained Type inputs"
    );
    for changed in [
        "GateStages=-1\n",
        "AnimIdle=-1,1,0\n",
        "AnimActive=0,2147483647,0\n",
        "AnimAux1=0,1,-2\n",
        "AnimAux2=65536,1,0\n",
    ] {
        let changed = make(&format!("[BODY]\n{changed}"));
        assert_eq!(original.source_ini_hash(), changed.source_ini_hash());
        assert_ne!(
            original.simulation_config_hash(),
            changed.simulation_config_hash()
        );
    }
    let mut firestorm = make(&format!("[BODY]\n{defaults}"));
    firestorm.object_list[0].firestorm_wall = true;
    assert_ne!(
        original.simulation_config_hash(),
        firestorm.simulation_config_hash()
    );
}

#[test]
fn simulation_config_hash_changes_with_resolved_effect_frame_count() {
    let ini = IniFile::from_str("[General]\nWarpOut=WARPOUT\n");
    let mut first = RuleSet::from_ini(&ini).expect("first rules");
    let mut second = RuleSet::from_ini(&ini).expect("second rules");

    first.set_effect_frame_count_for_test("WARPOUT", 5, 5);
    second.set_effect_frame_count_for_test("WARPOUT", 6, 6);

    assert_eq!(first.source_ini_hash(), second.source_ini_hash());
    assert_ne!(
        first.simulation_config_hash(),
        second.simulation_config_hash()
    );
}

#[test]
fn simulation_config_hash_changes_with_terrain_spawner_frame_count() {
    let ini = IniFile::from_str(
        "[TerrainTypes]\n0=TIBTRE01\n\
             [TIBTRE01]\nSpawnsTiberium=yes\nIsAnimated=yes\n",
    );
    let mut first = RuleSet::from_ini(&ini).expect("first rules");
    let mut second = RuleSet::from_ini(&ini).expect("second rules");

    first.set_terrain_spawner_frame_count_for_test("TIBTRE01", 22);
    second.set_terrain_spawner_frame_count_for_test("TIBTRE01", 24);

    assert_eq!(first.source_ini_hash(), second.source_ini_hash());
    assert_ne!(
        first.simulation_config_hash(),
        second.simulation_config_hash()
    );
}

#[test]
fn simulation_config_hash_covers_retained_projectile_color() {
    let make = |color: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
                "[Colors]\nFirst=0,0,0\nSecond=1,2,3\n[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nColor={color}\n",
            )))
            .unwrap()
    };
    let first = make("First");
    let mut second = make("Second");
    assert_eq!(first.projectile("SHOT").unwrap().color_scheme(), 1);
    assert_eq!(second.projectile("SHOT").unwrap().color_scheme(), 3);
    // Isolate the effective retained field from the raw-text fingerprint.
    second.source_ini_hash = first.source_ini_hash;
    assert_ne!(
        first.simulation_config_hash(),
        second.simulation_config_hash()
    );
}

/// The ordered processor retains each reference and the weapon range
/// through missing keys and later passes, so equal current text can carry
/// different values. Each one is part of the identity.
#[test]
fn simulation_config_hash_covers_retained_references_and_range() {
    fn unit(rules: &mut RuleSet) -> &mut ObjectType {
        rules
            .object_list
            .iter_mut()
            .find(|object| object.id == "UNIT")
            .unwrap()
    }
    let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=YARD\n[YARD]\nStrength=100\n[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n\
             [GUN]\nRange=5\nProjectile=SHOT\nWarhead=WH\n[SHOT]\n[WH]\n\
             [SuperWeaponTypes]\n0=NUKE\n[NUKE]\nType=MultiMissile\n\
             [Particles]\n0=GAS\n[GAS]\n[VoxelAnims]\n0=PIECE\n[PIECE]\n",
        ))
        .unwrap();
    let base = rules.simulation_config_hash();
    let name = || Some("NAME".to_owned());
    let names = || vec!["NAME".to_owned()];
    let edits: Vec<(&str, fn(&mut RuleSet))> = vec![
        ("Image", |rules| unit(rules).image = "OTHER".into()),
        ("DeathWeapon", |rules| {
            unit(rules).death_weapon = Some("GUN".into());
        }),
        ("DeploysInto", |rules| {
            unit(rules).deploys_into = Some("GUN".into());
        }),
        ("OccupyWeapon", |rules| {
            unit(rules).occupy_weapon = Some("GUN".into());
        }),
        ("EliteOccupyWeapon", |rules| {
            unit(rules).elite_occupy_weapon = Some("GUN".into());
        }),
        ("Range", |rules| {
            rules.weapon_mut_for_test("GUN").unwrap().range_leptons = 1;
        }),
        ("ShrapnelWeapon", |rules| {
            rules.projectile_mut("SHOT").unwrap().shrapnel_weapon = Some("GUN".into());
        }),
        ("WeaponType", |rules| {
            rules.super_weapons.get_mut("NUKE").unwrap().weapon_type = Some("GUN".into());
        }),
    ];
    for (key, edit) in edits {
        let mut changed = rules.clone();
        edit(&mut changed);
        assert_ne!(changed.simulation_config_hash(), base, "{key}");
    }

    // The references the ordered processor alone reads since part 3.
    type Edit = Box<dyn Fn(&mut RuleSet)>;
    let unit_edit = |set: fn(&mut ObjectType)| -> Edit { Box::new(move |rules| set(unit(rules))) };
    let edits: Vec<(&str, Edit)> = vec![
        (
            "UndeploysInto",
            unit_edit(|unit| unit.undeploys_into = Some("NAME".into())),
        ),
        (
            "PowersUnit",
            unit_edit(|unit| unit.powers_unit = Some("NAME".into())),
        ),
        (
            "FreeUnit",
            unit_edit(|unit| unit.free_unit = Some("NAME".into())),
        ),
        (
            "ToOverlay",
            unit_edit(|unit| unit.to_overlay = Some("NAME".into())),
        ),
        ("Dock", unit_edit(|unit| unit.dock = vec!["NAME".into()])),
        (
            "UnloadingClass",
            unit_edit(|unit| unit.unloading_class = Some("NAME".into())),
        ),
        (
            "DeployingAnim",
            unit_edit(|unit| unit.deploying_anim = Some("NAME".into())),
        ),
        ("DeployDir", unit_edit(|unit| unit.deploy_dir = Some(1))),
        (
            "DeployingAnims",
            unit_edit(|unit| unit.deploying_anims = vec!["NAME".into()]),
        ),
        (
            "DeployingAnim.KeepUnitVisible",
            unit_edit(|unit| unit.deploying_anim_keep_unit_visible = true),
        ),
        (
            "DeployingAnim.ReverseForUndeploy",
            unit_edit(|unit| unit.deploying_anim_reverse_for_undeploy = false),
        ),
        (
            "DeployingAnim.UseUnitDrawer",
            unit_edit(|unit| unit.deploying_anim_use_unit_drawer = false),
        ),
        (
            "DeployingAnim.AllowAnyDirection",
            unit_edit(|unit| unit.deploying_anim_allow_any_direction = true),
        ),
        (
            "IsSimpleDeployer.ConsiderPathfinding",
            unit_edit(|unit| unit.is_simple_deployer_consider_pathfinding = true),
        ),
        (
            "IsSimpleDeployer.DisallowedLandTypes",
            unit_edit(|unit| unit.is_simple_deployer_disallowed_land_types = Some(1)),
        ),
        (
            "Enslaves",
            unit_edit(|unit| unit.enslaves = Some("NAME".into())),
        ),
        (
            "Spawns",
            unit_edit(|unit| unit.spawns = Some("NAME".into())),
        ),
        (
            "Explosion",
            unit_edit(|unit| unit.explosion_anims = vec!["NAME".into()]),
        ),
        (
            "DestroyAnim",
            unit_edit(|unit| unit.destroy_anims = vec!["NAME".into()]),
        ),
        (
            "DestroyAnim.Random",
            unit_edit(|unit| unit.phobos_destroy_anim_random = Some(false)),
        ),
        (
            "DeadBodies",
            unit_edit(|unit| unit.dead_bodies = vec!["NAME".into()]),
        ),
        (
            "NaturalParticleSystem",
            unit_edit(|unit| unit.natural_particle_system = Some("NAME".into())),
        ),
        (
            "RefinerySmokeParticleSystem",
            unit_edit(|unit| unit.refinery_smoke_particle_system = Some("NAME".into())),
        ),
        (
            "DamageParticleSystems",
            unit_edit(|unit| unit.damage_particle_systems = vec!["NAME".into()]),
        ),
        (
            "DestroyParticleSystems",
            unit_edit(|unit| unit.destroy_particle_systems = vec!["NAME".into()]),
        ),
        (
            "DebrisTypes",
            unit_edit(|unit| unit.debris_types = vec!["NAME".into()]),
        ),
        (
            "DebrisAnims",
            unit_edit(|unit| unit.debris_anims = vec!["NAME".into()]),
        ),
        (
            "AuxBuilding",
            Box::new(move |rules| {
                rules.super_weapons.get_mut("NUKE").unwrap().aux_building = name()
            }),
        ),
        (
            "Anim",
            Box::new(move |rules| rules.weapon_mut_for_test("GUN").unwrap().anim = names()),
        ),
        (
            "OccupantAnim",
            Box::new(move |rules| rules.weapon_mut_for_test("GUN").unwrap().occupant_anim = name()),
        ),
        (
            "OpenToppedAnim",
            Box::new(move |rules| {
                rules.weapon_mut_for_test("GUN").unwrap().open_topped_anim = name()
            }),
        ),
        (
            "AttachedParticleSystem",
            Box::new(move |rules| {
                rules
                    .weapon_mut_for_test("GUN")
                    .unwrap()
                    .attached_particle_system = name();
            }),
        ),
        (
            "Warhead DebrisTypes",
            Box::new(move |rules| rules.warhead_mut("WH").unwrap().debris_types = names()),
        ),
        (
            "Particle Warhead",
            Box::new(move |rules| rules.particle_types[0].warhead = name()),
        ),
        (
            "VoxelAnim Spawns",
            Box::new(move |rules| rules.voxel_anim_types[0].spawns = name()),
        ),
        (
            "VoxelAnim BounceAnim",
            Box::new(move |rules| rules.voxel_anim_types[0].bounce_anim = name()),
        ),
        (
            "VoxelAnim ExpireAnim",
            Box::new(move |rules| rules.voxel_anim_types[0].expire_anim = name()),
        ),
        (
            "VoxelAnim TrailerAnim",
            Box::new(move |rules| rules.voxel_anim_types[0].trailer_anim = name()),
        ),
        (
            "VoxelAnim Warhead",
            Box::new(move |rules| rules.voxel_anim_types[0].warhead = name()),
        ),
        (
            "VoxelAnim AttachedSystem",
            Box::new(move |rules| rules.voxel_anim_types[0].attached_system = name()),
        ),
        (
            "AnimType references",
            Box::new(|rules| {
                rules.anim_type_references.push((
                    "ANIM".into(),
                    crate::rules::native_processing::AnimTypeReferences::default(),
                ));
            }),
        ),
        (
            "C4Warhead",
            Box::new(|rules| rules.bridge_warheads.c4_name = "NAME".into()),
        ),
        (
            "CrushWarhead",
            Box::new(|rules| rules.bridge_warheads.crush_name = "NAME".into()),
        ),
        (
            "IonCannonWarhead",
            Box::new(|rules| rules.bridge_warheads.ion_cannon_name = "NAME".into()),
        ),
        (
            "IvanWarhead",
            Box::new(move |rules| rules.combat_damage.ivan_warhead = name()),
        ),
        (
            "DrainAnimationType",
            Box::new(move |rules| rules.combat_damage.drain_animation_type = name()),
        ),
        (
            "ControlledAnimationType",
            Box::new(move |rules| rules.mind_control.controlled_anim = name()),
        ),
        (
            "PermaControlledAnimationType",
            Box::new(move |rules| rules.mind_control.perma_controlled_anim = name()),
        ),
        (
            "RadSiteWarhead",
            Box::new(|rules| rules.radiation.site_warhead = "NAME".into()),
        ),
        (
            "MutateWarhead",
            Box::new(|rules| rules.general.mutate_warhead = "NAME".into()),
        ),
        (
            "MutateExplosionWarhead",
            Box::new(|rules| rules.general.mutate_explosion_warhead = "NAME".into()),
        ),
        (
            "EMPulseWarhead",
            Box::new(|rules| rules.general.empulse_warhead = Some("NAME".into())),
        ),
        (
            "OreTwinkle",
            Box::new(move |rules| rules.general.ore_twinkle = name()),
        ),
        (
            "DominatorWarhead",
            Box::new(|rules| rules.general.dominator_warhead = "NAME".into()),
        ),
        (
            "Engineer",
            Box::new(move |rules| rules.general.engineer_infantry = name()),
        ),
        (
            "DamageFireTypes",
            Box::new(|rules| {
                rules.general.damage_fire_types = vec![AnimRef {
                    name: "NAME".into(),
                }];
            }),
        ),
        (
            "DeadBodies",
            Box::new(move |rules| rules.general.dead_bodies = names()),
        ),
        (
            "BuildConst",
            Box::new(|rules| rules.set_build_const_types(&["YARD".into()])),
        ),
        (
            "ConcreteWalls",
            Box::new(move |rules| rules.concrete_wall_types = names()),
        ),
        (
            "NSGates",
            Box::new(move |rules| rules.ns_gate_types = names()),
        ),
        (
            "EWGates",
            Box::new(move |rules| rules.ew_gate_types = names()),
        ),
        (
            "CrateImg",
            Box::new(move |rules| rules.crate_rules.crate_img = name()),
        ),
        (
            "CrateMaximum",
            Box::new(|rules| rules.crate_rules.maximum = 7),
        ),
        (
            "V3RocketDamage",
            Box::new(|rules| rules.missile_spawn.v3.damage = 7),
        ),
    ];
    for (key, edit) in edits {
        let mut changed = rules.clone();
        edit(&mut changed);
        assert_ne!(changed.simulation_config_hash(), base, "{key}");
    }
    for (key, publish) in crate::rules::rules_type_references::DEFAULT_PARTICLE_SYSTEMS {
        let mut changed = rules.clone();
        publish(&mut changed, "NAME");
        assert_ne!(changed.simulation_config_hash(), base, "{key}");
    }
}

#[test]
fn simulation_config_hash_covers_radiation_globals_and_weapon_rad_level() {
    let ini = IniFile::from_str(
        "[WeaponTypes]\n0=GUN\n\
         [GUN]\nRadType=Custom\nRadLevel=10\n\
         [RadiationTypes]\n0=Custom\n\
         [Custom]\nRadLevelFactor=0.5\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let base = rules.simulation_config_hash();

    let edits: Vec<(&str, Box<dyn Fn(&mut RuleSet)>)> = vec![
        (
            "RadDurationMultiple",
            Box::new(|rules| rules.radiation.duration_multiple += 1),
        ),
        (
            "RadApplicationDelay",
            Box::new(|rules| rules.radiation.application_delay += 1),
        ),
        (
            "RadApplicationDelay.Building",
            Box::new(|rules| rules.radiation.application_delay_building += 1),
        ),
        (
            "RadBuildingDamageMaxCount",
            Box::new(|rules| rules.radiation.building_damage_max_count += 1),
        ),
        (
            "RadLevelMax",
            Box::new(|rules| rules.radiation.level_max += 1),
        ),
        (
            "RadLevelDelay",
            Box::new(|rules| rules.radiation.level_delay += 1),
        ),
        (
            "RadLightDelay",
            Box::new(|rules| rules.radiation.light_delay += 1),
        ),
        (
            "RadLevelFactor",
            Box::new(|rules| rules.radiation.level_factor += 0.1),
        ),
        (
            "RadLightFactor",
            Box::new(|rules| {
                rules.radiation.light_factor = crate::util::fixed_math::SimFixed::from_num(0.2_f32);
            }),
        ),
        (
            "RadTintFactor",
            Box::new(|rules| {
                rules.radiation.tint_factor = crate::util::fixed_math::SimFixed::from_num(0.2_f32);
            }),
        ),
        (
            "RadColor",
            Box::new(|rules| rules.radiation.color = (255, 0, 0)),
        ),
        (
            "RadSiteWarhead.Detonate",
            Box::new(|rules| rules.radiation.site_warhead_detonate = true),
        ),
        (
            "RadSiteWarhead.Detonate.Full",
            Box::new(|rules| rules.radiation.site_warhead_detonate_full = false),
        ),
        (
            "RadHasOwner",
            Box::new(|rules| rules.radiation.has_owner = true),
        ),
        (
            "RadHasInvoker",
            Box::new(|rules| rules.radiation.has_invoker = true),
        ),
        (
            "UseGlobalRadApplicationDelay",
            Box::new(|rules| rules.radiation.use_global_rad_application_delay = false),
        ),
    ];
    for (key, edit) in edits {
        let mut changed = rules.clone();
        edit(&mut changed);
        assert_ne!(changed.simulation_config_hash(), base, "{key}");
    }

    let changed_weapon = RuleSet::from_ini(&IniFile::from_str(
        "[WeaponTypes]\n0=GUN\n\
         [GUN]\nRadType=Custom\nRadLevel=11\n\
         [RadiationTypes]\n0=Custom\n\
         [Custom]\nRadLevelFactor=0.5\n",
    ))
    .unwrap();
    assert_ne!(
        changed_weapon.simulation_config_hash(),
        base,
        "weapon RadLevel="
    );
}

#[test]
fn simulation_config_hash_covers_effective_projectile_launch_art_and_load() {
    use crate::rules::art_data::ArtRegistry;
    use crate::sim::snapshot::{GameSnapshot, SnapshotError};
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nImage=SHOTART\n[BuildingTypes]\n0=BUILD\n[BUILD]\nImage=BUILDART\n",
    );
    let make = |art: &str| {
        let mut rules =
            RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(art)).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(art)));
        rules
    };
    let first = make("[SHOTART]\nVoxel=yes\nFlat=yes\n[BUILDART]\nHeight=4\n[UNUSED]\nHeight=9\n");
    let reordered = make(
        "[UNUSED]\nHeight=200\nVoxel=yes\nFlat=no\n[BUILDART]\nHeight=4\n[SHOTART]\nVoxel=yes\nFlat=yes\n",
    );
    let voxel_changed = make("[SHOTART]\nVoxel=no\nFlat=yes\n[BUILDART]\nHeight=4\n");
    let height_changed = make("[SHOTART]\nVoxel=yes\nFlat=yes\n[BUILDART]\nHeight=5\n");
    let flat_changed = make("[SHOTART]\nVoxel=yes\nFlat=no\n[BUILDART]\nHeight=4\n");
    assert!(first.projectile("SHOT").unwrap().voxel);
    assert!(first.projectile("SHOT").unwrap().flat);
    assert_eq!(
        first.building_launch_height(first.object("BUILD").unwrap()),
        4
    );
    assert_eq!(
        first.simulation_config_hash(),
        reordered.simulation_config_hash(),
        "canonical consumed inputs ignore ART section order and unused metadata"
    );
    for changed in [&voxel_changed, &height_changed, &flat_changed] {
        assert_eq!(first.source_ini_hash(), changed.source_ini_hash());
        assert_ne!(
            first.simulation_config_hash(),
            changed.simulation_config_hash()
        );
    }
    let absent = make("[UNUSED]\nHeight=999\n");
    let explicit_default = make("[SHOTART]\nVoxel=no\nFlat=no\n[BUILDART]\nHeight=2\n");
    assert_eq!(
        absent.simulation_config_hash(),
        explicit_default.simulation_config_hash(),
        "authored presence alone is not a consumed launch input"
    );
    let mut retained = make("[SHOTART]\nVoxel=yes\nFlat=yes\n[BUILDART]\nHeight=4\n");
    retained.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
        "[BUILDART]\nHeight=4\n",
    )));
    assert_eq!(
        first.simulation_config_hash(),
        retained.simulation_config_hash(),
        "hash the retained effective ProjectileType value after an absent Voxel key"
    );
    let sim = crate::sim::world::Simulation::new();
    let bytes =
        GameSnapshot::save_validated(&sim, 11, first.simulation_config_hash(), "launch ART", 0);
    assert!(
        GameSnapshot::load_validated(
            &bytes,
            11,
            reordered.simulation_config_hash(),
            sim.session().map_name()
        )
        .is_ok()
    );
    for changed in [&voxel_changed, &height_changed, &flat_changed] {
        assert!(matches!(
            GameSnapshot::load_validated(
                &bytes,
                11,
                changed.simulation_config_hash(),
                sim.session().map_name()
            ),
            Err(SnapshotError::RulesMismatch { .. })
        ));
    }
}

#[test]
fn simulation_config_hash_covers_phobos_warhead_animation_rules() {
    let make = |keys: &str, general: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\n{general}\n[Warheads]\n0=WH\n[WH]\nAnimList=A\n{keys}\n\
                 [Animations]\n0=A\n"
        )))
        .unwrap()
    };
    let base = make("", "Phobos=yes");
    let mut per_warhead = make("AnimList.CreateAll=yes\n", "Phobos=yes");
    let mut global = make("", "Phobos=yes\nConventional.IgnoreUnits=yes\n");
    per_warhead.source_ini_hash = base.source_ini_hash;
    global.source_ini_hash = base.source_ini_hash;
    assert_ne!(
        base.simulation_config_hash(),
        per_warhead.simulation_config_hash(),
        "a per-warhead animation key changes the simulation config"
    );
    assert_ne!(
        base.simulation_config_hash(),
        global.simulation_config_hash(),
        "a [General] animation default changes the simulation config"
    );

    let off_base = make("", "Phobos=no");
    let mut off_changed = make(
        "AnimList.CreateAll=yes\n",
        "Phobos=no\nConventional.IgnoreUnits=yes\n",
    );
    off_changed.source_ini_hash = off_base.source_ini_hash;
    assert_eq!(
        off_base.simulation_config_hash(),
        off_changed.simulation_config_hash(),
        "with Phobos=no warhead animation keys stay out of the stock digest"
    );

    let with_art = |general: &str, art: &str| {
        let ini = IniFile::from_str(&format!(
            "[General]\n{general}\n[Warheads]\n0=WH\n[WH]\nAnimList=A\n[Animations]\n0=A\n"
        ));
        let art_ini = IniFile::from_str(&format!("[A]\nRate=900\n{art}\n"));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        rules
    };
    assert_ne!(
        with_art("Phobos=yes", "").simulation_config_hash(),
        with_art("Phobos=yes", "MakeInfantryOwner=Invoker\n").simulation_config_hash(),
        "MakeInfantryOwner changes the Phobos digest"
    );
    assert_eq!(
        with_art("Phobos=no", "").simulation_config_hash(),
        with_art("Phobos=no", "MakeInfantryOwner=Invoker\nCreateUnit=E1\n")
            .simulation_config_hash(),
        "with Phobos=no Phobos anim owner keys stay out of the stock digest"
    );
    assert_eq!(
        with_art("Ares=yes\nPhobos=no", "").simulation_config_hash(),
        with_art("Ares=yes\nPhobos=no", "MakeInfantryOwner=Invoker\n").simulation_config_hash(),
        "an Ares default MakeInfantryOwner=Invoker does not perturb the non-Phobos digest"
    );
}

#[test]
fn simulation_config_hash_drops_unknown_and_duplicate_spelling_splash_names() {
    let make = |splash: Option<&str>| {
        let splash = splash.map_or(String::new(), |list| format!("SplashList={list}\n"));
        let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[CombatDamage]\nSplashList=B\n\
             [Warheads]\n0=WH\n[WH]\nAnimList=A\n{splash}\
             [Animations]\n0=A\n1=B\n"
        )))
        .unwrap();
        // The INI text differs in these cases; compare only the projected
        // simulation configuration.
        rules.source_ini_hash = 0;
        rules
    };
    let unknown = make(Some("UNKNOWN"));
    let another_unknown = make(Some("OTHER,UNKNOWN"));
    let mixed = make(Some("A,UNKNOWN"));
    let known = make(Some("A"));
    let lower = make(Some("a"));
    let uppercase = make(Some("A"));
    assert_eq!(
        unknown.simulation_config_hash(),
        another_unknown.simulation_config_hash(),
        "unknown SplashList names are dropped before the Phobos digest"
    );
    assert_eq!(
        mixed.simulation_config_hash(),
        known.simulation_config_hash(),
        "dropping an unknown name leaves the same effective list"
    );
    assert_eq!(
        lower.simulation_config_hash(),
        uppercase.simulation_config_hash(),
        "SplashList names canonicalize to the final animation registry"
    );
    assert_ne!(
        make(None).simulation_config_hash(),
        unknown.simulation_config_hash(),
        "a present SplashList that resolves empty still overrides the global fallback"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_make_infantry_owner() {
    let make = |owner: &str| {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n[Warheads]\n0=WH\n[WH]\nAnimList=A\nAnimList.CreateAll=yes\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nImage=MTNK\nStrength=100\nArmor=heavy\nSpeed=6\nCost=800\nSight=8\n\
             [Animations]\n0=A\n",
        );
        let art = IniFile::from_str(&format!("[A]\nMakeInfantry=0\nMakeInfantryOwner={owner}\n"));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    };
    let base = make("Victim");
    let mut changed = make("Invoker");
    assert!(
        changed.phobos(),
        "the test's Phobos key turns the switch on"
    );
    let config = changed
        .art()
        .anim_runtime_config("A")
        .expect("the test's animation has a runtime config");
    assert_eq!(config.make_infantry, 0);
    assert_eq!(
        config.phobos_make_infantry_owner,
        crate::rules::ares_warhead::HouseSelector::Invoker
    );
    changed.source_ini_hash = base.source_ini_hash;
    assert_ne!(
        base.simulation_config_hash(),
        changed.simulation_config_hash(),
        "a MakeInfantryOwner selector changes the simulation config"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_create_unit_owner() {
    let make = |keys: &str| {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n[Warheads]\n0=WH\n[WH]\nAnimList=A\nAnimList.CreateAll=yes\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nImage=MTNK\nStrength=100\nArmor=heavy\nSpeed=6\nCost=800\nSight=8\n\
             [Animations]\n0=A\n",
        );
        let art = IniFile::from_str(&format!("[A]\nCreateUnit=MTNK\n{keys}"));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    };
    let base = make("");
    let mut changed = make("CreateUnit.Owner=Invoker\n");
    changed.source_ini_hash = base.source_ini_hash;
    assert_ne!(
        base.simulation_config_hash(),
        changed.simulation_config_hash(),
        "a CreateUnit owner changes the simulation config"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_create_unit_inherit_facings() {
    let make = |keys: &str| {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n[Warheads]\n0=WH\n[WH]\nAnimList=A\nAnimList.CreateAll=yes\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nImage=MTNK\nStrength=100\nArmor=heavy\nSpeed=6\nCost=800\nSight=8\n\
             [Animations]\n0=A\n",
        );
        let art = IniFile::from_str(&format!("[A]\nCreateUnit=MTNK\n{keys}"));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    };
    let base = make("");
    for (label, keys) in [
        (
            "CreateUnit.InheritFacings",
            "CreateUnit.InheritFacings=yes\n",
        ),
        (
            "CreateUnit.InheritTurretFacings",
            "CreateUnit.InheritTurretFacings=yes\n",
        ),
    ] {
        let mut changed = make(keys);
        changed.source_ini_hash = base.source_ini_hash;
        assert_ne!(
            base.simulation_config_hash(),
            changed.simulation_config_hash(),
            "{label} changes the death-unit facts in the simulation config"
        );
        assert!(
            !changed.ares(),
            "{label} is a Phobos input and must not turn Ares on"
        );
    }
}

#[test]
fn simulation_config_hash_covers_phobos_infantry_auto_deploy() {
    let make = |general: &str, infantry: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n{general}[InfantryTypes]\n0=GI\n[GI]\nStrength=100\n{infantry}"
        )))
        .unwrap()
    };
    let base = make("", "");
    let mut global = make("InfantryAutoDeploy=yes\n", "");
    global.source_ini_hash = base.source_ini_hash;
    assert_ne!(
        base.simulation_config_hash(),
        global.simulation_config_hash(),
        "the global key changes the simulation config"
    );

    let mut type_off = make("InfantryAutoDeploy=yes\n", "InfantryAutoDeploy=no\n");
    type_off.source_ini_hash = base.source_ini_hash;
    assert_ne!(
        global.simulation_config_hash(),
        type_off.simulation_config_hash(),
        "a per-type override changes the resolved setting"
    );

    let stock = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=GI\n[GI]\nStrength=100\n",
    ))
    .unwrap();
    let mut stock_changed = stock.clone();
    stock_changed.general.infantry_auto_deploy = true;
    stock_changed.source_ini_hash = stock.source_ini_hash;
    assert_eq!(
        stock.simulation_config_hash(),
        stock_changed.simulation_config_hash(),
        "without Phobos the key is inert"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_curtain_settings() {
    let make = |combat: &str, audio: &str, infantry: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[CombatDamage]\n{combat}[AudioVisual]\n{audio}\
             [InfantryTypes]\n0=GI\n[GI]\nStrength=100\n{infantry}"
        )))
        .unwrap()
    };
    let base = make("", "", "");
    let mut effect = make("IronCurtain.EffectOnOrganics=ignore\n", "", "");
    effect.source_ini_hash = base.source_ini_hash;
    assert!(effect.phobos(), "the key turns Phobos on");
    assert_eq!(
        effect
            .invulnerability_globals
            .iron_curtain
            .effect_on_organics,
        crate::rules::invulnerability_rules::IronCurtainEffect::Ignore,
        "the global key is parsed"
    );
    assert_ne!(
        base.simulation_config_hash(),
        effect.simulation_config_hash(),
        "an organic effect changes the simulation config"
    );

    let mut tint = make("", "IronCurtain.ExtraTintIntensity=0.4\n", "");
    tint.source_ini_hash = base.source_ini_hash;
    assert_ne!(
        base.simulation_config_hash(),
        tint.simulation_config_hash(),
        "the extra tint changes the presentation config"
    );

    let mut carry = make("ForceShield.KeptOnDeploy=no\n", "", "");
    carry.source_ini_hash = base.source_ini_hash;
    assert_ne!(
        base.simulation_config_hash(),
        carry.simulation_config_hash(),
        "the deploy carry global changes the conversion config"
    );

    let mut same = make(
        "IronCurtain.EffectOnOrganics=ignore\n",
        "",
        "IronCurtain.Effect=ignore\n",
    );
    same.source_ini_hash = effect.source_ini_hash;
    assert_eq!(
        effect.simulation_config_hash(),
        same.simulation_config_hash(),
        "an explicit type value equal to the global is not a difference"
    );

    let stock = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=GI\n[GI]\nStrength=100\n",
    ))
    .unwrap();
    let mut stock_changed = stock.clone();
    stock_changed
        .invulnerability_globals
        .iron_curtain
        .kept_on_deploy = false;
    stock_changed.source_ini_hash = stock.source_ini_hash;
    assert_eq!(
        stock.simulation_config_hash(),
        stock_changed.simulation_config_hash(),
        "without Phobos the curtain settings are inert"
    );
}

#[test]
fn simulation_config_hash_covers_warhead_jumpjet_overrides() {
    let make = |keys: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Warheads]\n0=LIFT\n[LIFT]\nIsLocomotor=yes\nLocomotor=Jumpjet\n{keys}\n"
        )))
        .unwrap()
    };
    let base = make("");
    let mut changed = make("JumpjetSpeed=33\n");
    changed.source_ini_hash = base.source_ini_hash;
    assert_ne!(
        base.simulation_config_hash(),
        changed.simulation_config_hash(),
        "a warhead Jumpjet override changes the simulation config"
    );
}

#[test]
fn simulation_config_hash_covers_mind_control_enhancements() {
    let make = |general: &str, unit: &str, warhead: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\n{general}\n[VehicleTypes]\n0=UNIT\n[UNIT]\n{unit}\n\
                 [Warheads]\n0=WH\n[WH]\n{warhead}\n[Animations]\n0=MIND\n"
        )))
        .unwrap()
    };
    let base = make("", "", "");
    let mut size = make("", "MindControlSize=2\n", "");
    let mut globals = make("MindControl.IgnoreSize=no\n", "", "");
    let mut anim = make("", "", "MindControl.Anim=MIND\n");
    let mut reset = make("Convert.ResetMindControl=yes\n", "", "");
    let mut overload = make("", "Overload.Count=1,2\n", "");
    let mut particle_count = make("", "Overload.ParticleSysCount=3\n", "");
    for rules in [
        &mut size,
        &mut globals,
        &mut anim,
        &mut reset,
        &mut overload,
        &mut particle_count,
    ] {
        rules.source_ini_hash = base.source_ini_hash;
    }
    assert_ne!(
        base.simulation_config_hash(),
        size.simulation_config_hash(),
        "a per-type MindControlSize changes the simulation config"
    );
    assert_ne!(
        base.simulation_config_hash(),
        globals.simulation_config_hash(),
        "a [General] IgnoreSize default changes the simulation config"
    );
    assert_ne!(
        base.simulation_config_hash(),
        anim.simulation_config_hash(),
        "a warhead MindControl.Anim changes the simulation config"
    );
    assert_ne!(
        base.simulation_config_hash(),
        reset.simulation_config_hash(),
        "a [General] Convert.ResetMindControl changes the simulation config"
    );
    assert_ne!(
        base.simulation_config_hash(),
        overload.simulation_config_hash(),
        "per-type Overload.Count changes the simulation config"
    );
    assert_ne!(
        base.simulation_config_hash(),
        particle_count.simulation_config_hash(),
        "per-type Overload.ParticleSysCount changes the simulation config"
    );
}

#[test]
fn simulation_config_hash_ignores_mind_control_keys_when_phobos_is_off() {
    let make = |general: &str, combat: &str, unit: &str, warhead: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=no\n{general}\n[CombatDamage]\n{combat}\n\
             [VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=100\n{unit}\n\
             [Warheads]\n0=WH\n[WH]\n{warhead}\n[Animations]\n0=MIND\n"
        )))
        .unwrap()
    };
    let base = make("", "", "", "");
    let mut keyed = make(
        "MindControl.IgnoreSize=no\nConvert.ResetMindControl=yes\n\
         MultiMindControl.ReleaseVictim=yes\nMindControlLink.VisibleToHouse=owner\n",
        "Overload.ParticleSysCount=7\n",
        "MindControlSize=2\nMindControlRangeLimit=1.5\nOverload.Count=1,2\n\
         Overload.ParticleSysCount=3\n",
        "MindControl.Anim=MIND\n",
    );
    keyed.source_ini_hash = base.source_ini_hash;
    assert!(!base.phobos());
    assert!(
        !keyed.phobos(),
        "[General] Phobos=no keeps Phobos off despite the enhancement keys"
    );
    assert_eq!(
        base.simulation_config_hash(),
        keyed.simulation_config_hash(),
        "keys ignored while Phobos is off stay out of the simulation config hash"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_sinking_rules() {
    let make = |general: &str, unit: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\n{general}\n[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=100\n{unit}\n"
        )))
        .unwrap()
    };
    let base = make("Sinkable=yes\n", "");
    let mut per_type = make(
        "Sinkable=yes\n",
        "Sinkable=no\nSinkSpeed=9\nSinkable.SquidGrab=no\n",
    );
    let mut speed_only = make("", "SinkSpeed=9\n");
    let mut globals = make("Sinkable=yes\nSinkSpeed=9\nSinkable.SquidGrab=no\n", "");
    per_type.source_ini_hash = base.source_ini_hash;
    speed_only.source_ini_hash = base.source_ini_hash;
    globals.source_ini_hash = base.source_ini_hash;
    assert!(base.phobos(), "the base key turns Phobos on");
    assert!(
        speed_only.phobos(),
        "a vehicle SinkSpeed key alone turns Phobos on"
    );
    assert!(per_type.phobos(), "a vehicle Sinkable key turns Phobos on");
    assert!(globals.phobos(), "a global Sinkable key turns Phobos on");
    assert_ne!(
        base.simulation_config_hash(),
        per_type.simulation_config_hash(),
        "per-type sinking keys change the simulation config"
    );
    assert_ne!(
        base.simulation_config_hash(),
        speed_only.simulation_config_hash(),
        "a per-type SinkSpeed alone changes the simulation config"
    );
    assert_ne!(
        base.simulation_config_hash(),
        globals.simulation_config_hash(),
        "[General] sinking defaults change the simulation config"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_alternate_flh_gates() {
    let make = |general: &str, art: &str| {
        let ini = IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n{general}\n[VehicleTypes]\n0=UNIT\n[UNIT]\nTurret=yes\n"
        ));
        let art = IniFile::from_str(&format!("[UNIT]\n{art}\n"));
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap()
    };
    let base = make("", "");
    let mut global_no = make("AlternateFLH.OnTurret=no\n", "");
    let mut global_apply = make("AlternateFLH.ApplyVehicle=yes\n", "");
    let mut type_no = make("", "AlternateFLH.OnTurret=no\n");
    let mut type_apply = make("", "AlternateFLH.ApplyVehicle=yes\n");
    for changed in [
        &mut global_no,
        &mut global_apply,
        &mut type_no,
        &mut type_apply,
    ] {
        changed.source_ini_hash = base.source_ini_hash;
        assert_ne!(
            base.simulation_config_hash(),
            changed.simulation_config_hash(),
            "the resolved alternate-FLH gates are part of the Phobos identity"
        );
    }
}

#[test]
fn simulation_config_hash_covers_phobos_guard_ranges() {
    let make = |unit: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=100\n{unit}\n"
        )))
        .unwrap()
    };
    let base = make("");
    let mut area = make("AreaGuardRange=3\n");
    let mut area_zero = make("AreaGuardRange=0\n");
    let mut max = make("MaxGuardRange=10\n");
    let mut max_default = make("MaxGuardRange=16\n");
    for changed in [&mut area, &mut area_zero, &mut max] {
        changed.source_ini_hash = base.source_ini_hash;
        assert_ne!(
            base.simulation_config_hash(),
            changed.simulation_config_hash(),
            "non-default guard ranges are part of the Phobos identity"
        );
    }
    max_default.source_ini_hash = base.source_ini_hash;
    assert_eq!(
        base.simulation_config_hash(),
        max_default.simulation_config_hash(),
        "an explicit constructor-default MaxGuardRange changes nothing"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_sixth_port_and_multi_turret() {
    let make = |art: &str| {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=UNIT\n[UNIT]\nTurret=yes\n",
        );
        let art = IniFile::from_str(&format!("[UNIT]\n{art}\n"));
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap()
    };
    let base = make("");
    let mut sixth = make("AlternateFLH5=100,20,30\n");
    let mut extra = make("ExtraTurretCount=2\nExtraTurretOffset0=0,40,0\n");
    let mut uncapped = make("ExtraTurretCount=40\nExtraTurretOffset0=0,40,0\n");
    let mut burst = make("ExtraTurretCount=2\nExtraTurretOffset0=0,40,0\nBurstPerTurret=2\n");
    for changed in [&mut sixth, &mut extra, &mut uncapped, &mut burst] {
        changed.source_ini_hash = base.source_ini_hash;
        assert_ne!(
            base.simulation_config_hash(),
            changed.simulation_config_hash(),
            "the sixth port and per-turret burst are part of the Phobos identity"
        );
    }
}

/// Phobos' `AlternateFLHs` join the identity where an open-topped type's
/// riders would fire from a port that the stock five and `AlternateFLH5` do
/// not give: one after `AlternateFLH5`, a later rules pass that reads the
/// type again and appends its ports, or one of the first five that only
/// Phobos' parser reads. Only riders fire from them.
#[test]
fn simulation_config_hash_covers_open_topped_phobos_alternate_flhs() {
    let make = |phobos: &str, open_topped: &str, art: &str, read_again: bool| {
        let mut layers =
            crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(&format!(
                "[General]\nPhobos={phobos}\n[VehicleTypes]\n0=UNIT\n\
                 [UNIT]\nTurret=yes\nOpenTopped={open_topped}\n"
            )));
        if read_again {
            layers.push(
                crate::rules::native_processing::RulesLayerKind::GameMode,
                IniFile::from_str("[UNIT]\nTurret=yes\n"),
            );
        }
        let art = IniFile::from_str(&format!("[UNIT]\n{art}\n"));
        RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap()
    };
    let base = make("yes", "yes", "", false);
    let identity = |mut rules: RuleSet| {
        rules.source_ini_hash = base.source_ini_hash;
        rules.simulation_config_hash()
    };
    let sixth = identity(make("yes", "yes", "AlternateFLH5=100,20,30\n", false));
    let seventh = identity(make(
        "yes",
        "yes",
        "AlternateFLH5=100,20,30\nAlternateFLH6=1,2,3\n",
        false,
    ));
    let moved = identity(make(
        "yes",
        "yes",
        "AlternateFLH5=100,20,30\nAlternateFLH6=1,2,4\n",
        false,
    ));
    assert_ne!(
        sixth, seventh,
        "a port after the sixth is part of the identity"
    );
    assert_ne!(seventh, moved, "and so is its coordinate");
    assert_eq!(
        identity(make("yes", "yes", "AlternateFLH6=1,2,3\n", false)),
        base.simulation_config_hash(),
        "AlternateFLH6 without AlternateFLH5 is never read"
    );
    assert_ne!(
        identity(make("yes", "yes", "", true)),
        base.simulation_config_hash(),
        "a game mode that reads an open-topped type again appends its ports"
    );
    // `$20,1Ah,0` is Phobos' number syntax, which the stock reader rejects:
    // under Phobos the second rider fires from it, with Phobos off from the
    // Weapon[0] default either way.
    let parsed = "AlternateFLH1=$20,1Ah,0\n";
    assert_ne!(
        identity(make("yes", "yes", parsed, false)),
        base.simulation_config_hash(),
        "a stock port only Phobos' parser reads is part of the Phobos identity"
    );
    assert_eq!(
        identity(make("no", "yes", parsed, false)),
        identity(make("no", "yes", "", false)),
        "with Phobos off the stock reader's default stands"
    );
    // No rider fires from a closed type's ports, nor from Phobos' with the
    // extension off.
    for (phobos, open_topped) in [("yes", "no"), ("no", "yes")] {
        assert_eq!(
            identity(make(phobos, open_topped, "AlternateFLH0=1,2,3\n", true)),
            identity(make(phobos, open_topped, "AlternateFLH0=1,2,3\n", false)),
            "Phobos={phobos} OpenTopped={open_topped}"
        );
    }
}

/// With Phobos off the ports after the stock five are unused, so they stay
/// out of the config identity.
#[test]
fn simulation_config_hash_ignores_later_alternate_flh_ports_with_phobos_off() {
    let make = |art: &str| {
        let ini = IniFile::from_str(
            "[General]\nPhobos=no\n[VehicleTypes]\n0=UNIT\n[UNIT]\nTurret=yes\nOpenTopped=yes\n",
        );
        let art = IniFile::from_str(&format!("[UNIT]\n{art}\n"));
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap()
    };
    let base = make("");
    let mut ports = make("AlternateFLH5=100,20,30\nAlternateFLH6=1,2,3\n");
    assert!(!ports.phobos());
    ports.source_ini_hash = base.source_ini_hash;
    assert_eq!(
        base.simulation_config_hash(),
        ports.simulation_config_hash()
    );
}

#[test]
fn simulation_config_hash_covers_canonical_smudge_anim_dimensions() {
    let ini = IniFile::from_str("[InfantryTypes]\n[VehicleTypes]\n");
    let mut first = RuleSet::from_ini(&ini).expect("first rules");
    let mut reordered = RuleSet::from_ini(&ini).expect("reordered rules");
    let mut changed = RuleSet::from_ini(&ini).expect("changed rules");

    let mut first_art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[BIGCRATER]\nCrater=yes\n[SCORCH]\nScorch=yes\n",
    ));
    let mut reordered_art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[SCORCH]\nScorch=yes\n[BIGCRATER]\nCrater=yes\n",
    ));
    for art in [&mut first_art, &mut reordered_art] {
        let big = art.get_mut("BIGCRATER").expect("big crater art");
        big.frame_width = 61;
        big.frame_height = 51;
    }
    let mut changed_art = first_art.clone();
    let changed_big = changed_art
        .get_mut("BIGCRATER")
        .expect("changed crater art");
    changed_big.frame_width = 60;
    changed_big.frame_height = 50;

    first.install_art_data(first_art);
    reordered.install_art_data(reordered_art);
    changed.install_art_data(changed_art);

    assert_eq!(first.source_ini_hash(), reordered.source_ini_hash());
    assert_eq!(
        first.simulation_config_hash(),
        reordered.simulation_config_hash(),
        "art section insertion order must not affect compatibility"
    );
    assert_ne!(
        first.simulation_config_hash(),
        changed.simulation_config_hash()
    );
}

/// What a network start certifies of a game's picture and model files
/// follows what the simulation reads from them: how long a building unfolds,
/// a resource spawner's frames, whether a building leaves rubble, the length
/// of an animation that deals damage or that a deployment waits on, a loaded
/// model, the weather bolt's height and whether a scorching animation's
/// frame is large. A file that only looks different leaves it alone, so its
/// player starts with the others: another SHP supplying the same rubble
/// frame, an effect image's frame count, the length of an animation that
/// changes nothing but its picture, the height of one no reader measures and
/// a scorching frame redrawn a pixel larger.
#[test]
fn file_inputs_hash_follows_what_the_simulation_reads_from_files() {
    use crate::rules::building_rubble::RubbleArt;
    let ini = IniFile::from_str(
        "[General]\nWarpOut=WARPOUT\nWeatherConBolts=BOLT\n\
         [BuildingTypes]\n0=B\n[B]\nLeaveRubble=yes\n\
         [VehicleTypes]\n0=V\n[V]\nDeployingAnim=DEPLOY\n\
         [TerrainTypes]\n0=TIBTRE01\n[TIBTRE01]\nSpawnsTiberium=yes\nIsAnimated=yes\n\
         [Animations]\n0=FLASH\n1=BOLT\n2=BURN\n3=DEPLOY\n",
    );
    let art_ini = IniFile::from_str(
        "[FLASH]\nRate=900\n[BOLT]\nRate=900\n[BURN]\nDamage=5\nScorch=yes\n[DEPLOY]\nRate=900\n",
    );
    let hash = |change: &dyn Fn(&mut RuleSet)| {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        change(&mut rules);
        rules.file_inputs_hash()
    };
    let rubble = |shp: &str, shadow_frame| RubbleArt {
        shp: shp.to_owned(),
        body_frame: crate::rules::building_rubble::RUBBLE_BODY_FRAME,
        shadow_frame,
        picture: None,
    };
    let scorch_frame = |width: u16, height: u16| {
        move |rules: &mut RuleSet| {
            let burn = rules.art_entry_mut_for_test("BURN").unwrap();
            (burn.frame_width, burn.frame_height) = (width, height);
        }
    };
    let base = hash(&|_| {});
    assert_eq!(hash(&|_| {}), base);
    let with_rubble =
        hash(&|rules| rules.set_building_rubble_art_for_test("B", rubble("b.shp", 7)));
    for read in [
        hash(&|rules| rules.set_buildup_control_for_test("B", [0, 20, 1])),
        hash(&|rules| rules.set_terrain_spawner_frame_count_for_test("TIBTRE01", 24)),
        hash(&|rules| rules.bind_anim_frame_count_for_test("BURN", 12)),
        hash(&|rules| rules.bind_anim_frame_count_for_test("DEPLOY", 12)),
        hash(&|rules| rules.supply_loaded_voxel_for_test("V")),
        hash(&|rules| rules.bind_anim_shp_height_for_test("BOLT", 90)),
        hash(&scorch_frame(61, 51)),
        with_rubble,
    ] {
        assert_ne!(read, base);
    }
    assert_eq!(
        hash(&|rules| rules.set_building_rubble_art_for_test("B", rubble("bt.shp", 9))),
        with_rubble
    );
    for (drawn, what) in [
        (
            hash(&|rules| rules.set_effect_frame_count_for_test("WARPOUT", 6, 6)),
            "an effect image's frames",
        ),
        (
            hash(&|rules| rules.bind_anim_frame_count_for_test("FLASH", 12)),
            "a picture-only animation's frames",
        ),
        (
            hash(&|rules| rules.bind_anim_shp_height_for_test("BURN", 90)),
            "an unmeasured animation's height",
        ),
        (hash(&scorch_frame(60, 50)), "a small scorching frame"),
    ] {
        assert_eq!(drawn, base, "{what}");
    }
}

#[test]
fn file_inputs_hash_folds_delayed_fire_building_active_and_special_anims() {
    let ini = IniFile::from_str(
        "[General]\nPhobos=no\n\
         [BuildingTypes]\n0=DELAYED\n1=PLAIN\n\
         [DELAYED]\nStrength=100\n\
         [PLAIN]\nStrength=100\n\
         [Animations]\n0=CHARGING\n1=CHARGINGD\n2=CHARGINGG\n\
         3=ACTIVE\n4=ACTIVED\n5=ACTIVEG\n6=OTHER\n7=OTHERACTIVE\n8=OTHERSPECIAL\n",
    );
    let art_ini = IniFile::from_str(
        "[DELAYED]\nIsAnimDelayedFire=yes\n\
         SpecialAnim=CHARGING\nSpecialAnimDamaged=CHARGINGD\nSpecialAnimGarrisoned=CHARGINGG\n\
         ActiveAnim=ACTIVE\nActiveAnimDamaged=ACTIVED\nActiveAnimGarrisoned=ACTIVEG\n\
         ActiveAnimTwo=OTHER\n\
         [PLAIN]\nSpecialAnim=OTHERSPECIAL\nActiveAnim=OTHERACTIVE\n\
         [CHARGING]\nRate=900\n[CHARGINGD]\nRate=900\n[CHARGINGG]\nRate=900\n\
         [ACTIVE]\nRate=900\n[ACTIVED]\nRate=900\n[ACTIVEG]\nRate=900\n\
         [OTHER]\nRate=900\n[OTHERACTIVE]\nRate=900\n[OTHERSPECIAL]\nRate=900\n",
    );
    let hash = |change: &dyn Fn(&mut RuleSet)| {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        change(&mut rules);
        rules.file_inputs_hash()
    };
    let base = hash(&|_| {});
    for name in [
        "CHARGING",
        "CHARGINGD",
        "CHARGINGG",
        "ACTIVE",
        "ACTIVED",
        "ACTIVEG",
    ] {
        assert_ne!(
            hash(&|rules| rules.bind_anim_frame_count_for_test(name, 12)),
            base,
            "delayed-fire building {name} frames must enter the hash"
        );
    }
    for name in ["OTHER", "OTHERACTIVE", "OTHERSPECIAL"] {
        assert_eq!(
            hash(&|rules| rules.bind_anim_frame_count_for_test(name, 12)),
            base,
            "non-delayed building or other slot {name} frames must stay out"
        );
    }
}

#[test]
fn file_inputs_hash_folds_ares_superweapon_anim_lists_and_bolt_height() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let art_ini = IniFile::from_str("[CLOUD]\nRate=900\n[BOLT]\nRate=900\n[DEBRIS]\nRate=900\n");
    let hash_for = |cloud_height: &str, change: &dyn Fn(&mut RuleSet)| {
        let ini = IniFile::from_str(&format!(
            "[General]\nAres=yes\nPhobos=no\n\
             [SuperWeaponTypes]\n0=STORM\n\
             [STORM]\nType=LightningStorm\n{cloud_height}\
             Lightning.Clouds=CLOUD\nLightning.Bolts=BOLT\nLightning.Debris=DEBRIS\n\
             [Animations]\n0=CLOUD\n1=BOLT\n2=DEBRIS\n"
        ));
        let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
            .process_with_fixed_art(&IniFile::empty())
            .unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        change(&mut rules);
        rules.file_inputs_hash()
    };
    let hash = |change: &dyn Fn(&mut RuleSet)| hash_for("", change);
    let base = hash(&|_| {});
    for name in ["CLOUD", "BOLT", "DEBRIS"] {
        assert_ne!(
            hash(&|rules| rules.bind_anim_frame_count_for_test(name, 12)),
            base,
            "Ares superweapon list anim {name} frames must enter the hash"
        );
    }
    assert_ne!(
        hash(&|rules| rules.bind_anim_shp_height_for_test("BOLT", 90)),
        base,
        "an Ares superweapon's first bolt height lifts its clouds"
    );
    let explicit_height = hash_for("Lightning.CloudHeight=600\n", &|_| {});
    assert_eq!(
        hash_for("Lightning.CloudHeight=600\n", &|rules| rules
            .bind_anim_shp_height_for_test("BOLT", 90)),
        explicit_height,
        "an explicit non-negative CloudHeight never reads the bolt height"
    );
}

#[test]
fn simulation_config_hash_covers_shield_warheads_and_decloak() {
    let make = |extra: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[WarheadTypes]\n0=WH\n[WH]\nVerses=100%,100%,100%\n{extra}"
        )))
        .expect("shield hash rules")
    };
    let phobos = make("[General]\nPhobos=yes\n");
    assert_ne!(
        phobos.simulation_config_hash(),
        make("[General]\nPhobos=yes\nShield.Penetrate=yes\n").simulation_config_hash(),
        "a warhead shield override changes the simulation configuration"
    );
    assert_ne!(
        phobos.simulation_config_hash(),
        make("[General]\nPhobos=yes\nDecloakDamagedTargets=no\n").simulation_config_hash(),
        "turning decloak off changes the simulation configuration"
    );
}

#[test]
fn simulation_config_hash_covers_health_bar_switches() {
    let make = |extra: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n{extra}"
        )))
        .expect("health bar hash rules")
    };
    let plain = make("");
    for key in [
        "HealthBar.Permanent=yes\n",
        "HealthBar.Hide=yes\n",
        "HealthBar.HidePips=yes\n",
        "HealthBar.Permanent.PipScale=yes\n",
    ] {
        assert_ne!(
            plain.simulation_config_hash(),
            make(key).simulation_config_hash(),
            "{key}"
        );
    }
}
/// AttachEffect and critical-hit rules change what a match plays, so their
/// authored values join the config digest while the switch is on.
#[test]
fn simulation_config_hash_covers_attach_effect_and_crit_rules() {
    let make = |duration: &str, chance: &str| {
        let ini = IniFile::from_str(&format!(
            "[Countries]\n0=Americans\n[WarheadTypes]\n0=WH\n[WH]\nCrit.Chance={chance}\n\
             [AttachEffectTypes]\n0=AE\n[AE]\nDuration={duration}\n"
        ));
        let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
            .process()
            .expect("rules process");
        let rules = RuleSet::from_processed_rules(&processed).expect("rules");
        assert!(rules.phobos(), "AttachEffect keys turn the switch on");
        rules
    };
    let original = make("100", "5%");
    assert_ne!(
        original.simulation_config_hash(),
        make("200", "5%").simulation_config_hash(),
        "Duration changes the digest"
    );
    assert_ne!(
        original.simulation_config_hash(),
        make("100", "10%").simulation_config_hash(),
        "Crit.Chance changes the digest"
    );
}

/// The weapon-side attach list and the per-type open-topped check join the
/// digest; two peers that differ only there must refuse the start.
#[test]
fn simulation_config_hash_covers_weapon_attach_effect_and_open_topped_checks() {
    let make = |weapon_extra: &str, object_extra: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=Americans\n[VehicleTypes]\n0=UNIT\n\
             [UNIT]\nStrength=100\nPrimary=W\n{object_extra}\
             [W]\nDamage=1\n{weapon_extra}\
             [AttachEffectTypes]\n0=AE\n[AE]\nDuration=10\n"
        )))
        .expect("rules")
    };
    let base = make("", "");
    assert!(
        base.phobos(),
        "the AttachEffect catalog turns the switch on"
    );

    assert_ne!(
        base.simulation_config_hash(),
        make("AttachEffect.AttachTypes=AE\n", "").simulation_config_hash(),
        "a weapon's AttachEffect list changes the digest"
    );
    assert_ne!(
        base.simulation_config_hash(),
        make("", "OpenTopped.CheckTransportDisableWeapons=yes\n").simulation_config_hash(),
        "the per-type open-topped check changes the digest"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_crate_improvements_only_when_phobos_plays() {
    let make = || {
        RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=TNK\n[TNK]\nStrength=300\nCrateGoodie=yes\n",
        ))
        .expect("rules")
    };
    let base = make();
    let mut changed = make();
    assert_eq!(base.source_ini_hash(), changed.source_ini_hash());
    changed.crate_rules.free_mcv_present = true;
    changed.crate_rules.free_mcv = false;
    assert_ne!(
        base.simulation_config_hash(),
        changed.simulation_config_hash(),
        "FreeMCV presence changes the Phobos digest"
    );
    changed.crate_rules.free_mcv_present = false;
    changed.crate_rules.crate_only_on_land = true;
    assert_ne!(
        base.simulation_config_hash(),
        changed.simulation_config_hash(),
        "CrateOnlyOnLand changes the Phobos digest"
    );
    changed.crate_rules.crate_only_on_land = false;
    changed.crate_rules.unit_crate_vehicle_cap = 10;
    assert_ne!(
        base.simulation_config_hash(),
        changed.simulation_config_hash(),
        "UnitCrateVehicleCap changes the Phobos digest"
    );
    changed.crate_rules.unit_crate_vehicle_cap = 50;
    changed.crate_rules.free_mcv_credits_threshold = 2000;
    assert_ne!(
        base.simulation_config_hash(),
        changed.simulation_config_hash(),
        "FreeMCV.CreditsThreshold changes the Phobos digest"
    );
    changed.crate_rules.free_mcv_credits_threshold = 1500;
    changed.crate_rules.heal_base_no_scatter = Some(false);
    assert_ne!(
        base.simulation_config_hash(),
        changed.simulation_config_hash(),
        "HealBaseNoScatter changes the Phobos digest"
    );
    changed.crate_rules.heal_base_no_scatter = None;
    changed
        .object_list
        .iter_mut()
        .find(|object| object.id == "TNK")
        .expect("TNK")
        .crate_goodie_reroll_chance =
        crate::util::native_x87::NativeF64Bits::from_bits(0.5_f64.to_bits());
    assert_ne!(
        base.simulation_config_hash(),
        changed.simulation_config_hash(),
        "CrateGoodie.RerollChance changes the Phobos digest"
    );

    let mut off_base = make();
    off_base.set_phobos_for_test(false);
    let mut off_changed = make();
    off_changed.set_phobos_for_test(false);
    off_changed.crate_rules.free_mcv_present = true;
    off_changed.crate_rules.crate_only_on_land = true;
    off_changed.crate_rules.unit_crate_vehicle_cap = -1;
    off_changed.crate_rules.heal_base_no_scatter = Some(false);
    off_changed.crate_rules.free_mcv_credits_threshold = 9999;
    off_changed
        .object_list
        .iter_mut()
        .find(|object| object.id == "TNK")
        .expect("TNK")
        .crate_goodie_reroll_chance =
        crate::util::native_x87::NativeF64Bits::from_bits(0.5_f64.to_bits());
    assert_eq!(
        off_base.simulation_config_hash(),
        off_changed.simulation_config_hash(),
        "with Phobos off every Phobos crate field stays out of the stock digest"
    );
}

#[test]
fn simulation_config_hash_covers_spawner_blackout_and_missile_cell() {
    let building = |key: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[BuildingTypes]\n0=B\n[B]\nStrength=100\n{key}"
        )))
        .unwrap()
    };
    let base = building("");
    let kill = building("Powered.KillSpawns=yes\n");
    assert_ne!(
        base.simulation_config_hash(),
        kill.simulation_config_hash(),
        "Powered.KillSpawns changes the Phobos digest"
    );

    let missile = |key: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[CombatDamage]\n{key}"
        )))
        .unwrap()
    };
    let base = missile("");
    assert_ne!(
        base.simulation_config_hash(),
        missile("MissileSpawnAttackCell=no\n").simulation_config_hash(),
        "the non-default MissileSpawnAttackCell changes the Phobos digest"
    );
}

#[test]
fn simulation_config_hash_covers_per_aircraft_curley_shuffle() {
    let aircraft = |key: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=100\n{key}"
        )))
        .unwrap()
    };
    let inherited = aircraft("");
    assert_ne!(
        inherited.simulation_config_hash(),
        aircraft("CurleyShuffle=no\n").simulation_config_hash(),
        "an authored per-type CurleyShuffle changes the Phobos digest"
    );
}

#[test]
fn simulation_config_hash_covers_per_aircraft_is_a_loaner() {
    let aircraft = |key: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=100\n{key}"
        )))
        .unwrap()
    };
    let absent = aircraft("");
    assert_ne!(
        absent.simulation_config_hash(),
        aircraft("IsALoaner=yes\n").simulation_config_hash(),
        "an authored IsALoaner changes the Phobos digest"
    );
    assert_ne!(
        aircraft("IsALoaner=yes\n").simulation_config_hash(),
        aircraft("IsALoaner=no\n").simulation_config_hash(),
        "the two authored IsALoaner values are distinct"
    );
}

#[test]
fn simulation_config_hash_covers_per_building_considered_vehicle() {
    let building = |key: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[BuildingTypes]\n0=BUILD\n[BUILD]\nStrength=100\n{key}"
        )))
        .unwrap()
    };
    let absent = building("");
    assert_ne!(
        absent.simulation_config_hash(),
        building("ConsideredVehicle=yes\n").simulation_config_hash(),
        "an authored ConsideredVehicle changes the Phobos digest"
    );
    assert_ne!(
        building("ConsideredVehicle=yes\n").simulation_config_hash(),
        building("ConsideredVehicle=no\n").simulation_config_hash(),
        "the two authored ConsideredVehicle values are distinct"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_landing_and_docking_directions() {
    let make = || {
        RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=100\nAirportBound=yes\n\
             [BuildingTypes]\n0=GAAIRC\n[GAAIRC]\nStrength=1000\nNumberOfDocks=2\n",
        ))
        .expect("landing rules")
    };
    let base = make();
    let mut aircraft = make();
    aircraft
        .object_mut_for_test("ORCA")
        .expect("ORCA")
        .phobos_landing_dir = Some(64);
    assert_eq!(base.source_ini_hash(), aircraft.source_ini_hash());
    assert_ne!(
        base.simulation_config_hash(),
        aircraft.simulation_config_hash(),
        "LandingDir enters the Phobos identity"
    );

    let mut dock = make();
    dock.object_mut_for_test("GAAIRC")
        .expect("GAAIRC")
        .phobos_aircraft_docking_dirs[1] = Some(96);
    assert_eq!(base.source_ini_hash(), dock.source_ini_hash());
    assert_ne!(
        base.simulation_config_hash(),
        dock.simulation_config_hash(),
        "AircraftDockingDir1 enters the Phobos identity"
    );

    let mut docking_default = make();
    docking_default
        .general
        .aircraft_docking_dir_default_to_pose_dir = false;
    assert_eq!(base.source_ini_hash(), docking_default.source_ini_hash());
    assert_ne!(
        base.simulation_config_hash(),
        docking_default.simulation_config_hash(),
        "the global AircraftDockingDir.DefaultToPoseDir enters the Phobos identity"
    );

    let mut building_default = make();
    building_default
        .object_mut_for_test("GAAIRC")
        .expect("GAAIRC")
        .phobos_aircraft_docking_dir_default_to_pose_dir = Some(false);
    assert_eq!(base.source_ini_hash(), building_default.source_ini_hash());
    assert_ne!(
        base.simulation_config_hash(),
        building_default.simulation_config_hash(),
        "the BuildingType ART default enters the Phobos identity"
    );

    let mut building_same = make();
    building_same
        .object_mut_for_test("GAAIRC")
        .expect("GAAIRC")
        .phobos_aircraft_docking_dir_default_to_pose_dir = Some(true);
    assert_eq!(base.source_ini_hash(), building_same.source_ini_hash());
    assert_eq!(
        base.simulation_config_hash(),
        building_same.simulation_config_hash(),
        "an ART default equal to the global value changes no behaviour"
    );

    let mut off = make();
    off.set_phobos_for_test(false);
    let off_hash = off.simulation_config_hash();
    off.object_mut_for_test("ORCA")
        .expect("ORCA")
        .phobos_landing_dir = Some(64);
    assert_eq!(
        off_hash,
        off.simulation_config_hash(),
        "with Phobos off the stock landing path ignores the key"
    );
    off.general.aircraft_docking_dir_default_to_pose_dir = false;
    off.object_mut_for_test("GAAIRC")
        .expect("GAAIRC")
        .phobos_aircraft_docking_dir_default_to_pose_dir = Some(false);
    assert_eq!(
        off_hash,
        off.simulation_config_hash(),
        "with Phobos off the docking default stays out of the identity"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_barracks_exit_cells() {
    let make = || {
        RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n[BuildingTypes]\n0=BARR\n[BARR]\nStrength=1000\n",
        ))
        .expect("barracks rules")
    };
    let base = make();
    let mut custom = make();
    custom
        .object_mut_for_test("BARR")
        .expect("BARR")
        .phobos_barracks_exit_cell = Some([1, 0]);
    assert_eq!(base.source_ini_hash(), custom.source_ini_hash());
    assert_ne!(
        base.simulation_config_hash(),
        custom.simulation_config_hash(),
        "BarracksExitCell enters the Phobos identity"
    );

    let mut off = make();
    off.set_phobos_for_test(false);
    let off_hash = off.simulation_config_hash();
    off.object_mut_for_test("BARR")
        .expect("BARR")
        .phobos_barracks_exit_cell = Some([1, 0]);
    assert_eq!(
        off_hash,
        off.simulation_config_hash(),
        "with Phobos off the stock exit search ignores the key"
    );
}

#[test]
fn simulation_config_hash_covers_building_radio_link_sync_owner() {
    let make = || {
        RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n[BuildingTypes]\n0=BARR\n[BARR]\nStrength=1000\n",
        ))
        .expect("building radio-link rules")
    };
    let base = make();
    let mut global_off = make();
    global_off.general.phobos_building_radio_link_sync_owner = false;
    assert_eq!(base.source_ini_hash(), global_off.source_ini_hash());
    assert_ne!(
        base.simulation_config_hash(),
        global_off.simulation_config_hash(),
        "the global owner-sync switch enters the Phobos identity"
    );

    let mut off = make();
    off.set_phobos_for_test(false);
    let off_hash = off.simulation_config_hash();
    off.general.phobos_building_radio_link_sync_owner = false;
    assert_eq!(
        off_hash,
        off.simulation_config_hash(),
        "with Phobos off the stock owner sync ignores the key"
    );

    let mut type_only = make();
    type_only
        .object_mut_for_test("BARR")
        .expect("BARR")
        .phobos_building_radio_link_sync_owner = Some(false);
    assert_ne!(
        base.simulation_config_hash(),
        type_only.simulation_config_hash(),
        "a BuildingType-only false override enters the Phobos identity"
    );

    let mut type_stock = make();
    type_stock
        .object_mut_for_test("BARR")
        .expect("BARR")
        .phobos_building_radio_link_sync_owner = Some(true);
    assert_eq!(
        base.simulation_config_hash(),
        type_stock.simulation_config_hash(),
        "an explicit true override leaves the stock identity unchanged"
    );
}

#[test]
fn simulation_config_hash_covers_phobos_grinding_extras() {
    let make = || {
        RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n[BuildingTypes]\n0=GRINDER\n\
             [GRINDER]\nStrength=1000\nGrinding=yes\n",
        ))
        .expect("grinder rules")
    };
    let base = make();
    let mut extras = make();
    let object = extras.object_mut_for_test("GRINDER").expect("GRINDER");
    object.grinding_allow_allies = true;
    object.grinding_allow_owner = false;
    object.grinding_allow_types = vec!["CIV".into()];
    object.grinding_disallow_types = vec!["TANK".into()];
    object.grinding_play_die_sound = false;
    object.grinding_sound = Some("CustomGrind".into());
    object.grinding_weapon = Some("SelfW".into());
    object.grinding_weapon_required_credits = 10;
    assert_eq!(base.source_ini_hash(), extras.source_ini_hash());
    assert_ne!(
        base.simulation_config_hash(),
        extras.simulation_config_hash(),
        "the grinder permission and extras keys enter the Phobos identity"
    );

    let mut off = make();
    off.set_phobos_for_test(false);
    let before = off.simulation_config_hash();
    let object = off.object_mut_for_test("GRINDER").expect("GRINDER");
    object.grinding_allow_allies = true;
    object.grinding_weapon = Some("SelfW".into());
    assert_eq!(
        before,
        off.simulation_config_hash(),
        "with Phobos off the stock grinding path ignores the keys"
    );
}

#[test]
fn simulation_config_hash_covers_guard_retry_delay_only_when_phobos_plays() {
    let make = |global: &str, type_key: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\n{global}[BuildingTypes]\n0=DEF\n\
             [DEF]\nStrength=100\n{type_key}"
        )))
        .expect("guard retry rules")
    };
    let base = make("", "");
    let type_key = make("", "GuardRetryDelay=7\n");
    let global_key = make("BuildingGuardRetryDelay=5\n", "");
    assert_ne!(
        base.simulation_config_hash(),
        type_key.simulation_config_hash(),
        "a type GuardRetryDelay changes the Phobos identity"
    );
    assert_ne!(
        base.simulation_config_hash(),
        global_key.simulation_config_hash(),
        "a global BuildingGuardRetryDelay changes the Phobos identity"
    );

    let mut off_base = base.clone();
    off_base.set_phobos_for_test(false);
    let mut off_type = base.clone();
    off_type.set_phobos_for_test(false);
    off_type
        .object_mut_for_test("DEF")
        .expect("DEF")
        .set_guard_retry_delay_for_test(Some(
            crate::rules::ini_parser::ini_value::PartialIntPair::single(7),
        ));
    let mut off_global = base.clone();
    off_global.set_phobos_for_test(false);
    off_global.phobos_globals.building_guard_retry_delay = Some(
        crate::rules::ini_parser::ini_value::PartialIntPair::single(5),
    );
    assert_eq!(
        off_base.simulation_config_hash(),
        off_type.simulation_config_hash(),
        "with Phobos off a type key stays out of the stock digest"
    );
    assert_eq!(
        off_base.simulation_config_hash(),
        off_global.simulation_config_hash(),
        "with Phobos off a global key stays out of the stock digest"
    );
}

#[test]
fn simulation_config_hash_names_the_refinery_that_uses_normal_active_anims() {
    let make = |art: &str| {
        let ini = IniFile::from_str(
            "[General]\n[BuildingTypes]\n0=A\n1=B\n[A]\nStrength=100\nRefinery=yes\n\
             [B]\nStrength=100\nRefinery=yes\n",
        );
        let art = IniFile::from_str(art);
        let mut rules = RuleSet::from_ini(&ini).expect("refinery rules");
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    };
    let on_a = make(
        "[A]\nRefinery.UseNormalActiveAnim=yes\n\
         [B]\nRefinery.UseNormalActiveAnim=no\n",
    );
    let on_b = make(
        "[A]\nRefinery.UseNormalActiveAnim=no\n\
         [B]\nRefinery.UseNormalActiveAnim=yes\n",
    );
    assert_ne!(
        on_a.simulation_config_hash(),
        on_b.simulation_config_hash(),
        "the digest names the building type, not just that some refinery has the key"
    );
}

#[test]
fn simulation_config_hash_tracks_storage_tiberium_index() {
    let make = |index: i32| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nStorage.TiberiumIndex={index}\n\
             [Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n"
        )))
        .expect("tiberium rules")
    };
    let unset = make(-1);
    let zero = make(0);
    let one = make(1);
    assert_eq!(unset.general.phobos_storage_tiberium_index, -1);
    assert_eq!(zero.general.phobos_storage_tiberium_index, 0);
    assert_eq!(one.general.phobos_storage_tiberium_index, 1);
    assert_ne!(
        unset.simulation_config_hash(),
        one.simulation_config_hash(),
        "the configured storage type changes what an unload stores"
    );
    assert_ne!(
        unset.simulation_config_hash(),
        zero.simulation_config_hash(),
        "slot zero is a configured type, not the unset default"
    );
    assert_ne!(
        zero.simulation_config_hash(),
        one.simulation_config_hash(),
        "the digest names the slot, not just that a slot is configured"
    );
}

#[test]
fn simulation_config_hash_tracks_phobos_custom_unit_repair_keys() {
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[BuildingTypes]\n0=DEPOT\n[DEPOT]\nStrength=1000\nUnitRepair=yes\n",
    );
    let base = RuleSet::from_ini(&ini).expect("depot rules");

    let mut with_rate = base.clone();
    with_rate
        .object_mut_for_test("DEPOT")
        .unwrap()
        .phobos_units_repair_rate = Some(0.02);
    let mut with_step = base.clone();
    with_step
        .object_mut_for_test("DEPOT")
        .unwrap()
        .phobos_units_repair_step = Some(40);
    let mut with_percent = base.clone();
    with_percent
        .object_mut_for_test("DEPOT")
        .unwrap()
        .phobos_units_repair_percent = Some(0.5);
    let mut with_cost = base.clone();
    with_cost
        .object_mut_for_test("DEPOT")
        .unwrap()
        .phobos_units_use_repair_cost = Some(false);

    for (label, rules) in [
        ("Units.RepairRate", &with_rate),
        ("Units.RepairStep", &with_step),
        ("Units.RepairPercent", &with_percent),
        ("Units.UseRepairCost", &with_cost),
    ] {
        assert_ne!(
            base.simulation_config_hash(),
            rules.simulation_config_hash(),
            "{label} must change the simulation config hash under Phobos"
        );
    }

    let mut off_base = base.clone();
    off_base.set_phobos_for_test(false);
    let mut off_rate = with_rate.clone();
    off_rate.set_phobos_for_test(false);
    assert_eq!(
        off_base.simulation_config_hash(),
        off_rate.simulation_config_hash(),
        "Phobos=no keeps Units.Repair* out of the stock digest"
    );
}

/// The Phobos weapon combat keys enter the simulation digest only when set
/// and only while Phobos plays; leaving them at their constructor values or
/// turning Phobos off keeps the digest unchanged.
#[test]
fn simulation_config_hash_covers_weapon_combat_keys_only_when_phobos_plays() {
    let make = |general: &str, gun: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n{general}[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n\
             [GUN]\nDamage=1\n{gun}"
        )))
        .expect("weapon combat rules")
    };
    let base = make("", "");
    let base_hash = base.simulation_config_hash();
    use crate::rules::ini_value::PartialIntPair as Pair;

    let mut global_rof = base.clone();
    global_rof.general.rof_random_delay = Pair::single(5);
    let mut global_ignore = base.clone();
    global_ignore.phobos_globals.ambient_damage_ignore_target = true;
    let mut weapon_rof = base.clone();
    weapon_rof
        .weapon_mut_for_test("GUN")
        .unwrap()
        .rof_random_delay = Some(Pair::single(5));
    let mut weapon_disk = base.clone();
    weapon_disk
        .weapon_mut_for_test("GUN")
        .unwrap()
        .phobos_disk_laser_radius = 320.0;
    let mut weapon_disable = base.clone();
    weapon_disable
        .weapon_mut_for_test("GUN")
        .unwrap()
        .phobos_bolt_disable = [true, false, false];
    let mut weapon_arcs = base.clone();
    weapon_arcs
        .weapon_mut_for_test("GUN")
        .unwrap()
        .phobos_bolt_arcs = 12;
    let mut weapon_warhead = base.clone();
    weapon_warhead
        .weapon_mut_for_test("GUN")
        .unwrap()
        .phobos_ambient_damage_warhead = Some("WH".to_owned());
    let mut weapon_ignore = base.clone();
    weapon_ignore
        .weapon_mut_for_test("GUN")
        .unwrap()
        .phobos_ambient_damage_ignore_target = Some(true);
    for (label, rules) in [
        ("ROF global", &global_rof),
        ("ambient ignore global", &global_ignore),
        ("ROF weapon", &weapon_rof),
        ("disk radius", &weapon_disk),
        ("bolt disable", &weapon_disable),
        ("bolt arcs", &weapon_arcs),
        ("ambient warhead", &weapon_warhead),
        ("ambient ignore weapon", &weapon_ignore),
    ] {
        assert_ne!(
            base_hash,
            rules.simulation_config_hash(),
            "{label} must change the simulation config hash under Phobos"
        );
    }

    let mut off_base = base.clone();
    off_base.set_phobos_for_test(false);
    let off_hash = off_base.simulation_config_hash();
    for (label, rules) in [
        ("ROF global", &global_rof),
        ("ambient ignore global", &global_ignore),
        ("ROF weapon", &weapon_rof),
        ("disk radius", &weapon_disk),
        ("bolt disable", &weapon_disable),
        ("bolt arcs", &weapon_arcs),
        ("ambient warhead", &weapon_warhead),
        ("ambient ignore weapon", &weapon_ignore),
    ] {
        let mut rules = (*rules).clone();
        rules.set_phobos_for_test(false);
        assert_eq!(
            off_hash,
            rules.simulation_config_hash(),
            "{label} stays out of the stock digest with Phobos off"
        );
    }

    let mut mutated = base.clone();
    {
        let gun = mutated.weapon_mut_for_test("GUN").unwrap();
        gun.rof_random_delay = Some(Pair::single(5));
        gun.phobos_disk_laser_radius = 320.0;
        gun.phobos_bolt_disable = [true; 3];
        gun.phobos_bolt_arcs = 12;
        gun.phobos_ambient_damage_warhead = Some("WH".to_owned());
        gun.phobos_ambient_damage_ignore_target = Some(true);
    }
    mutated.general.rof_random_delay = Pair::single(5);
    mutated.phobos_globals.ambient_damage_ignore_target = true;
    mutated.set_phobos_for_test(false);
    assert_eq!(
        off_hash,
        mutated.simulation_config_hash(),
        "every new weapon combat field stays out of the stock digest with Phobos off"
    );
}
