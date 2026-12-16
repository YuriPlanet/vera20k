//! Kratos AttachEffectTypes core behavior through the production rules and
//! area-damage / weapon-feedback paths.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::{FrameEffects, Simulation};

fn rules_with(wh_ini: &str, extra: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=1\n{wh_ini}\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n{extra}"
    )))
    .expect("rules")
}

fn scene(wh_ini: &str, extra: &str) -> (Simulation, RuleSet, u64, u64) {
    let rules = rules_with(wh_ini, extra);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_20);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    (sim, rules, firer, target)
}

fn detonate(sim: &mut Simulation, rules: &RuleSet, firer: u64, target: u64) {
    let position = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let warhead_type = rules.warhead("WH").expect("warhead");
    let warhead_id = sim.intern("WH");
    let owner = sim.entities().get(firer).unwrap().owner();
    crate::sim::combat::world_receiver::apply_area_damage(
        sim,
        rules,
        None,
        ProjectileCoord::new(position.x, position.y, position.z),
        1,
        warhead_type,
        false,
        (firer, Some(owner), warhead_id),
        &mut FrameEffects::empty(),
    );
}

fn ae_count(sim: &Simulation, id: u64) -> usize {
    sim.entities()
        .get(id)
        .map(|entity| entity.kratos_attach_effects().instances.len())
        .unwrap_or(0)
}

#[test]
fn warhead_attach_types_lands_on_every_target_in_the_spread() {
    let (mut sim, rules, firer, target) = scene(
        "AttachEffectTypes=Buff\n",
        "[Buff]\nDuration=10\nStatus.FirepowerMultiplier=2\n",
    );
    assert!(rules.kratos());
    detonate(&mut sim, &rules, firer, target);
    assert_eq!(ae_count(&sim, target), 1);
    assert_eq!(ae_count(&sim, firer), 1, "AffectShooter defaults on");
}

#[test]
fn affect_shooter_no_skips_the_firing_object() {
    let (mut sim, rules, firer, target) = scene(
        "AttachEffectTypes=Buff\nAffectShooter=no\n",
        "[Buff]\nDuration=10\nStatus.FirepowerMultiplier=2\n",
    );
    detonate(&mut sim, &rules, firer, target);
    assert_eq!(ae_count(&sim, target), 1);
    assert_eq!(ae_count(&sim, firer), 0);
}

#[test]
fn attach_to_source_gives_the_effect_to_the_attacker_only() {
    let (mut sim, rules, firer, target) = scene(
        "AttachEffectTypes=Buff\nAttachToSource=yes\n",
        "[Buff]\nDuration=10\nStatus.FirepowerMultiplier=2\n",
    );
    detonate(&mut sim, &rules, firer, target);
    assert_eq!(ae_count(&sim, firer), 1);
    assert_eq!(ae_count(&sim, target), 0);
    let instance = &sim
        .entities()
        .get(firer)
        .unwrap()
        .kratos_attach_effects()
        .instances[0];
    assert_eq!(instance.source.entity, Some(target));
    assert_eq!(
        instance.type_index,
        rules.kratos_attach_effect_types().index_of("Buff").unwrap()
    );
}

#[test]
fn max_attach_techno_caps_targets_in_distance_order() {
    let (mut sim, rules, firer, target) = scene(
        "AttachEffectTypes=Buff\nCellSpread.MaxAttachTechno=1\n",
        "[Buff]\nDuration=10\nStatus.FirepowerMultiplier=2\n",
    );
    detonate(&mut sim, &rules, firer, target);
    assert_eq!(ae_count(&sim, target), 1);
    assert_eq!(ae_count(&sim, firer), 0);
}

#[test]
fn get_effect_types_attaches_to_the_attacker_with_the_victim_as_source() {
    let (mut sim, rules, firer, target) = scene(
        "GetEffectTypes=Buff\n",
        "[Buff]\nDuration=10\nStatus.FirepowerMultiplier=2\n",
    );
    detonate(&mut sim, &rules, firer, target);
    assert_eq!(ae_count(&sim, firer), 1);
    assert_eq!(ae_count(&sim, target), 0);
    let instance = &sim
        .entities()
        .get(firer)
        .unwrap()
        .kratos_attach_effects()
        .instances[0];
    assert_eq!(instance.source.entity, Some(target));
}

#[test]
fn feedback_attaches_to_the_firing_holder() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\nFeedback.AttachEffects=Buff\n\
         [Warheads]\n0=WH\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
         [Buff]\nDuration=10\nStatus.FirepowerMultiplier=2\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_20);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    sim.kratos_ae_feedback(firer, "GUN", &rules);
    assert_eq!(ae_count(&sim, firer), 1);
}

