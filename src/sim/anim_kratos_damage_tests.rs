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
}

fn scene_with(anim_props: &str, general_extra: &str, combat_damage: &str) -> Scene {
    scene_with_warhead(anim_props, general_extra, combat_damage, "")
}

fn scene_with_warhead(
    anim_props: &str,
    general_extra: &str,
    combat_damage: &str,
    warhead_extra: &str,
) -> Scene {
    let rules_ini = IniFile::from_str(&format!(
        "[General]\nKratos=yes\n{general_extra}\
         [CombatDamage]\n{combat_damage}\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=KRATWEAPON\n\
         [KRATWEAPON]\nDamage=25\nROF=10\nRange=5\nProjectile=INVISIBLE\nWarhead=KRATWH\n\
         [Warheads]\n0=KRATWH\n\
         [KRATWH]\nCellSpread=0\nPercentAtMax=1\n{warhead_extra}\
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
    Scene {
        sim,
        rules,
        firer,
        target,
    }
}

fn scene(anim_props: &str) -> Scene {
    scene_with(anim_props, "", "")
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

fn pre_update(
    scene: &mut Scene,
    anim: AnimId,
    config: &crate::rules::art_data::AnimTypeRuntimeConfig,
) {
    super::kratos_damage::kratos_anim_damage_pre_update(
        &scene.sim.substrate.entities,
        &mut scene.sim.substrate.anims,
        &scene.sim.session,
        anim,
        config,
    );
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
    assert!(
        rules.kratos_with_art_ini(&art_ini),
        "the startup ART scan matches the registry decision"
    );
    let art = ArtRegistry::from_ini(&art_ini);
    assert_eq!(
        art.kratos_anim_damage_key(&rules.anim_type_names),
        Some(("KRAT", "Damage.KillByCreater")),
        "the log names the deciding AnimType section and key"
    );
    assert_eq!(
        ArtRegistry::kratos_anim_damage_key_in_ini(&art_ini, &rules.anim_type_names),
        Some(("KRAT", "Damage.KillByCreater"))
    );
    rules.install_art_data(art);
    assert!(rules.kratos(), "the ART-only key turns Kratos on");

    let mut off = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[General]\nKratos=no\n[Animations]\n0=KRAT\n"),
        &art_ini,
    )
    .unwrap();
    assert!(!off.kratos_with_art_ini(&art_ini));
    off.install_art_data(ArtRegistry::from_ini(&art_ini));
    assert!(!off.kratos(), "[General] Kratos=no keeps it off");

    let unrelated = IniFile::from_str("[KRAT]\nRate=450\n[NOT_AN_ANIM]\nWeapon.AllowDamage=yes\n");
    let mut unrelated_rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[Animations]\n0=KRAT\n"),
        &unrelated,
    )
    .unwrap();
    let unrelated_art = ArtRegistry::from_ini(&unrelated);
    assert_eq!(
        unrelated_art.kratos_anim_damage_key(&unrelated_rules.anim_type_names),
        None
    );
    assert!(!unrelated_rules.kratos_with_art_ini(&unrelated));
    unrelated_rules.install_art_data(unrelated_art);
    assert!(
        !unrelated_rules.kratos(),
        "a non-AnimType ART section does not turn Kratos on"
    );
}

#[test]
fn kratos_warhead_damage_waits_for_init_delay_then_restarts_after_delay() {
    let mut scene = scene(
        "Damage=10\nWarhead=KRATWH\nDamage.Delay=2\nDamage.InitDelay=1\nDamage.KillByCreater=yes\n",
    );
    let config = anim_config(&scene);
    let anim = spawn_anim_at_target(&mut scene);
    pre_update(&mut scene, anim, &config);
    let stored = scene.sim.anim(anim).unwrap();
    assert_eq!(
        stored.kratos_creator, None,
        "owner-only animation keeps no stored creator"
    );
    assert!(!stored.kratos_creator_dead, "the live owner is not dead");

    let mut effects = FrameEffects::empty();
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        false,
        None,
        &mut effects,
        None,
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
        None,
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
        None,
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
        None,
    );
    assert_eq!(health(&scene), 480);
}

#[test]
fn kratos_kill_by_creater_controls_creator_attribution() {
    let mut yes = scene("Damage=10\nDamage.KillByCreater=yes\n");
    let yes_config = anim_config(&yes);
    let anim = spawn_anim_at_target(&mut yes);
    pre_update(&mut yes, anim, &yes_config);
    let stored = yes.sim.anim(anim).unwrap();
    assert_eq!(
        stored.kratos_creator, None,
        "Kratos's local pCreater never stores the owner as creator"
    );
    assert!(!stored.kratos_creator_dead, "the live owner is not dead");
    yes.sim
        .entities_mut_for_test()
        .health_mut_for_test(yes.firer)
        .unwrap()
        .set_for_test(0);
    pre_update(&mut yes, anim, &yes_config);
    let stored = yes.sim.anim(anim).unwrap();
    assert_eq!(stored.kratos_creator, None);
    assert!(stored.kratos_creator_dead, "the dead owner sets the latch");

    // A creator installed explicitly (`SetAnimCreater`, as the bullet hooks
    // do) stays attributed and clears once it dies.
    let mut explicit = scene("Damage=10\nDamage.KillByCreater=yes\n");
    let explicit_config = anim_config(&explicit);
    let explicit_anim = spawn_anim_at_target(&mut explicit);
    explicit
        .sim
        .substrate
        .set_anim_kratos_creator(explicit_anim, Some(explicit.firer));
    pre_update(&mut explicit, explicit_anim, &explicit_config);
    let stored = explicit.sim.anim(explicit_anim).unwrap();
    assert_eq!(stored.kratos_creator, Some(explicit.firer));
    assert!(!stored.kratos_creator_dead);
    explicit
        .sim
        .entities_mut_for_test()
        .health_mut_for_test(explicit.firer)
        .unwrap()
        .set_for_test(0);
    pre_update(&mut explicit, explicit_anim, &explicit_config);
    let stored = explicit.sim.anim(explicit_anim).unwrap();
    assert_eq!(stored.kratos_creator, None, "dead creator is cleared");
    assert!(stored.kratos_creator_dead);

    let mut no = scene("Damage=10\nDamage.KillByCreater=no\n");
    let no_config = anim_config(&no);
    let anim = spawn_anim_at_target(&mut no);
    pre_update(&mut no, anim, &no_config);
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
    pre_update(&mut scene, anim, &config);
    let mut effects = FrameEffects::empty();
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        false,
        None,
        &mut effects,
        None,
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
        None,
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
        None,
    );
    assert_eq!(health(&scene), 450, "timer restarts with Damage.Delay=3");
}

