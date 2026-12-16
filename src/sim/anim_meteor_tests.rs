//! Original Execute58, numeric meteor flight, and AnimAI ore controls.
use super::*;
use crate::map::resolved_terrain::{test_flat_cell, test_grid};
use crate::map::waypoints::Waypoint;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::anim_class::spawn::trigger_meteor_shower;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::rng::SimRng;
use crate::sim::world::retain_process_state_for_load;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
use crate::util::sha256::sha256_hex;
use serde_json::Value;
use std::collections::HashMap;

pub(in crate::sim) fn formed_rules(extra: &str) -> RuleSet {
    formed_rules_with_ini(FORMED_RULES_INI, extra)
}

const FORMED_RULES_INI: &str = "[Animations]\n0=METSMALL\n1=METLARGE\n2=CHILD\n3=EXPLODE\n4=WAKE\n5=SPLASH1\n6=SPLASH2\n[General]\nWake=WAKE\n[CombatDamage]\nSplashList=SPLASH1,SPLASH2\n[Warheads]\n0=HE\n[HE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nCellSpread=0\n[Clear]\nBuildable=yes\n";

const FORMED_ART_BASE: &str = "[METSMALL]\nIsMeteor=yes\nMinZVel=-50\nMaxXYVel=100\nElasticity=0\n[METLARGE]\nIsMeteor=yes\nMinZVel=-50\nMaxXYVel=100\nElasticity=0\n[CHILD]\nStart=0\n[EXPLODE]\nStart=0\n[WAKE]\nStart=0\n[SPLASH1]\nStart=0\n[SPLASH2]\nStart=0\n";

fn formed_art_ini(extra: &str) -> IniFile {
    let mut art = IniFile::from_str(FORMED_ART_BASE);
    art.merge(&IniFile::from_str(extra));
    art
}

fn formed_art_registry(art: &IniFile) -> ArtRegistry {
    let mut registry = ArtRegistry::from_ini(art);
    for name in [
        "METSMALL", "METLARGE", "CHILD", "EXPLODE", "WAKE", "SPLASH1", "SPLASH2",
    ] {
        registry.bind_anim_frame_count_for_test(name, 16);
    }
    registry
}

pub(in crate::sim) fn formed_rules_with_ini(rules_text: &str, extra: &str) -> RuleSet {
    let ini = IniFile::from_str(rules_text);
    let art = formed_art_ini(extra);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_fixture(formed_art_registry(&art));
    rules
}

pub(in crate::sim) fn formed_sim(seed: u64, level: u8) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    let terrain = test_grid(128, 128, |x, y| {
        let mut c = test_flat_cell(x, y);
        c.level = level;
        c.allows_tiberium = true;
        //Declared passable Clear-land input, including the actual 89EA40 row.
        c.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        c.base_speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        c
    });
    terrain.shared_cell_dummy().set_level_slope(level as i8, 0);
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(128, 128));
    sim.session.set_map_width_for_test(128);
    sim.session.set_map_height_for_test(128);
    sim.session.set_binary_frame_for_test(1000);
    sim
}

fn assert_rng(sim: &Simulation, expected: &Value, when: &str) {
    assert_eq!(
        sha256_hex(sim.scenario_rng.native_state_hex().as_bytes()),
        expected[format!("rng_{when}_sha256")].as_str().unwrap()
    );
}

