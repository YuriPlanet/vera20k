//! Kratos animation damage through the production ART reader and runtime
//! hooks: rule defaults, timer gates, creator attribution, weapon override and
//! the ART-only switch.

use super::*;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::world::FrameEffects;

struct Scene {
    sim: Simulation,
    rules: RuleSet,
    firer: u64,
    target: u64,
    owner: crate::sim::intern::InternedId,
}

fn scene(anim_props: &str) -> Scene {
    let rules_ini = IniFile::from_str(&format!(
        "[General]\nKratos=yes\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=KRATWEAPON\n\
         [KRATWEAPON]\nDamage=25\nROF=10\nRange=5\nProjectile=INVISIBLE\nWarhead=KRATWH\n\
         [Warheads]\n0=KRATWH\n\
         [KRATWH]\nCellSpread=0\nPercentAtMax=1\n\
         [Animations]\n0=KRAT\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=KRATWEAPON\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n"
    ));
    let art_ini = IniFile::from_str(&format!("[KRAT]\nRate=450\nLoopCount=-1\n{anim_props}"));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("KRAT", 8);
    rules.install_art_fixture(art);

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    let owner = sim.entities().get(firer).expect("firer").owner();
    Scene {
        sim,
        rules,
        firer,
        target,
        owner,
    }
}

fn spawn_anim_at_target(scene: &mut Scene) -> AnimId {
    let position = crate::sim::movement::ground_pose::position_world_coord(
        &scene.sim.entities().get(scene.target).unwrap().position,
    );
    let type_id = scene.sim.intern("KRAT");
    scene
        .sim
        .spawn_anim_at_world(
            &scene.rules,
            AnimClassSpawnDescriptor {
                owner: Some(scene.firer),
                ..AnimClassSpawnDescriptor::new(
                    type_id,
                    (position.x / 256) as u16,
                    (position.y / 256) as u16,
                    crate::util::fixed_math::SimFixed::from_num(position.x % 256),
                    crate::util::fixed_math::SimFixed::from_num(position.y % 256),
                    position.z.div_euclid(256) as u8,
                )
            },
            AnimWorldCoord {
                x: position.x,
                y: position.y,
                z: position.z,
            },
        )
        .expect("kratos anim spawns")
}

fn health(scene: &Scene) -> i32 {
    scene
        .sim
        .entities()
        .health(scene.target)
        .expect("target health")
        .current()
}

fn anim_config(scene: &Scene) -> crate::rules::art_data::AnimTypeRuntimeConfig {
    scene
        .rules
        .art()
        .anim_runtime_config("KRAT")
        .expect("kratos anim config")
        .clone()
}

#[test]
fn kratos_anim_rules_and_defaults_parse() {
    let defaults = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    assert!(defaults.combat_damage.allow_anim_damage_take_over_by_kratos);
    assert!(defaults.combat_damage.allow_damage_if_debris_hit_water);

    let disabled = RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nAllowAnimDamageTakeOverByKratos=no\nAllowDamageIfDebrisHitWater=no\n",
    ))
    .unwrap();
    assert!(!disabled.combat_damage.allow_anim_damage_take_over_by_kratos);
    assert!(!disabled.combat_damage.allow_damage_if_debris_hit_water);

    let scene = scene(
        "Damage=20\nWarhead=KRATWH\nDamage.Delay=4\nDamage.InitDelay=1\nDamage.KillByCreater=yes\n\
         Warhead.PlayAnim=yes\nWeapon=KRATWEAPON\nWeapon.AllowDamage=yes\n",
    );
    let config = anim_config(&scene);
    assert_eq!(f64::from_bits(config.damage.bits()), 20.0);
    assert_eq!(config.kratos_damage_delay, 4);
    assert_eq!(config.kratos_damage_init_delay, 1);
    assert!(config.kratos_damage_kill_by_creater);
    assert!(config.kratos_warhead_play_anim);
    assert_eq!(config.kratos_weapon.as_deref(), Some("KRATWEAPON"));
    assert!(config.kratos_weapon_allow_damage);
}

#[test]
fn kratos_anim_art_keys_turn_the_switch_on_unless_disabled() {
    let art_ini = IniFile::from_str("[KRAT]\nDamage=1\nDamage.KillByCreater=yes\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[Animations]\n0=KRAT\n"),
        &art_ini,
    )
    .unwrap();
    assert!(!rules.kratos(), "the key is not a Rules-layer key");
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    assert!(rules.kratos(), "the ART-only key turns Kratos on");

    let mut off = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[General]\nKratos=no\n[Animations]\n0=KRAT\n"),
        &art_ini,
    )
    .unwrap();
    off.install_art_data(ArtRegistry::from_ini(&art_ini));
    assert!(!off.kratos(), "[General] Kratos=no keeps it off");
}