#[test]
fn kratos_frame_damage_runs_through_visit_anim_and_respects_takeover_switch() {
    let mut on = scene_with(
        "Damage=10\nWarhead=KRATWH\nDamage.InitDelay=0\nDamage.KillByCreater=yes\n",
        "",
        "",
    );
    let anim = spawn_anim_at_target(&mut on);
    let mut effects = FrameEffects::empty();
    on.sim
        .visit_anim(anim, &on.rules, None, &mut effects)
        .unwrap();
    assert!(on.sim.anim(anim).unwrap().kratos_damage_timer_started);
    on.sim.session_mut_for_test().set_binary_frame_for_test(2);
    on.sim
        .visit_anim(anim, &on.rules, None, &mut effects)
        .unwrap();
    assert_eq!(health(&on), 490, "the 0x424513 hook deals Kratos Damage");
    let stored = on.sim.anim(anim).unwrap();
    assert_eq!(
        stored.kratos_damage_timer.start_frame(),
        2,
        "the pulse restarts the Damage.Delay timer"
    );
    assert_eq!(stored.kratos_creator, None);

    let mut off = scene_with(
        "Damage=10\nWarhead=KRATWH\nDamage.InitDelay=0\n",
        "",
        "AllowAnimDamageTakeOverByKratos=no\nFlameDamage2=KRATWH\n",
    );
    assert!(off.rules.kratos());
    let anim = spawn_anim_at_target(&mut off);
    let before = health(&off);
    off.sim
        .visit_anim(anim, &off.rules, None, &mut effects)
        .unwrap();
    let after_first = health(&off);
    off.sim.session_mut_for_test().set_binary_frame_for_test(2);
    off.sim
        .visit_anim(anim, &off.rules, None, &mut effects)
        .unwrap();
    assert!(
        !off.sim.anim(anim).unwrap().kratos_damage_timer_started,
        "takeover off leaves the Kratos status unused"
    );
    assert_eq!(
        (before, after_first, health(&off)),
        (500, 500, 489),
        "stock animation damage starts from accumulator 1 and deals 11 with takeover off"
    );
}

#[test]
fn kratos_warhead_play_anim_uses_default_anim_constructor() {
    let mut scene = scene_with_warhead(
        "Damage=10\nWarhead=KRATWH\nWarhead.PlayAnim=yes\nDamage.InitDelay=0\n",
        "",
        "",
        "AnimList=KRAT\n",
    );
    let config = anim_config(&scene);
    let anim = spawn_anim_at_target(&mut scene);
    pre_update(&mut scene, anim, &config);
    let before: Vec<AnimId> = scene.sim.anims().map(|(id, _)| *id).collect();
    let mut effects = FrameEffects::empty();
    scene.sim.kratos_anim_damage(
        anim,
        &config,
        &scene.rules,
        false,
        true,
        None,
        &mut effects,
        None,
    );
    let spawned: Vec<_> = scene
        .sim
        .anims()
        .filter(|(id, _)| !before.contains(id))
        .map(|(_, anim)| anim)
        .collect();
    assert_eq!(spawned.len(), 1, "PlayWarheadAnim plays AnimList[0]");
    assert_eq!(spawned[0].draw_flags, 0x600);
    assert_eq!(spawned[0].z_adjust, 0);
    assert_eq!(
        spawned[0].owner_entity, None,
        "PlayWarheadAnim creates an unowned AnimClass"
    );
}