#[test]
fn original_meteor_shower_controls_preserve_signed_spread_and_interleaved_constructors() {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/trigger_meteor_shower.json");
    let rules = formed_rules("");
    let rows = corpus["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 18);
    for row in rows {
        let input = &row["input"];
        let expected = &row["expected"];
        let mut sim = formed_sim(input["seed"].as_u64().unwrap(), 2);
        let mut native = sim.scenario_rng.native_state_hex();
        for change in input["changes"].as_array().unwrap() {
            let index = change["index"].as_u64().unwrap() as usize;
            let bytes = (change["value"].as_u64().unwrap() as u32).to_le_bytes();
            let replacement: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            let offset = (12 + 4 * index) * 2;
            native.replace_range(offset..offset + 8, &replacement);
        }
        sim.scenario_rng = SimRng::from_native_state_hex_for_test(&native);
        let waypoint = input["waypoint"].as_u64().unwrap() as u32;
        sim.session.install_waypoints(&HashMap::from([(
            waypoint,
            Waypoint {
                index: waypoint,
                rx: input["cell"][0].as_i64().unwrap() as u16,
                ry: input["cell"][1].as_i64().unwrap() as u16,
            },
        )]));
        assert_rng(&sim, expected, "before");
        assert_eq!(
            trigger_meteor_shower(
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
                &rules,
                input["intensity"].as_i64().unwrap() as i32,
                waypoint as i32
            ),
            expected["result"] == 1
        );
        let actual:Vec<_>=sim.anims().map(|(_, anim)|serde_json::json!({"type":sim.interner.resolve(anim.type_id),"location":[anim.world_coord.x,anim.world_coord.y,anim.world_coord.z],"velocity_bits":anim.bounce.unwrap().velocity().map(|v|v.bits())})).collect();
        let pieces:Vec<_>=expected["pieces"].as_array().unwrap().iter().map(|p|serde_json::json!({"type":p["type"],"location":p["location"],"velocity_bits":p["velocity_bits"]})).collect();
        assert_eq!(actual, pieces, "{input}");
        assert_rng(&sim, expected, "after");
        assert!(
            sim.anims()
                .all(|(_, a)| a.draw_flags == 0x600 && !a.no_effects() && a.owner_house.is_none())
        );
        assert!(sim.voxel_anims().is_empty());
    }
}

#[test]
fn original_anim_ore_loop_keeps_direction_aliasing_density_and_constructor_refusals() {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/trigger_meteor_ore.json");
    let rows = corpus["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 14);
    let text = "[OverlayTypes]\n0=TIB01\n1=TIB02\n2=TIB03\n3=TIB04\n[TIB01]\nTiberium=yes\nLand=Clear\n[TIB02]\nTiberium=yes\nLand=Clear\n[TIB03]\nTiberium=yes\nLand=Clear\n[TIB04]\nTiberium=yes\nLand=Clear\n[Clear]\nTrack=100%\n";
    let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&IniFile::from_str(&format!(
        "{text}\n[Tiberiums]\n0=Riparius\n[Riparius]\nImage=1\nValue=25\n"
    )));
    let registry = OverlayTypeRegistry::from_ini(&ini, None);
    let mut rules = formed_rules("");
    rules.tiberium_types = crate::rules::tiberium_type::TiberiumTypeRegistry::from_ini(&ini);
    for row in rows {
        let input = &row["input"];
        let expected = &row["expected"];
        let mut sim = formed_sim(input["seed"].as_u64().unwrap(), 0);
        sim.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(0));
        let mut config = rules.art().anim_runtime_config("METSMALL").unwrap().clone();
        config.tiberium_spread_radius = input["radius"].as_i64().unwrap() as i32;
        config.is_tiberium = input["ore"].as_bool().unwrap();
        config.tiberium_spawn_type = input["spawn"]
            .as_bool()
            .unwrap()
            .then(|| "TIB01".to_string());
        if input["refused"] == true {
            for y in 36..45 {
                for x in 36..45 {
                    sim.substrate.raw_cell_occupation.mark_ground(x, y, 0x40);
                }
            }
        }
        let mut position = glam::IVec3::from_array(std::array::from_fn(|i| {
            input["coord"][i].as_i64().unwrap() as i32
        }));
        if input["above"] == true {
            position.z = BRIDGE_DECK_HEIGHT_LEPTONS;
        }
        assert_rng(&sim, expected, "before");
        assert!(
            !sim.anim_bounce_landing(
                0,
                &config,
                &rules,
                Some(&registry),
                position,
                &mut FrameEffects::empty()
            )
            .unwrap()
        );
        assert_rng(&sim, expected, "after");
        for cell in expected["cells"].as_array().unwrap() {
            let x = cell["cell"][0].as_u64().unwrap() as u16;
            let y = cell["cell"][1].as_u64().unwrap() as u16;
            let actual = sim.map.overlay_grid.as_ref().unwrap().cell(x, y);
            let overlay = cell["overlay"].as_i64().unwrap();
            assert_eq!(
                actual.overlay_id,
                (overlay >= 0).then_some(overlay as u16),
                "{input} at{x},{y}"
            );
            assert_eq!(
                actual.overlay_data,
                cell["density"].as_u64().unwrap() as u8,
                "{input} at{x},{y}"
            );
        }
        //Every native allocation spends an Abstract identity even if Mark
        //refuses; no child animations or other allocations exist in this case.
        assert_eq!(
            native_identity_cursor(sim.native_unique_ids.as_ref()).unwrap_or(0),
            expected["construct"].as_array().unwrap().len() as u32
        );
        assert!(sim.anims().next().is_none());
    }
}