#[test]
fn kratos_warhead_damage_waits_for_init_delay_then_restarts_after_delay() {
    let mut scene = scene(
        "Damage=10\nWarhead=KRATWH\nDamage.Delay=2\nDamage.InitDelay=1\nDamage.KillByCreater=yes\n",
    );
    let config = anim_config(&scene);
    let anim = spawn_anim_at_target(&mut scene);
    scene.sim.kratos_anim_damage_pre_update(anim, &config);
    assert_eq!(
        scene.sim.anim(anim).unwrap().kratos_creator,
        Some(scene.firer)
    );

    let mut effects = FrameEffects::empty();
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        false,
        None,
        &mut effects,
    );
    assert_eq!(health(&scene), 500, "not due before InitDelay=1");

    scene
        .sim
        .session_mut_for_test()
        .set_binary_frame_for_test(1);
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        false,
        None,
        &mut effects,
    );
    assert_eq!(health(&scene), 490, "Warhead arm deals anim Damage");

    scene
        .sim
        .session_mut_for_test()
        .set_binary_frame_for_test(2);
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        false,
        None,
        &mut effects,
    );
    assert_eq!(
        health(&scene),
        490,
        "Damage.Delay=2 keeps the next pulse waiting"
    );

    scene
        .sim
        .session_mut_for_test()
        .set_binary_frame_for_test(3);
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        false,
        None,
        &mut effects,
    );
    assert_eq!(health(&scene), 480);
}

#[test]
fn kratos_kill_by_creater_controls_creator_attribution() {
    let mut yes = scene("Damage=10\nDamage.KillByCreater=yes\n");
    let yes_config = anim_config(&yes);
    let anim = spawn_anim_at_target(&mut yes);
    yes.sim.kratos_anim_damage_pre_update(anim, &yes_config);
    assert_eq!(yes.sim.anim(anim).unwrap().kratos_creator, Some(yes.firer));
    yes.sim
        .entities_mut_for_test()
        .health_mut_for_test(yes.firer)
        .unwrap()
        .set_for_test(0);
    yes.sim.kratos_anim_damage_pre_update(anim, &yes_config);
    let stored = yes.sim.anim(anim).unwrap();
    assert_eq!(stored.kratos_creator, None, "dead creator is cleared");
    assert!(stored.kratos_creator_dead);

    let mut no = scene("Damage=10\nDamage.KillByCreater=no\n");
    let no_config = anim_config(&no);
    let anim = spawn_anim_at_target(&mut no);
    no.sim.kratos_anim_damage_pre_update(anim, &no_config);
    let stored = no.sim.anim(anim).unwrap();
    assert_eq!(
        stored.kratos_creator, None,
        "KillByCreater=no has no creator"
    );
    assert!(stored.kratos_creator_dead);
}

#[test]
fn kratos_weapon_arm_uses_weapon_damage_and_restarts_delay() {
    let mut scene = scene(
        "Damage=3\nWarhead=KRATWH\nWeapon=KRATWEAPON\nWeapon.AllowDamage=yes\nDamage.Delay=3\n\
         Damage.InitDelay=0\nDamage.KillByCreater=yes\n",
    );
    let config = anim_config(&scene);
    assert_eq!(config.kratos_weapon.as_deref(), Some("KRATWEAPON"));
    let weapon = scene.rules.weapon("KRATWEAPON").expect("weapon");
    assert_eq!(weapon.damage, 25);
    assert!(weapon.projectile.is_some());
    let anim = spawn_anim_at_target(&mut scene);
    scene.sim.kratos_anim_damage_pre_update(anim, &config);
    let mut effects = FrameEffects::empty();
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        false,
        None,
        &mut effects,
    );
    assert_eq!(
        health(&scene),
        475,
        "Weapon.AllowDamage uses weapon Damage=25"
    );
    assert!(scene.sim.anim(anim).unwrap().kratos_damage_timer.duration() == 3);

    scene
        .sim
        .session_mut_for_test()
        .set_binary_frame_for_test(2);
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        false,
        None,
        &mut effects,
    );
    assert_eq!(health(&scene), 475, "timer still waiting at frame 2");
    scene
        .sim
        .session_mut_for_test()
        .set_binary_frame_for_test(3);
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        false,
        None,
        &mut effects,
    );
    assert_eq!(health(&scene), 450, "timer restarts with Damage.Delay=3");
}