#[test]
fn kratos_water_landing_damage_is_disabled_when_phobos_is_active() {
    for (phobos, lands) in [(false, true), (true, false)] {
        let general = if phobos {
            "Wake=KRAT\nPhobos=yes\n"
        } else {
            "Wake=KRAT\n"
        };
        let mut scene = scene_with(
            "Damage=10\nWarhead=KRATWH\nDamage.InitDelay=0\nDamage.KillByCreater=yes\n",
            general,
            "",
        );
        assert_eq!(scene.rules.phobos(), phobos);
        assert!(scene.rules.kratos());
        let anim = spawn_anim_at_target(&mut scene);
        let mut effects = FrameEffects::empty();
        scene
            .sim
            .visit_anim(anim, &scene.rules, None, &mut effects)
            .unwrap();
        scene
            .sim
            .session_mut_for_test()
            .set_binary_frame_for_test(2);
        let position = crate::sim::movement::ground_pose::position_world_coord(
            &scene.sim.entities().get(scene.target).unwrap().position,
        );
        let (rx, ry) = (
            position.x.div_euclid(256) as u16,
            position.y.div_euclid(256) as u16,
        );
        scene
            .sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(rx, ry)
            .unwrap()
            .land_type = 2;
        let config = anim_config(&scene);
        let before = health(&scene);
        scene
            .sim
            .anim_bounce_landing(
                anim,
                &config,
                &scene.rules,
                None,
                glam::IVec3::new(position.x, position.y, position.z.wrapping_sub(1000)),
                &mut effects,
            )
            .unwrap();
        let expected = if lands { before - 10 } else { before };
        assert_eq!(health(&scene), expected, "phobos={phobos}");
    }
}

// ---- Phobos animation damage, weapon and parse regressions ----

struct PhobosScene {
    sim: Simulation,
    rules: RuleSet,
    firer: u64,
    target: u64,
}

fn phobos_scene(
    anim_props: &str,
    combat_damage: &str,
    rate: i32,
    frames: i32,
    warhead_props: &str,
) -> PhobosScene {
    phobos_scene_with_loop_count(anim_props, combat_damage, rate, frames, warhead_props, -1)
}

fn phobos_scene_with_loop_count(
    anim_props: &str,
    combat_damage: &str,
    rate: i32,
    frames: i32,
    warhead_props: &str,
    loop_count: i32,
) -> PhobosScene {
    phobos_scene_full(
        anim_props,
        combat_damage,
        rate,
        frames,
        warhead_props,
        loop_count,
        "",
        "AffectsAllies=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        999,
    )
}

#[allow(clippy::too_many_arguments)]
fn phobos_scene_full(
    anim_props: &str,
    combat_damage: &str,
    rate: i32,
    frames: i32,
    warhead_props: &str,
    loop_count: i32,
    general_extra: &str,
    wzap_warhead_props: &str,
    wzap_damage: i32,
) -> PhobosScene {
    let wzap_defaults = if wzap_warhead_props.contains("CellSpread=") {
        ""
    } else {
        "CellSpread=0\nPercentAtMax=1\n"
    };
    let rules_ini = IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n{general_extra}\
         [CombatDamage]\n{combat_damage}\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=WZAP\n\
         [WZAP]\nDamage={wzap_damage}\nROF=10\nRange=5\nProjectile=INVISIBLE\nWarhead=WZAPWH\n\
         [Warheads]\n0=KRATWH\n1=WZAPWH\n2=WANIM\n\
         [KRATWH]\nCellSpread=0\nPercentAtMax=1\n{warhead_props}\
         [WZAPWH]\n{wzap_defaults}{wzap_warhead_props}\
         [WANIM]\nCellSpread=0\nPercentAtMax=1\nAffectsAllies=yes\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [Animations]\n0=KRAT\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=WZAP\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n"
    ));
    let art_ini = IniFile::from_str(&format!(
        "[KRAT]\nRate={rate}\nLoopCount={loop_count}\n{anim_props}"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    assert!(rules.phobos(), "Phobos=yes enables the Phobos rules mode");
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("KRAT", frames);
    rules.install_art_fixture(art);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5048_0B05);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    PhobosScene {
        sim,
        rules,
        firer,
        target,
    }
}