#[test]
fn techno_type_attach_list_seeds_once_and_ticks_duration_and_next() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nAttachEffectTypes=Buff\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
         [Buff]\nDuration=3\nStatus.FirepowerMultiplier=2\nNext=NextBuff\n\
         [NextBuff]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_21);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_count(&sim, id), 1);
    // Seeding again (onceCheck) while the instance is live does not stack.
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_count(&sim, id), 1);
    for _ in 0..4 {
        sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    }
    assert_eq!(ae_count(&sim, id), 1);
    let state = sim.entities().get(id).unwrap().kratos_attach_effects();
    let next_index = rules
        .kratos_attach_effect_types()
        .index_of("NextBuff")
        .unwrap();
    assert_eq!(state.instances[0].type_index, next_index);
}

#[test]
fn status_range_cell_and_multiplier_change_effective_weapon_range() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\nAttachEffectTypes=Reach\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
         [Reach]\nDuration=-1\nStatus.RangeCell=1\nStatus.RangeMultiplier=2\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_22);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let base = sim
        .entities()
        .get(id)
        .unwrap()
        .kratos_attach_effects()
        .stats
        .range_multiplier;
    assert_eq!(base, 1.0);
    let range_before = crate::sim::attach_effect::range_with_attach_effects(
        sim.entities().get(id).unwrap(),
        "GUN",
        5 * 256,
        &rules,
    );
    assert_eq!(range_before, 5 * 256);
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    let range_after = crate::sim::attach_effect::range_with_attach_effects(
        sim.entities().get(id).unwrap(),
        "GUN",
        5 * 256,
        &rules,
    );
    // Kratos `In_WeaponRange` hook: (range + RangeCell*256) * RangeMultiplier.
    assert_eq!(range_after, (5 * 256 + 256) * 2);
}

#[test]
fn freeze_and_disable_weapon_status_reach_shared_getters() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nAttachEffectTypes=Locked\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
         [Locked]\nDuration=-1\nFreeze.Enable=yes\nWeapon.Disable=yes\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_23);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    let entity = sim.entities().get(id).unwrap();
    assert!(entity.kratos_ae_frozen());
    assert!(entity.phobos_disable_weapons());
}

#[test]
fn destroy_self_kills_the_object_when_its_delay_expires() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "AttachEffectTypes=Doom\n[Doom]\nDuration=-1\nDestroySelf=2\n",
    );
    let mut effects = FrameEffects::empty();
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    assert!(sim.entities().get(target).is_some());
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    assert!(sim.entities().get(target).is_some());
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    assert!(
        sim.entities().get(target).is_none()
            || sim
                .entities()
                .health(target)
                .is_none_or(|health| health.current() == 0),
        "DestroySelf=2 fires on the second frame after start"
    );
}

#[test]
fn damage_self_applies_its_warhead_damage_on_start_and_each_rof() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "AttachEffectTypes=Hurt\n[Hurt]\nDuration=-1\nDamageSelf.Damage=10\nDamageSelf.ROF=2\n\
         DamageSelf.Warhead=WH\nDamageSelf.IgnoreArmor=yes\n",
    );
    let mut effects = FrameEffects::empty();
    let health = |sim: &Simulation| {
        sim.entities()
            .health(target)
            .map(|health| health.current())
            .unwrap()
    };
    let before = health(&sim);
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    assert_eq!(health(&sim), before - 10, "fires on the start frame");
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    assert_eq!(health(&sim), before - 10, "ROF=2 waits one frame");
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    assert_eq!(health(&sim), before - 20);
}

#[test]
fn immune_anti_warheads_stops_detonation_damage() {
    let (mut sim, rules, firer, target) = scene(
        "AttachEffectTypes=Ward\n",
        "[Ward]\nDuration=-1\nImmune.AntiWarheads=WH\n",
    );
    detonate(&mut sim, &rules, firer, target);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let immune = sim
        .entities()
        .get(target)
        .unwrap()
        .kratos_attach_effects()
        .stats
        .immune
        .clone();
    assert!(immune.is_some(), "Ward folds its Immune block");
    assert!(immune.as_ref().unwrap().ceases_fire("WH"));
    assert_eq!(rules.warhead("WH").unwrap().id, "WH");
    let before = sim
        .entities()
        .health(target)
        .map(|health| health.current())
        .unwrap();
    detonate(&mut sim, &rules, firer, target);
    let after = sim
        .entities()
        .health(target)
        .map(|health| health.current())
        .unwrap();
    assert_eq!(after, before);
}

#[test]
fn immune_emp_clears_the_lock_counter() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "AttachEffectTypes=Grounded\n[Grounded]\nDuration=-1\nImmune.EMP=yes\n",
    );
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .set_emp_remaining_for_test(50);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(sim.entities().get(target).unwrap().emp_remaining(), 0);
}