#[test]
fn meteor_landing_runs_children_without_expire_and_uses_last_water_splash() {
    let rules = formed_rules("[METSMALL]\nIsMeteor=yes\nSpawns=CHILD\nSpawnCount=3\n");
    let mut sim = formed_sim(31, 0);
    let config = rules.art().anim_runtime_config("METSMALL").unwrap();
    let before = sim.scenario_rng.clone();
    let mut expected = before.clone();
    let count = expected
        .next_range_i32_inclusive(0, 3)
        .wrapping_add(expected.next_range_i32_inclusive(0, 3));
    assert!(count > 0);
    assert_eq!(config.spawns.as_deref(), Some("CHILD"));
    assert_eq!(config.spawn_count, 3);
    assert!(
        !sim.anim_bounce_landing(
            0,
            config,
            &rules,
            None,
            glam::IVec3::new(10368, 10368, 0),
            &mut FrameEffects::empty()
        )
        .unwrap()
    );
    assert_eq!(sim.anims().count(), count as usize);
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        expected.native_state_hex()
    );
    let mut water = formed_sim(31, 0);
    water
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = 2;
    assert!(
        !water
            .anim_bounce_landing(
                0,
                config,
                &rules,
                None,
                glam::IVec3::new(10368, 10368, 0),
                &mut FrameEffects::empty()
            )
            .unwrap()
    );
    let anims: Vec<_> = water.anims().map(|(_, a)| a).collect();
    assert_eq!(anims.len(), 1);
    assert_eq!(water.interner.resolve(anims[0].type_id), "SPLASH2");
    assert_eq!(anims[0].world_coord.z, 3);
    assert_eq!(
        water.scenario_rng.native_state_hex(),
        before.native_state_hex()
    );
}