fn phobos_spawn_anim_with_owner(scene: &mut PhobosScene, owner: Option<u64>) -> AnimId {
    let position = crate::sim::movement::ground_pose::position_world_coord(
        &scene.sim.entities().get(scene.target).unwrap().position,
    );
    let type_id = scene.sim.intern("KRAT");
    let anim = scene
        .sim
        .spawn_anim_at_world(
            &scene.rules,
            AnimClassSpawnDescriptor {
                owner: owner,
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
        .expect("phobos anim spawns");
    // The constructor's first AI visit just clears first_ai_guard.
    let mut effects = FrameEffects::empty();
    scene
        .sim
        .visit_anim(anim, &scene.rules, None, &mut effects)
        .unwrap();
    anim
}

fn phobos_spawn_anim_owned_by(scene: &mut PhobosScene, owner_is_target: bool) -> AnimId {
    let owner = if owner_is_target {
        scene.target
    } else {
        scene.firer
    };
    phobos_spawn_anim_with_owner(scene, Some(owner))
}

fn phobos_spawn_free_anim(scene: &mut PhobosScene) -> AnimId {
    phobos_spawn_anim_with_owner(scene, None)
}

fn phobos_visit_at(scene: &mut PhobosScene, anim: AnimId, frame: i32) {
    scene
        .sim
        .session_mut_for_test()
        .set_binary_frame_for_test(u32::try_from(frame).unwrap());
    let mut effects = FrameEffects::empty();
    scene
        .sim
        .visit_anim(anim, &scene.rules, None, &mut effects)
        .unwrap();
}

fn phobos_target_health(scene: &PhobosScene) -> i32 {
    scene
        .sim
        .entities()
        .health(scene.target)
        .expect("target health")
        .current()
}

fn phobos_set_house_firepower(
    scene: &mut PhobosScene,
    house: crate::sim::intern::InternedId,
    value: f64,
) {
    let mut general = scene.rules.general.clone();
    general.difficulty_rows[1].firepower = value;
    scene.sim.houses.get_mut(&house).unwrap().set_difficulty(
        crate::sim::house_state::HouseDifficulty::Normal,
        &general,
        crate::rules::ruleset::CountryDifficultyBiases::default(),
        crate::rules::rule_policy::RulePolicy::stock_campaign(),
        0,
        0,
    );
}

#[test]
fn phobos_anim_rules_defaults_and_parsing() {
    let defaults = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    assert!(!defaults.combat_damage.anim_damage_dealt_by_invoker);
    assert!(!defaults.combat_damage.anim_damage_apply_firepower_mult);

    let globals = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[CombatDamage]\nAnimDamage.DealtByInvoker=yes\nAnimDamage.ApplyFirepowerMult=yes\n",
    ))
    .unwrap();
    assert!(globals.combat_damage.anim_damage_dealt_by_invoker);
    assert!(globals.combat_damage.anim_damage_apply_firepower_mult);

    let scene = phobos_scene(
        "Weapon=WZAP\nLayer.UseObjectLayer=yes\nAttachedAnimPosition=centre\n\
         Damage.Delay=5\nDamage.DealtByInvoker=no\nDamage.ApplyOncePerLoop=yes\nDamage.ApplyFirepowerMult=no\n",
        "",
        900,
        8,
        "",
    );
    let config = scene
        .rules
        .art()
        .anim_runtime_config("KRAT")
        .expect("KRAT config");
    assert_eq!(config.phobos_weapon.as_deref(), Some("WZAP"));
    assert_eq!(config.phobos_layer_use_object_layer, Some(true));
    assert_eq!(
        config.phobos_attached_anim_position,
        crate::rules::art_data::AttachedAnimPosition::Center
    );
    assert_eq!(config.phobos_damage_delay, 5);
    assert_eq!(config.phobos_damage_dealt_by_invoker, Some(false));
    assert!(config.phobos_damage_apply_once_per_loop);
    assert_eq!(config.phobos_damage_apply_firepower_mult, Some(false));

    for (text, expected) in [
        (
            "default",
            crate::rules::art_data::AttachedAnimPosition::Default,
        ),
        (
            "GROUND",
            crate::rules::art_data::AttachedAnimPosition::Ground,
        ),
        (
            "Center",
            crate::rules::art_data::AttachedAnimPosition::Center,
        ),
        (
            "middle",
            crate::rules::art_data::AttachedAnimPosition::Default,
        ),
    ] {
        let art = IniFile::from_str(&format!("[KRAT]\nAttachedAnimPosition={text}\n"));
        let registry = ArtRegistry::from_ini(&art);
        let config = registry.anim_runtime_config("KRAT").expect("config");
        assert_eq!(config.phobos_attached_anim_position, expected, "{text}");
        assert_eq!(config.phobos_layer_use_object_layer, None);
        assert_eq!(config.phobos_damage_dealt_by_invoker, None);
        assert_eq!(config.phobos_damage_apply_firepower_mult, None);
        assert!(!config.phobos_damage_apply_once_per_loop);
    }

    let bare = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[Animations]\n0=KRAT\n"),
        &IniFile::from_str("[KRAT]\nWeapon=WZAP\nDamage.Delay=3\n"),
    )
    .unwrap();
    assert!(
        !bare.phobos(),
        "shared Ares/Kratos keys do not select Phobos by themselves"
    );
    let selected = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[Animations]\n0=KRAT\n"),
        &IniFile::from_str("[KRAT]\nLayer.UseObjectLayer=yes\n"),
    )
    .unwrap();
    assert!(selected.phobos(), "a Phobos-only ART key selects Phobos");
}

#[test]
fn phobos_damage_delay_is_in_animation_frames_and_firepower_caches_on_first_damage() {
    let mut scene = phobos_scene(
        "Damage=10\nDamage.Delay=3\nWarhead=KRATWH\n",
        "AnimDamage.DealtByInvoker=yes\nAnimDamage.ApplyFirepowerMult=yes\n",
        900,
        40,
        "",
    );
    let house = scene.sim.entities().get(scene.firer).unwrap().owner();
    phobos_set_house_firepower(&mut scene, house, 2.0);
    let anim = phobos_spawn_anim_owned_by(&mut scene, false);
    phobos_visit_at(&mut scene, anim, 1);
    assert_eq!(
        phobos_target_health(&scene),
        500,
        "frame 1 accumulates below delay 3"
    );
    phobos_visit_at(&mut scene, anim, 2);
    assert_eq!(
        phobos_target_health(&scene),
        480,
        "first delivery on frame 2, times firepower 2"
    );
    phobos_visit_at(&mut scene, anim, 3);
    phobos_visit_at(&mut scene, anim, 4);
    assert_eq!(phobos_target_health(&scene), 480);
    phobos_set_house_firepower(&mut scene, house, 3.0);
    phobos_visit_at(&mut scene, anim, 5);
    assert_eq!(
        phobos_target_health(&scene),
        460,
        "later hits keep the cached FirepowerMult; only the first damage frame refreshes it"
    );

    // Rate=300 gives three game ticks per animation frame; Damage.Delay counts
    // animation frames, not game ticks.
    let mut slow = phobos_scene(
        "Damage=10\nDamage.Delay=3\nWarhead=KRATWH\n",
        "",
        300,
        40,
        "",
    );
    let slow_anim = phobos_spawn_anim_owned_by(&mut slow, false);
    for frame in 1..=5 {
        phobos_visit_at(&mut slow, slow_anim, frame);
    }
    assert_eq!(
        phobos_target_health(&slow),
        500,
        "only one animation frame by tick 5"
    );
    phobos_visit_at(&mut slow, slow_anim, 6);
    assert_eq!(
        phobos_target_health(&slow),
        490,
        "second animation frame lands damage"
    );
}

#[test]
fn phobos_damage_apply_firepower_and_invoker_overrides() {
    // Global DealtByInvoker yes, but ApplyFirepowerMult no suppresses the multiplier.
    let mut off = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWarhead=KRATWH\n",
        "AnimDamage.DealtByInvoker=yes\nAnimDamage.ApplyFirepowerMult=no\n",
        900,
        8,
        "",
    );
    let house = off.sim.entities().get(off.firer).unwrap().owner();
    phobos_set_house_firepower(&mut off, house, 2.0);
    let anim = phobos_spawn_anim_owned_by(&mut off, false);
    phobos_visit_at(&mut off, anim, 1);
    assert_eq!(phobos_target_health(&off), 490);

    // A type override enables attribution and firepower even when the global
    // DealtByInvoker is off.
    let mut on = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWarhead=KRATWH\nDamage.DealtByInvoker=yes\nDamage.ApplyFirepowerMult=yes\n",
        "AnimDamage.DealtByInvoker=no\nAnimDamage.ApplyFirepowerMult=yes\n",
        900,
        8,
        "",
    );
    let house = on.sim.entities().get(on.firer).unwrap().owner();
    phobos_set_house_firepower(&mut on, house, 2.0);
    let anim = phobos_spawn_anim_owned_by(&mut on, false);
    phobos_visit_at(&mut on, anim, 1);
    assert_eq!(phobos_target_health(&on), 480);

    // A type override false wins over global true.
    let mut no = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWarhead=KRATWH\nDamage.DealtByInvoker=no\nDamage.ApplyFirepowerMult=no\n",
        "AnimDamage.DealtByInvoker=yes\nAnimDamage.ApplyFirepowerMult=yes\n",
        900,
        8,
        "",
    );
    let house = no.sim.entities().get(no.firer).unwrap().owner();
    phobos_set_house_firepower(&mut no, house, 2.0);
    let anim = phobos_spawn_anim_owned_by(&mut no, false);
    phobos_visit_at(&mut no, anim, 1);
    assert_eq!(phobos_target_health(&no), 490);
}

#[test]
fn phobos_apply_once_per_loop_and_fractional_accumulation() {
    let scene_frames = 2;
    let mut once = phobos_scene(
        "Damage=10\nDamage.ApplyOncePerLoop=yes\nWarhead=KRATWH\n",
        "",
        900,
        scene_frames,
        "",
    );
    let anim = phobos_spawn_anim_owned_by(&mut once, false);
    phobos_visit_at(&mut once, anim, 1);
    assert_eq!(
        phobos_target_health(&once),
        490,
        "first frame of the loop deals damage"
    );
    phobos_visit_at(&mut once, anim, 2);
    assert_eq!(phobos_target_health(&once), 490, "second frame is skipped");
    phobos_visit_at(&mut once, anim, 3);
    assert_eq!(
        phobos_target_health(&once),
        480,
        "next loop's first frame deals again"
    );

    let mut fraction = phobos_scene("Damage=0.25\nWarhead=KRATWH\n", "", 900, 40, "");
    let anim = phobos_spawn_anim_owned_by(&mut fraction, false);
    phobos_visit_at(&mut fraction, anim, 1);
    assert_eq!(
        phobos_target_health(&fraction),
        499,
        "the constructor's seeded 1.0 accumulator rounds 1.25 to one point"
    );
    phobos_visit_at(&mut fraction, anim, 2);
    assert_eq!(
        phobos_target_health(&fraction),
        499,
        "the retained fraction accumulates without landing a point every frame"
    );
    phobos_visit_at(&mut fraction, anim, 3);
    phobos_visit_at(&mut fraction, anim, 4);
    assert_eq!(
        phobos_target_health(&fraction),
        498,
        "accumulated fractions land one point once the total reaches 1.0"
    );
}

#[test]
fn phobos_anim_weapon_detonates_immediately_and_unknown_weapon_is_a_no_op() {
    let mut weapon = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWeapon=WZAP\nWarhead=WANIM\n",
        "",
        900,
        8,
        "",
    );
    // Attach the anim to the target so WeaponTypeExt::DetonateAt gets the
    // target object as pTarget; WANIM has zero Verses so only WZAPWH can hit.
    assert_eq!(
        weapon
            .rules
            .weapon("WZAP")
            .and_then(|weapon| weapon.warhead.as_deref()),
        Some("WZAPWH")
    );
    let anim = phobos_spawn_anim_owned_by(&mut weapon, true);
    let (_, visits) = crate::sim::combat::receiver_fixture::trace_area_visits(|| {
        phobos_visit_at(&mut weapon, anim, 1)
    });
    assert!(
        visits
            .iter()
            .any(|visit| visit["warhead"].as_str() == Some("WZAPWH")),
        "weapon detonation reaches the area receiver: {visits:?}"
    );
    assert_eq!(
        phobos_target_health(&weapon),
        490,
        "weapon warhead applies the animation's applied damage (10), not the weapon's own Damage=999"
    );

    let mut unknown = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWeapon=NO_SUCH_WEAPON\nWarhead=KRATWH\n",
        "",
        900,
        8,
        "",
    );
    let anim = phobos_spawn_anim_owned_by(&mut unknown, true);
    phobos_visit_at(&mut unknown, anim, 1);
    assert_eq!(
        phobos_target_health(&unknown),
        500,
        "an unresolvable Weapon= does not fall back to the animation Warhead"
    );

    let mut none = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWeapon=none\nWarhead=KRATWH\n",
        "",
        900,
        8,
        "",
    );
    let anim = phobos_spawn_anim_owned_by(&mut none, true);
    phobos_visit_at(&mut none, anim, 1);
    assert_eq!(
        phobos_target_health(&none),
        490,
        "Weapon=none uses the area Warhead path"
    );
}