#[test]
fn kratos_water_landing_spawns_custom_owned_wake_and_splash_even_for_meteor() {
    let rules_ini = IniFile::from_str(FORMED_RULES_INI);
    let art_ini = formed_art_ini(
        "[METSMALL]\nIsMeteor=yes\nWakeAnimOnWater=SPLASH1\nExpireAnimOnWater=CHILD\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    assert!(!rules.kratos(), "the keys are not Rules-layer keys");
    assert!(
        rules.kratos_with_art_ini(&art_ini),
        "the ART water keys turn Kratos on"
    );
    rules.install_art_data(formed_art_registry(&art_ini));
    assert!(rules.kratos(), "the ART water keys turn Kratos on");
    let config = rules.art().anim_runtime_config("METSMALL").unwrap();
    assert_eq!(config.kratos_wake_anim_on_water.as_deref(), Some("SPLASH1"));
    assert_eq!(config.kratos_expire_anim_on_water.as_deref(), Some("CHILD"));

    let mut water = formed_sim(31, 0);
    water
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = 2;
    let owner = water.interner.intern("Americans");
    let before_ids: Vec<_> = water.anims().map(|(&id, _)| id).collect();
    assert!(water.spawn_named_anim(
        &rules,
        "METSMALL",
        AnimWorldCoord {
            x: 10368,
            y: 10368,
            z: 0,
        },
        0,
        0,
        0,
    ));
    let id = water
        .anims()
        .map(|(&id, _)| id)
        .find(|id| !before_ids.contains(id))
        .expect("the landing chunk spawned");
    water.substrate.set_anim_owner_house(id, owner);
    assert!(
        !water
            .anim_bounce_landing(
                id,
                config,
                &rules,
                None,
                glam::IVec3::new(10368, 10368, 0),
                &mut FrameEffects::empty()
            )
            .unwrap()
    );
    let anims: Vec<_> = water
        .anims()
        .filter(|&(anim_id, _)| *anim_id != id)
        .map(|(_, anim)| {
            (
                water.interner.resolve(anim.type_id).to_string(),
                anim.world_coord.z,
                anim.owner_house,
            )
        })
        .collect();
    assert_eq!(
        anims,
        vec![
            ("SPLASH1".to_string(), 0, Some(owner)),
            ("CHILD".to_string(), 3, Some(owner)),
        ],
        "Kratos plays its wake even for a meteor and owns both anims"
    );
}

fn kratos_water_damage_rules(general_extra: &str, combat_extra: &str, extra_art: &str) -> RuleSet {
    let base = FORMED_RULES_INI
        .replace(
            "[General]\nWake=WAKE\n",
            &format!("[General]\nWake=WAKE\nKratos=yes\n{general_extra}"),
        )
        .replace(
            "[CombatDamage]\nSplashList=SPLASH1,SPLASH2\n",
            &format!("[CombatDamage]\nSplashList=SPLASH1,SPLASH2\n{combat_extra}"),
        );
    let rules_text = format!(
        "{base}[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\n\
         Armor=heavy\nSpeed=4\nSight=8\nCost=1\n"
    );
    formed_rules_with_ini(&rules_text, extra_art)
}

fn kratos_water_weapon_rules(extra_art: &str) -> RuleSet {
    let base = FORMED_RULES_INI
        .replace(
            "[General]\nWake=WAKE\n",
            "[General]\nWake=WAKE\nKratos=yes\n",
        )
        .replace(
            "[Warheads]\n0=HE\n",
            "[Warheads]\n0=HE\n1=ZERO\n[ZERO]\n\
             Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\nCellSpread=0\n",
        );
    let rules_text = format!(
        "{base}[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\n\
         Armor=heavy\nSpeed=4\nSight=8\nCost=1\nPrimary=KR_BIG\n\
         [Projectiles]\n0=INVIS\n[INVIS]\nInviso=yes\nAA=yes\nAG=yes\n\
         [KR_BIG]\nDamage=125\nProjectile=INVIS\nWarhead=HE\n"
    );
    formed_rules_with_ini(&rules_text, extra_art)
}

fn water_landing_damage(rules: &RuleSet) -> (i32, i32) {
    let mut water = crate::sim::arena_fixture::rival_arena_with_size(rules, 31, 64);
    water
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = 2;
    let target = water
        .spawn_object("MTNK", "Americans", 40, 40, 0, rules)
        .expect("the target tank spawns");
    let before = water
        .substrate
        .entities
        .get_with_hot(target)
        .expect("the target exists")
        .1
        .health()
        .current();
    let config = rules.art().anim_runtime_config("METSMALL").unwrap();
    let owner = water.interner.intern("Americans");
    let before_ids: Vec<_> = water.anims().map(|(&id, _)| id).collect();
    assert!(water.spawn_named_anim(
        rules,
        "METSMALL",
        AnimWorldCoord {
            x: 10368,
            y: 10368,
            z: 0,
        },
        0,
        0,
        0,
    ));
    let anim_id = water
        .anims()
        .map(|(&id, _)| id)
        .find(|id| !before_ids.contains(id))
        .expect("the landing chunk spawned");
    water.substrate.set_anim_owner_house(anim_id, owner);
    // The direct landing call bypasses the meteor flight, whose random launch
    // point would otherwise place the Kratos area damage away from the target.
    if let Some(anim) = water.substrate.anims.get_mut(anim_id) {
        anim.bounce = None;
        anim.world_coord = AnimWorldCoord {
            x: 10368,
            y: 10368,
            z: 0,
        };
    }
    water.session_mut_for_test().set_binary_frame_for_test(2);
    super::kratos_damage::kratos_anim_damage_pre_update(
        &water.substrate.entities,
        &mut water.substrate.anims,
        &water.session,
        anim_id,
        config,
    );
    assert!(
        !water
            .anim_bounce_landing(
                anim_id,
                config,
                rules,
                None,
                glam::IVec3::new(10368, 10368, 0),
                &mut FrameEffects::empty()
            )
            .unwrap()
    );
    let after = water
        .substrate
        .entities
        .get_with_hot(target)
        .map(|(_, hot)| hot.health().current())
        .unwrap_or(0);
    (before, after)
}

#[test]
fn kratos_water_landing_damages_the_landing_cell_target() {
    let rules =
        kratos_water_damage_rules("", "", "[METSMALL]\nIsMeteor=yes\nDamage=100\nWarhead=HE\n");
    assert!(rules.kratos());
    let (before, after) = water_landing_damage(&rules);
    assert!(
        after < before,
        "the landing damage hit the target: {before} -> {after}"
    );
}

#[test]
fn kratos_water_damage_switch_and_phobos_suppress_the_damage() {
    let disabled = kratos_water_damage_rules(
        "",
        "AllowDamageIfDebrisHitWater=no\n",
        "[METSMALL]\nIsMeteor=yes\nDamage=100\nWarhead=HE\n",
    );
    assert!(disabled.kratos());
    assert!(!disabled.combat_damage.allow_damage_if_debris_hit_water);
    let (before, after) = water_landing_damage(&disabled);
    assert_eq!(
        after, before,
        "AllowDamageIfDebrisHitWater=no keeps the target health"
    );

    let phobos = kratos_water_damage_rules(
        "Phobos=yes\n",
        "",
        "[METSMALL]\nIsMeteor=yes\nDamage=100\nWarhead=HE\n",
    );
    assert!(phobos.phobos());
    let (before, after) = water_landing_damage(&phobos);
    assert_eq!(
        after, before,
        "Phobos owns water debris behavior when enabled"
    );
}

#[test]
fn kratos_anim_weapon_damage_uses_weapon_warhead_and_allow_damage() {
    let rules = kratos_water_weapon_rules(
        "[METSMALL]\nIsMeteor=yes\nDamage=10\nWarhead=ZERO\n\
         Weapon=KR_BIG\nWeapon.AllowDamage=yes\n",
    );
    assert!(rules.kratos());
    assert_eq!(
        rules
            .art()
            .anim_runtime_config("METSMALL")
            .unwrap()
            .kratos_weapon
            .as_deref(),
        Some("KR_BIG")
    );
    let (before, after) = water_landing_damage(&rules);
    assert_eq!(
        before - after,
        125,
        "Weapon.AllowDamage=yes applies the weapon's damage through its warhead"
    );

    let rules_keep_anim_damage = kratos_water_weapon_rules(
        "[METSMALL]\nIsMeteor=yes\nDamage=10\nWarhead=ZERO\n\
         Weapon=KR_BIG\nWeapon.AllowDamage=no\n",
    );
    let (before, after) = water_landing_damage(&rules_keep_anim_damage);
    assert_eq!(
        before - after,
        10,
        "Damage comes from the anim, but the weapon warhead replaces the anim's ZERO warhead"
    );

    let rules_missing = kratos_water_weapon_rules(
        "[METSMALL]\nIsMeteor=yes\nDamage=10\nWarhead=HE\n\
         Weapon=NO_SUCH_WEAPON\nWeapon.AllowDamage=yes\n",
    );
    let (before, after) = water_landing_damage(&rules_missing);
    assert_eq!(
        after, before,
        "an unresolved Weapon= returns without falling back to the anim's warhead"
    );
}

#[test]
fn kratos_anim_warhead_play_anim_spawns_the_selected_detonation_anim() {
    let base = FORMED_RULES_INI
        .replace(
            "[General]\nWake=WAKE\n",
            "[General]\nWake=WAKE\nKratos=yes\n",
        )
        .replace("[HE]\nVerses=", "[HE]\nAnimList=CHILD\nVerses=");
    let rules = formed_rules_with_ini(
        &format!(
            "{base}[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\n\
             Armor=heavy\nSpeed=4\nSight=8\nCost=1\n"
        ),
        "[METSMALL]\nIsMeteor=yes\nExpireAnim=EXPLODE\nDamage=1\nWarhead=HE\n\
         Warhead.PlayAnim=yes\n",
    );
    assert!(rules.kratos());
    let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    let owner = world.interner.intern("Americans");
    let config = rules.art().anim_runtime_config("METSMALL").unwrap();
    let before_ids: Vec<_> = world.anims().map(|(&id, _)| id).collect();
    assert!(world.spawn_named_anim(
        &rules,
        "METSMALL",
        AnimWorldCoord {
            x: 10368,
            y: 10368,
            z: 0,
        },
        0,
        0,
        0,
    ));
    let anim_id = world
        .anims()
        .map(|(&id, _)| id)
        .find(|id| !before_ids.contains(id))
        .expect("the landing chunk spawned");
    world.substrate.set_anim_owner_house(anim_id, owner);
    world.session_mut_for_test().set_binary_frame_for_test(2);
    super::kratos_damage::kratos_anim_damage_pre_update(
        &world.substrate.entities,
        &mut world.substrate.anims,
        &world.session,
        anim_id,
        config,
    );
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
    let anims: Vec<_> = world
        .anims()
        .map(|(_, anim)| {
            (
                world.interner.resolve(anim.type_id).to_string(),
                anim.owner_house,
            )
        })
        .collect();
    assert!(
        anims.contains(&("EXPLODE".to_string(), Some(owner))),
        "the Kratos ExpireAnim keeps the landing owner: {anims:?}"
    );
    assert!(
        anims.contains(&("CHILD".to_string(), None)),
        "Warhead.PlayAnim constructs AnimList's selected anim without an owner: {anims:?}"
    );
}

#[test]
fn kratos_only_warhead_anim_gets_owner_and_creator_through_detonation() {
    let base = FORMED_RULES_INI
        .replace(
            "[General]\nWake=WAKE\n",
            "[General]\nWake=WAKE\nKratos=yes\n",
        )
        .replace("[HE]\nVerses=", "[HE]\nAnimList=METSMALL\nVerses=");
    let rules = formed_rules_with_ini(
        &format!(
            "{base}[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\n\
             Armor=heavy\nSpeed=4\nSight=8\nCost=1\n"
        ),
        "[METSMALL]\nIsMeteor=yes\nDamage=100\nWarhead=HE\n\
         WakeAnimOnWater=SPLASH1\nExpireAnimOnWater=CHILD\n",
    );
    assert!(rules.kratos());
    assert!(!rules.phobos());

    let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    world
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = 2;
    let owner = world.interner.intern("Americans");
    let target = world
        .spawn_object("MTNK", "Americans", 40, 40, 0, &rules)
        .expect("the target tank spawns");
    let source = world
        .spawn_object("MTNK", "Americans", 39, 40, 0, &rules)
        .expect("the firing tank spawns");
    let warhead_ref = world.interner.intern("HE");
    let detonation = crate::sim::projectile::ProjectileDetonation {
        projectile_id: u64::MAX,
        source_id: source,
        target: crate::sim::projectile::ProjectileTarget::Entity(target),
        impact: crate::sim::projectile::ProjectileCoord::new(10368, 10368, 0),
        payload: crate::sim::projectile::ProjectilePayload::new(100, warhead_ref, None, false),
        reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
    };
    world.commit_logic_projectile_detonations(
        &rules,
        None,
        &[detonation],
        &mut FrameEffects::empty(),
    );
    let anim_id = world
        .anims()
        .find(|(_, anim)| world.interner.resolve(anim.type_id) == "METSMALL")
        .map(|(&id, _)| id)
        .expect("the warhead AnimList spawned its meteor anim");
    let (anim_owner, anim_creater) = world
        .anim(anim_id)
        .map(|anim| (anim.owner_house, anim.kratos_creator))
        .expect("the spawned anim exists");
    assert_eq!(
        anim_owner,
        Some(owner),
        "Kratos 0x469C46 copies the bullet source house to the new anim"
    );
    assert_eq!(
        anim_creater,
        Some(source),
        "Kratos 0x469C46 stores the live firing entity as pCreater"
    );

    let target_health = |world: &Simulation| {
        world
            .substrate
            .entities
            .get_with_hot(target)
            .map(|(_, hot)| hot.health().current())
            .unwrap_or(0)
    };
    let before_landing = target_health(&world);
    let config = rules.art().anim_runtime_config("METSMALL").unwrap();
    // The direct landing call bypasses the meteor flight, whose random launch
    // point would otherwise place the Kratos area damage away from the target.
    if let Some(anim) = world.substrate.anims.get_mut(anim_id) {
        anim.bounce = None;
        anim.world_coord = AnimWorldCoord {
            x: 10368,
            y: 10368,
            z: 0,
        };
    }
    world.session_mut_for_test().set_binary_frame_for_test(2);
    super::kratos_damage::kratos_anim_damage_pre_update(
        &world.substrate.entities,
        &mut world.substrate.anims,
        &world.session,
        anim_id,
        config,
    );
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
    assert!(
        target_health(&world) < before_landing,
        "the detonation-created meteor keeps its owner and creator through the water landing damage"
    );
    let water_owners: Vec<_> = world
        .anims()
        .filter(|(_, anim)| matches!(world.interner.resolve(anim.type_id), "SPLASH1" | "CHILD"))
        .map(|(_, anim)| anim.owner_house)
        .collect();
    assert_eq!(water_owners, vec![Some(owner), Some(owner)]);
}

#[test]
fn kratos_stopped_chunk_keeps_its_owner_for_water_damage_and_anims() {
    use crate::sim::bounce::BounceState;
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

    let rules = kratos_water_damage_rules(
        "",
        "",
        "[METSMALL]\nIsMeteor=yes\nBouncer=yes\nDamage=100\nWarhead=HE\n",
    );
    let mut water = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    water
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = 2;
    let target = water
        .spawn_object("MTNK", "Americans", 40, 40, 0, &rules)
        .expect("the target tank spawns");
    let before = water
        .substrate
        .entities
        .get_with_hot(target)
        .expect("the target exists")
        .1
        .health()
        .current();
    let before_ids: Vec<_> = water.anims().map(|(&id, _)| id).collect();
    let location = AnimWorldCoord {
        x: 10368,
        y: 10368,
        z: 0,
    };
    assert!(water.spawn_named_anim(&rules, "METSMALL", location, 0, 0, 0));
    let id = water
        .anims()
        .map(|(&id, _)| id)
        .find(|id| !before_ids.contains(id))
        .expect("the bouncer chunk spawned");
    let owner = water.interner.intern("Americans");
    water.substrate.set_anim_owner_house(id, owner);
    let f32_bits = |value: f32| NativeF32Bits::from_bits(value.to_bits());
    let identity = f32_bits(1.0);
    let zero = NativeF32Bits::POSITIVE_ZERO;
    // A motionless body at ground level takes the Stopped arm on this update,
    // which destroys the anim before the landing arm runs.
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
        let anim = water.substrate.anims.get_mut(id).expect("chunk exists");
        assert!(anim.bounce.is_some());
        anim.bounce = Some(body);
        anim.world_coord = location;
    }
    let overlays = rules.overlay_registry().clone();
    water
        .visit_anim(id, &rules, Some(&overlays), &mut FrameEffects::empty())
        .unwrap();
    let after = water
        .substrate
        .entities
        .get_with_hot(target)
        .map(|(_, hot)| hot.health().current())
        .unwrap_or(0);
    assert!(
        after < before,
        "the water landing dealt its damage: {before} -> {after}"
    );
    let spawned: Vec<_> = water
        .anims()
        .filter(|&(anim_id, _)| !before_ids.contains(anim_id) && *anim_id != id)
        .map(|(_, anim)| {
            (
                water.interner.resolve(anim.type_id).to_string(),
                anim.owner_house,
            )
        })
        .collect();
    assert_eq!(spawned.len(), 2, "wake and splash spawned: {spawned:?}");
    assert!(
        spawned.iter().all(|(_, house)| *house == Some(owner)),
        "the destroyed chunk's house survives into its water anims: {spawned:?}"
    );
}