#[test]
fn phobos_skip_damage_bypasses_pending_delete_while_continue_stops() {
    let warhead_props =
        "AffectsAllies=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    for continue_path in [false, true] {
        let mut scene = phobos_scene_with_loop_count(
            "Damage=10\nDamage.Delay=3\nWarhead=KRATWH\n",
            "",
            900,
            8,
            warhead_props,
            1,
        );
        let anim = phobos_spawn_free_anim(&mut scene);
        let target_house = scene
            .sim
            .entities()
            .get(scene.target)
            .expect("target")
            .owner();
        scene.sim.substrate.set_anim_owner_house(anim, target_house);
        let local = scene
            .sim
            .substrate
            .anims
            .make_local_for_test(anim)
            .expect("free anim moves to the local list");
        scene.sim.substrate.display.remove(anim);
        scene.sim.substrate.pending_delete.queue_object(local);
        if continue_path {
            // The starting accumulator is 1.0, so one delay-not-reached visit
            // (SkipDamage) leaves it at 2.0 with the frame still in range; the
            // next visit deals damage and returns Continue.
            phobos_visit_at(&mut scene, local, 1000);
            assert_eq!(
                scene.sim.anim(local).unwrap().runtime().current_frame,
                1,
                "first post-spawn visit advances one frame"
            );
            assert_eq!(phobos_target_health(&scene), 500);
            assert!(!scene.sim.substrate.anims.local_delete_queued(local));
            assert!(scene.sim.substrate.pending_delete.contains_object(&local));
            scene
                .sim
                .substrate
                .anims
                .get_mut(local)
                .expect("local anim")
                .runtime_mut_for_test()
                .current_frame = 7;
            phobos_visit_at(&mut scene, local, 2000);
            assert_eq!(phobos_target_health(&scene), 490);
            assert!(
                !scene.sim.substrate.anims.local_delete_queued(local),
                "Continue's 0x42464C ObjectAlive check returns before boundary"
            );
            assert!(scene.sim.substrate.anims.get(local).is_some());
        } else {
            scene
                .sim
                .substrate
                .anims
                .get_mut(local)
                .expect("local anim")
                .runtime_mut_for_test()
                .current_frame = 7;
            phobos_visit_at(&mut scene, local, 1000);
            assert_eq!(phobos_target_health(&scene), 500);
            assert!(
                scene.sim.substrate.anims.local_delete_queued(local),
                "SkipDamage 0x42465D bypasses the alive check and reaches boundary"
            );
        }
    }
}

#[test]
fn phobos_techno_removal_invalidates_invoker_but_keeps_house() {
    let mut scene = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWarhead=KRATWH\n",
        "AnimDamage.DealtByInvoker=yes\n",
        900,
        8,
        "AffectsAllies=no\n",
    );
    let anim = phobos_spawn_free_anim(&mut scene);
    let firer_house = scene.sim.entities().get(scene.firer).unwrap().owner();
    scene
        .sim
        .substrate
        .set_anim_invoker(anim, Some(scene.firer), Some(firer_house));
    scene.sim.finalize_and_remove_common_for_test(
        scene.firer,
        crate::sim::world::UninitContext::new(&scene.rules),
        1,
    );
    assert!(!scene.sim.entities().contains(scene.firer));
    let saved = scene.sim.anim(anim).expect("anim survives the Techno");
    assert_eq!(
        saved.invoker(),
        None,
        "techno destruction clears AnimExt::Invoker like InvalidateTechnoPointers"
    );
    assert_eq!(
        saved.invoker_house(),
        Some(firer_house),
        "InvalidateTechnoPointers keeps the cached InvokerHouse"
    );
    phobos_visit_at(&mut scene, anim, 1);
    assert_eq!(
        phobos_target_health(&scene),
        490,
        "the cleared invoker still settles through the cached house"
    );
}

#[test]
fn phobos_dealt_by_invoker_uses_invoker_house_and_survives_a_dead_invoker() {
    // The anim is owned by the target (Russian); with DealtByInvoker off the
    // warhead's AffectsAllies=no skips the target. With the invoker's house
    // (American) the target is an enemy and takes damage, even after the
    // invoker entity has been removed while InvokerHouse remains stored.
    let mut scene = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWarhead=KRATWH\n",
        "AnimDamage.DealtByInvoker=yes\n",
        900,
        8,
        "AffectsAllies=no\n",
    );
    let anim = phobos_spawn_anim_owned_by(&mut scene, true);
    let firer_house = scene.sim.entities().get(scene.firer).unwrap().owner();
    scene
        .sim
        .substrate
        .set_anim_invoker(anim, Some(scene.firer), Some(firer_house));
    phobos_visit_at(&mut scene, anim, 1);
    assert_eq!(
        phobos_target_health(&scene),
        490,
        "invoker house overrides anim owner house"
    );
    let target_id = scene.target;
    assert!(
        scene
            .sim
            .entities_mut_for_test()
            .remove(scene.firer)
            .is_some()
    );
    let (_, visits) = crate::sim::combat::receiver_fixture::trace_area_visits(|| {
        phobos_visit_at(&mut scene, anim, 2);
        phobos_visit_at(&mut scene, anim, 3);
    });
    assert_eq!(
        phobos_target_health(&scene),
        490,
        "after the invoker dies, pInvoker falls back to the living owner object \
         (the target), so the area self-damage exclusion keeps the target out; \
         the cached InvokerHouse still survives invoker death"
    );
    let visit = visits
        .last()
        .expect("dead-invoker damage still reaches DamageArea");
    assert_eq!(visit["damage"].as_i64(), Some(10));
    assert_eq!(
        visit["source_id"].as_u64(),
        Some(target_id),
        "Phobos re-resolves pInvoker from pOwnerObject when InvokerTechno is gone"
    );
    assert_eq!(
        visit["no_source_house"].as_bool(),
        Some(false),
        "the stored InvokerHouse survives invoker death"
    );

    // With the animation attached to the firer, removing the firer also removes
    // the owner object; the stored InvokerHouse keeps the damage settling even
    // though both the invoker and owner object are gone.
    let mut dead = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWarhead=KRATWH\n",
        "AnimDamage.DealtByInvoker=yes\n",
        900,
        8,
        "AffectsAllies=no\n",
    );
    let anim = phobos_spawn_free_anim(&mut dead);
    let firer_house = dead.sim.entities().get(dead.firer).unwrap().owner();
    dead.sim
        .substrate
        .set_anim_invoker(anim, Some(dead.firer), Some(firer_house));
    phobos_visit_at(&mut dead, anim, 1);
    assert_eq!(phobos_target_health(&dead), 490);
    assert!(
        dead.sim
            .entities_mut_for_test()
            .remove(dead.firer)
            .is_some()
    );
    let (_, visits) = crate::sim::combat::receiver_fixture::trace_area_visits(|| {
        phobos_visit_at(&mut dead, anim, 2);
        phobos_visit_at(&mut dead, anim, 3);
    });
    assert_eq!(
        phobos_target_health(&dead),
        480,
        "damage still lands when the invoker and owner object are both gone"
    );
    let visit = visits
        .last()
        .expect("dead-invoker damage reaches DamageArea");
    assert_eq!(visit["damage"].as_i64(), Some(10));
    assert_eq!(visit["no_source"].as_bool(), Some(true));
    assert_eq!(
        visit["no_source_house"].as_bool(),
        Some(false),
        "InvokerHouse remains present after the invoker entity is gone"
    );

    let mut off = phobos_scene(
        "Damage=10\nDamage.Delay=2\nWarhead=KRATWH\n",
        "",
        900,
        8,
        "AffectsAllies=no\n",
    );
    let anim = phobos_spawn_anim_owned_by(&mut off, true);
    let firer_house = off.sim.entities().get(off.firer).unwrap().owner();
    off.sim
        .substrate
        .set_anim_invoker(anim, Some(off.firer), Some(firer_house));
    let (_, visits) = crate::sim::combat::receiver_fixture::trace_area_visits(|| {
        phobos_visit_at(&mut off, anim, 1);
    });
    assert_eq!(phobos_target_health(&off), 490);
    let visit = visits.last().expect("area damage");
    assert_eq!(
        visit["no_source"].as_bool(),
        Some(true),
        "DealtByInvoker off ignores the stored invoker and settles through the anim owner"
    );
}