#[test]
fn kratos_anim_damage_takeover_switch_suppresses_damage_but_keeps_water_anims() {
    let rules = kratos_water_damage_rules(
        "",
        "AllowAnimDamageTakeOverByKratos=no\n",
        "[METSMALL]\nIsMeteor=yes\nDamage=100\nWarhead=HE\n",
    );
    assert!(rules.kratos());
    assert!(!rules.combat_damage.allow_anim_damage_take_over_by_kratos);
    let (before, after) = water_landing_damage(&rules);
    assert_eq!(
        after, before,
        "AllowAnimDamageTakeOverByKratos=no suppresses Kratos' Explosion_Damage"
    );

    let mut water = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
    water
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = 2;
    let owner = water.interner.intern("Americans");
    let config = rules.art().anim_runtime_config("METSMALL").unwrap();
    let before_ids: Vec<_> = water.anims().map(|(&id, _)| id).collect();
    assert!(water.spawn_named_anim(
        &rules,
        "METSMALL",
        AnimWorldCoord {
            x: 10368,
            y: 10368,
            z: 0,
        },
        0,
        0,
        0,
    ));
    let anim_id = water
        .anims()
        .map(|(&id, _)| id)
        .find(|id| !before_ids.contains(id))
        .expect("the landing chunk spawned");
    water.substrate.set_anim_owner_house(anim_id, owner);
    assert!(
        !water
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
    let owners: Vec<_> = water
        .anims()
        .filter(|&(spawned_id, _)| *spawned_id != anim_id)
        .map(|(_, anim)| anim.owner_house)
        .collect();
    assert_eq!(
        owners,
        vec![Some(owner), Some(owner)],
        "Wake and splash still spawn owned when only the damage takeover is off"
    );
}

#[test]
fn retail_meteor_profiles_keep_missing_stock_images_explicit() {
    let Some((_, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let Some(mut fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    for name in [
        "METSMALL", "METLARGE", "METDEBRI", "CRYSTAL1", "CRYSTAL2", "CRYSTAL3", "CRYSTAL4",
    ] {
        let cfg = fixture.rules.art().anim_runtime_config(name).unwrap();
        let section = art.section_or_empty(name);
        assert_eq!(cfg.is_meteor, section.read_bool("IsMeteor", false));
        assert_eq!(cfg.is_tiberium, section.read_bool("IsTiberium", false));
        assert_eq!(cfg.spawn_count, section.read_int("SpawnCount", 0));
        assert_eq!(
            cfg.tiberium_spread_radius,
            section.read_int("TiberiumSpreadRadius", 0)
        );
        // Only a registered AnimType's ReadINI reads its ART references;
        // retail keeps METSMALL, METLARGE and METDEBRI as commented-out `;GEF`
        // [Animations] entries, so no AnimType holds their Spawns.
        let registered = fixture.rules.anim_type_names.contains(name);
        assert_eq!(
            cfg.spawns.as_deref(),
            section
                .read_name("Spawns", 0x80)
                .filter(|_| registered)
                .map(str::to_ascii_uppercase)
                .as_deref()
        );
    }
    assert!(
        fixture
            .rules
            .art()
            .anim_runtime_config("METSMALL")
            .unwrap()
            .is_meteor
    );
    for name in ["METSMALL", "METLARGE"] {
        fixture
            .rules
            .bind_scheduler_anim_assets(&[name.to_string()], &assets, "TEM", "TEMPERATE");
        assert_eq!(
            fixture
                .rules
                .art()
                .anim_runtime_config(name)
                .unwrap()
                .raw_shp_frame_count,
            Some(0),
            "native null image is a bound zero-frame result"
        );
    }
    // The bounded stock Battle install lacks these SHPs. Native loading keeps
    // null images; no substitute image or invented positive frame count is used.
    // Numeric/flight tests supply their own formed image profiles and bounds.
    let registry = fixture.rules.overlay_registry();
    let roots = crate::map::resolved_terrain::scheduler_anim_roots(&fixture.rules, &[]);
    for name in ["CRYSTAL1", "CRYSTAL2", "CRYSTAL3", "CRYSTAL4"] {
        let cfg = fixture.rules.art().anim_runtime_config(name).unwrap();
        if let Some(spawn) = cfg.tiberium_spawn_type.as_deref() {
            let id = registry.id_for_name(spawn).unwrap();
            if let Some(cell_anim) = registry.flags(id).unwrap().cell_anim.as_deref() {
                assert!(roots.contains(&cell_anim.to_ascii_uppercase()));
            }
        }
    }
}

#[test]
fn meteor_flight_restores_native_rng_prior_and_cleans_up() {
    let rules = formed_rules(
        "[METSMALL]\nIsMeteor=yes\nMinZVel=-50\nMaxXYVel=100\nElasticity=0\nSpawns=CHILD\nSpawnCount=3\n[METLARGE]\nIsMeteor=yes\nMinZVel=-50\nMaxXYVel=100\nElasticity=0\nSpawns=CHILD\nSpawnCount=3\n",
    );
    let mut sim = formed_sim(31, 2);
    sim.session.install_waypoints(&HashMap::from([(
        7,
        Waypoint {
            index: 7,
            rx: 40,
            ry: 40,
        },
    )]));
    assert!(trigger_meteor_shower(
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
        &rules,
        0,
        7
    ));
    let ids: Vec<_> = sim.anims().map(|(&id, _)| id).collect();
    assert!(!ids.is_empty());
    sim.visit_anim(ids[0], &rules, None, &mut FrameEffects::empty())
        .unwrap();
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&sim, 17, 23, "meteor flight", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load_validated(&bytes, 17, 23, "")
        .unwrap()
        .sim;
    //Terrain is an asset-derived resource skipped by Simulation's snapshot.
    //This flight has not mutated the formed template; bind that same resource
    //before comparing hashes or continuing its ground queries after loading.
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    restored.map.resolved_terrain = sim.map.resolved_terrain.clone();
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(
        sim.live_object_order_snapshot(),
        restored.live_object_order_snapshot()
    );
    assert_eq!(
        sim.anims().map(|(_, a)| a.clone()).collect::<Vec<_>>(),
        restored.anims().map(|(_, a)| a.clone()).collect::<Vec<_>>(),
        "restored meteor bodies"
    );
    //ScenarioLoad689470 ->post-read683560 resets the saved Scenario RNG to
    //Seed(0). Compare the continued flight to that native load prior, rather
    //than requiring the deliberately discarded pre-save cursor to survive.
    assert_eq!(
        restored.scenario_rng.native_state_hex(),
        SimRng::new(0).native_state_hex()
    );
    sim.scenario_rng = SimRng::new(0);
    assert_eq!(sim.state_hash(), restored.state_hash());
    let other_streams = [
        sim.main_rng.native_state_hex(),
        sim.mapgen_rng.native_state_hex(),
    ];
    for _ in 0..100 {
        for world in [&mut sim, &mut restored] {
            let session = &mut world.session;
            session.set_binary_frame_for_test(session.binary_frame().wrapping_add(1));
            for &id in &ids {
                world
                    .visit_anim(id, &rules, None, &mut FrameEffects::empty())
                    .unwrap();
            }
            world.flush_pending_delete();
        }
    }
    assert_eq!(sim.state_hash(), restored.state_hash());
    assert!(ids.iter().all(|&id| sim.anim(id).is_none()));
    assert_eq!(
        [
            sim.main_rng.native_state_hex(),
            sim.mapgen_rng.native_state_hex()
        ],
        other_streams
    );
}

#[test]
fn strict_and_tolerant_spawn_closures_bind_cycles_with_explicit_custom_images() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let cycle = "[METSMALL]\nImage=BEACON\nSpawns=METLARGE\n[METLARGE]\nImage=BEACON\nSpawns=CHILD\n[CHILD]\nImage=BEACON\nSpawns=METSMALL\n";
    let art = IniFile::from_str(cycle);
    // The ordered Rules processor reads the `Spawns=` cycle with the ART bodies.
    let mut rules = formed_rules(cycle);
    for strict in [true, false] {
        rules.install_art_fixture(ArtRegistry::from_ini(&art));
        let roots = vec!["METSMALL".to_string()];
        if strict {
            rules.bind_scheduler_anim_assets(&roots, &assets, "TEM", "TEMPERATE");
        } else {
            assert_eq!(
                rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE"),
                0
            );
        }
        let bound = rules.art().scheduler_anim_types();
        assert_eq!(bound.len(), 3);
        for name in ["METSMALL", "METLARGE", "CHILD"] {
            assert!(bound.contains(name));
            assert_eq!(
                rules
                    .art()
                    .anim_runtime_config(name)
                    .unwrap()
                    .raw_shp_frame_count,
                Some(10)
            );
        }
    }
    let ini = IniFile::from_str(
        "[Animations]\n0=CHILD\n[OverlayTypes]\n0=TIB01\n[TIB01]\nTiberium=yes\nCellAnim=CHILD\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    assert!(
        crate::map::resolved_terrain::scheduler_anim_roots(&rules, &[])
            .contains(&"CHILD".to_string())
    );
}