#[test]
fn phobos_weapon_path_follows_live_invoker_owner_and_uses_cache_when_dead() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let no_allies =
        "AffectsAllies=no\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let anim_props = "Damage=10\nDamage.Delay=2\nWeapon=WZAP\nWarhead=WANIM\n";

    // The invoker is alive but has changed house after the anim cached its
    // InvokerHouse. Phobos `BulletClass_Detonate` reads the live owner's house
    // first, so the Russian target shares its owner and AffectsOwner=no skips
    // the damage even though the payload carries the cached American house.
    let mut scene = phobos_scene_full(
        anim_props,
        "AnimDamage.DealtByInvoker=yes\n",
        900,
        8,
        no_allies,
        -1,
        "Ares=yes\n",
        "AffectsOwner=no\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        999,
    );
    let anim = phobos_spawn_anim_owned_by(&mut scene, true);
    let firer_house = scene.sim.entities().get(scene.firer).unwrap().owner();
    let target_house = scene.sim.entities().get(scene.target).unwrap().owner();
    scene
        .sim
        .substrate
        .set_anim_invoker(anim, Some(scene.firer), Some(firer_house));
    scene
        .sim
        .substrate
        .entities
        .get_mut(scene.firer)
        .unwrap()
        .set_owner_for_test(target_house);
    phobos_visit_at(&mut scene, anim, 1);
    assert_eq!(
        phobos_target_health(&scene),
        500,
        "live invoker's later Russian owner decides the synthetic bullet house"
    );

    // The invoker and its owner object are gone; the synthetic bullet has no
    // source object, but the cached InvokerHouse settles the damage.
    let mut scene = phobos_scene_full(
        anim_props,
        "AnimDamage.DealtByInvoker=yes\n",
        900,
        8,
        no_allies,
        -1,
        "",
        no_allies,
        999,
    );
    let anim = phobos_spawn_free_anim(&mut scene);
    let firer_house = scene.sim.entities().get(scene.firer).unwrap().owner();
    scene
        .sim
        .substrate
        .set_anim_invoker(anim, Some(scene.firer), Some(firer_house));
    assert!(
        scene
            .sim
            .entities_mut_for_test()
            .remove(scene.firer)
            .is_some()
    );
    let (_, visits) = crate::sim::combat::receiver_fixture::trace_area_visits(|| {
        phobos_visit_at(&mut scene, anim, 1);
    });
    assert_eq!(
        phobos_target_health(&scene),
        490,
        "dead invoker still settles through the cached InvokerHouse"
    );
    let visit = visits.last().expect("weapon detonation reaches DamageArea");
    assert_eq!(visit["damage"].as_i64(), Some(10));
    assert_eq!(visit["no_source"].as_bool(), Some(true));
    assert_eq!(visit["no_source_house"].as_bool(), Some(false));

    // DealtByInvoker=no ignores the stored invoker house for the weapon path.
    // With Ares on and AffectsOwner=no, the synthetic bullet must resolve the
    // animation owner's Russian house (same owner as the target) and skip;
    // the cached American InvokerHouse would otherwise allow the damage.
    let mut off = phobos_scene_full(
        anim_props,
        "",
        900,
        8,
        no_allies,
        -1,
        "Ares=yes\n",
        "AffectsOwner=no\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        999,
    );
    let anim = phobos_spawn_anim_owned_by(&mut off, true);
    let firer_house = off.sim.entities().get(off.firer).unwrap().owner();
    off.sim
        .substrate
        .set_anim_invoker(anim, Some(off.firer), Some(firer_house));
    phobos_visit_at(&mut off, anim, 1);
    assert_eq!(
        phobos_target_health(&off),
        500,
        "DealtByInvoker=no leaves Weapon= on the anim owner's house"
    );
}

#[test]
fn phobos_weapon_detonation_uses_cached_house_for_ares_callback_with_anim_projectile_id() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let weapon_warhead = "CellSpread=1\nPercentAtMax=1\nAffectsAllies=no\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nIronCurtain.Duration=100\n";
    let anim_props = "Damage=10\nDamage.Delay=2\nWeapon=WZAP\nWarhead=WANIM\n";
    let combat = "AnimDamage.DealtByInvoker=yes\nAllowAnimDamageTakeOverByKratos=no\n";
    // Ares, Kratos and Phobos are all switched on. Kratos's anim-damage
    // takeover is disabled so the Phobos AnimClass::AI damage hook runs and
    // emits its synthetic Weapon= detonation; the Ares warhead callback must
    // still see the detonation house while projectile_id is the AnimId.
    let mut live = phobos_scene_full(
        anim_props,
        combat,
        900,
        8,
        "",
        -1,
        "Ares=yes\nKratos=yes\n",
        weapon_warhead,
        0,
    );
    assert!(
        live.rules.phobos() && live.rules.ares() && live.rules.kratos(),
        "the hybrid switches are all active in the production RuleSet"
    );
    let ares_warhead = live
        .rules
        .warhead("WZAPWH")
        .and_then(|warhead| warhead.ares_rules())
        .expect("Ares warhead extension is read");
    assert_eq!(
        ares_warhead.combat().iron_curtain().0,
        100,
        "Ares IronCurtain.Duration reaches the production warhead"
    );
    let anim = phobos_spawn_free_anim(&mut live);
    let firer_house = live.sim.entities().get(live.firer).unwrap().owner();
    let target_house = live.sim.entities().get(live.target).unwrap().owner();
    live.sim
        .substrate
        .set_anim_invoker(anim, Some(live.firer), Some(firer_house));
    live.sim
        .substrate
        .entities
        .get_mut(live.firer)
        .unwrap()
        .set_owner_for_test(target_house);
    phobos_visit_at(&mut live, anim, 1);
    let frame = live.sim.session.binary_frame();
    assert!(
        !crate::sim::superweapon::invulnerability::is_invulnerable(
            live.sim.entities().invulnerability(live.target).as_ref(),
            frame,
        ),
        "a live invoker's later Russian owner decides the Ares callback even with \
         projectile_id set to the AnimId"
    );

    let mut dead = phobos_scene_full(
        anim_props,
        combat,
        900,
        8,
        "",
        -1,
        "Ares=yes\nKratos=yes\n",
        weapon_warhead,
        0,
    );
    let anim = phobos_spawn_free_anim(&mut dead);
    let firer_house = dead.sim.entities().get(dead.firer).unwrap().owner();
    dead.sim
        .substrate
        .set_anim_invoker(anim, Some(dead.firer), Some(firer_house));
    assert!(
        dead.sim
            .entities_mut_for_test()
            .remove(dead.firer)
            .is_some()
    );
    phobos_visit_at(&mut dead, anim, 1);
    let frame = dead.sim.session.binary_frame();
    assert!(
        crate::sim::superweapon::invulnerability::is_invulnerable(
            dead.sim.entities().invulnerability(dead.target).as_ref(),
            frame,
        ),
        "a dead invoker falls back to the cached American house for the Ares callback \
         even though the synthetic detonation's projectile_id is the AnimId"
    );
}
