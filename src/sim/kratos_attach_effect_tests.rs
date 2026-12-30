//! Kratos AttachEffectTypes core behavior through the production rules and
//! area-damage / weapon-feedback paths.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::{FrameEffects, Simulation};

fn rules_with(wh_ini: &str, extra: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n2=Civilian\n\
         [Sides]\n0=Americans\n1=Russians\n2=Civilian\n\
         [Americans]\nSide=Americans\n[Russians]\nSide=Russians\n[Civilian]\nSide=Civilian\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n2=GIFT\n3=BLOCKER\n\
         [BuildingTypes]\n0=BOXHOST\n\
         [AnimTypes]\n0=BOOM\n1=FLASH\n\
         [BOOM]\nLoopCount=1\nRate=450\n\
         [FLASH]\nLoopCount=1\nRate=450\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=1\n{wh_ini}\
         [GIFT]\nStrength=100\nArmor=none\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
         [BLOCKER]\nStrength=500\nArmor=heavy\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
         [BOXHOST]\nStrength=500\nArmor=none\nFoundation=2x2\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n{extra}"
    )))
    .expect("rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[BOOM]\nEnd=10\n[FLASH]\nEnd=10\n",
    ));
    art.bind_anim_frame_count_for_test("BOOM", 10);
    art.bind_anim_frame_count_for_test("FLASH", 10);
    rules.replace_art_registry_for_test(art);
    rules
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

fn detonate_with_damage(
    sim: &mut Simulation,
    rules: &RuleSet,
    firer: u64,
    target: u64,
    damage: i32,
) {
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
        damage,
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
fn auxiliary_kratos_state_is_not_treated_as_empty() {
    use crate::sim::kratos_attach_effect::{KratosAeState, KratosAeTrainMark};

    fn kept(label: &str, mutate: impl FnOnce(&mut KratosAeState)) {
        let mut state = KratosAeState::default();
        assert!(state.is_empty());
        mutate(&mut state);
        assert!(!state.is_empty(), "{label} must keep the AE state stored");
    }

    kept("passenger ids", |state| state.passenger_ids.push(2));
    kept("body spin time", |state| state.body_spin_time = 3);
    kept("body spin flip", |state| state.body_spin_flip = true);
    kept("turret spin time", |state| state.turret_spin_time = -4);
    kept("turret spin flip", |state| state.turret_spin_flip = true);
    kept("train marks", |state| {
        state.stand_train_marks.push(KratosAeTrainMark {
            location: [1, 2, 3],
            dir: 4,
        });
    });
    kept("train last location", |state| {
        state.stand_train_last_location = [1, 0, 0];
    });
    kept("train mileage", |state| {
        state.stand_train_total_mileage = 12.5
    });
    kept("folded stats", |state| state.stats.firepower = 2.0);
}

#[test]
fn kratos_firepower_multiplier_reaches_the_current_firepower_fold() {
    let (mut sim, rules, _firer, target) =
        scene("", "[Buff]\nDuration=-1\nStatus.FirepowerMultiplier=2\n");
    let attached = sim.kratos_ae_attach_one(
        target,
        "Buff",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let entity = sim.entities().get(target).unwrap();
    assert_eq!(entity.kratos_ae_stats().firepower, 2.0);
    assert_eq!(
        crate::sim::combat::crit::current_firepower_multiplier(
            sim.entities(),
            &sim.interner,
            &sim.houses,
            &rules,
            entity,
        ),
        2.0,
        "Kratos Status.FirepowerMultiplier reaches current firepower callers"
    );
}

#[test]
fn extreme_initial_random_delay_ranges_do_not_overflow() {
    let context = crate::sim::kratos_attach_effect::KratosAeAttachContext::default();
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Buff]\nDuration=-1\nInitialRandomDelay=0,2147483647\nStatus.FirepowerMultiplier=2\n",
    );
    let attached = sim.kratos_ae_attach_one(target, "Buff", context, &rules);
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .kratos_attach_effects()
            .instances
            .len(),
        1
    );

    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Peak]\nDuration=-1\nInitialRandomDelay=2147483647,2147483647\nStatus.FirepowerMultiplier=2\n",
    );
    let attached = sim.kratos_ae_attach_one(target, "Peak", context, &rules);
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .kratos_attach_effects()
            .instances[0]
            .initial_delay,
        i32::MAX
    );

    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Wide]\nDuration=-1\nInitialRandomDelay=-2147483648,2147483647\nStatus.FirepowerMultiplier=2\n",
    );
    let attached = sim.kratos_ae_attach_one(target, "Wide", context, &rules);
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .kratos_attach_effects()
            .instances
            .len(),
        1
    );
}

#[test]
fn active_kratos_ae_state_survives_snapshot_round_trip() {
    use crate::sim::combat::TargetKind;
    use crate::sim::kratos_attach_effect::{
        KratosAeDelayTimer, KratosAeSimulateBurst, KratosAeStandLink,
    };
    use crate::sim::snapshot::GameSnapshot;

    let (mut sim, rules, firer, target) =
        scene("", "[Buff]\nDuration=10\nStatus.FirepowerMultiplier=2\n");
    let attached = sim.kratos_ae_attach_one(
        target,
        "Buff",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let before = {
        let entity = sim.entities_mut_for_test().get_mut(target).unwrap();
        let mut state = entity.take_kratos_attach_effects();
        state.delay_timers.push(KratosAeDelayTimer {
            name: "Buff".to_owned(),
            remaining: 7,
        });
        state.stand_link = Some(KratosAeStandLink {
            master: firer,
            master_is_spawned: false,
            stand_is_moving: false,
            data: Default::default(),
        });
        state.simulate_bursts.push(KratosAeSimulateBurst {
            target: TargetKind::Cell(20, 20),
            target_point: None,
            attacker_override: None,
            owner_override: None,
            weapon: "GUN".to_owned(),
            weapon_index: 0,
            check_range: false,
            launch: None,
            burst: 3,
            index: 1,
            flip_y: -1,
            delay: 2,
            remaining: 5,
            mode: 2,
        });
        entity.set_kratos_attach_effects(state);
        sim.entities()
            .get(target)
            .unwrap()
            .kratos_attach_effects()
            .clone()
    };
    let bytes = GameSnapshot::save(&sim, 0, 0, "kratos ae active state", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    let after = restored
        .entities()
        .get(target)
        .unwrap()
        .kratos_attach_effects()
        .clone();
    assert_eq!(after, before);
}

#[test]
fn stock_warhead_keys_do_not_switch_kratos_on() {
    let rules_ini = IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=100\nPrimary=GUN\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nAffectsAllies=no\nAffectsOwner=no\nAffectsEnemies=yes\nVerses=100%\n",
    );
    let rules = RuleSet::from_ini(&rules_ini).expect("Phobos rules");
    assert!(rules.phobos());
    assert!(
        !rules.kratos(),
        "stock/Ares warhead house keys must not classify the warhead as a Kratos AE type"
    );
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
fn feedback_skips_civilian_firing_holders_when_configured() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n2=Civilian\n\
         [Sides]\n0=Americans\n1=Russians\n2=Civilian\n\
         [Americans]\nSide=Americans\n[Russians]\nSide=Russians\n[Civilian]\nSide=Civilian\n\
         [VehicleTypes]\n0=FIRER\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         Feedback.AttachEffects=Buff\nFeedback.DeactiveWhenCivilian=yes\n\
         [Warheads]\n0=WH\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [Buff]\nDuration=10\nStatus.FirepowerMultiplier=2\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_20);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let name = sim.intern("Neutral");
    let country = sim.intern("Civilian");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            name,
            2,
            Some(country),
            false,
            0,
            10,
        ));
    let firer = sim
        .spawn_object("FIRER", "Neutral", 20, 20, 0, &rules)
        .expect("firer");
    sim.kratos_ae_feedback(firer, "GUN", &rules);
    assert_eq!(
        ae_count(&sim, firer),
        0,
        "Feedback.DeactiveWhenCivilian skips a Civilian-side holder"
    );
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

/// Only an effect that changes the range floors it at zero. A range below zero
/// that nothing changes stays as authored, with Kratos on or off.
#[test]
fn only_an_effect_that_changes_the_range_floors_it_at_zero() {
    let range_under = |effect_keys: Option<&str>, authored: i32| {
        let effect = effect_keys.map_or_else(String::new, |keys| {
            format!("AttachEffectTypes=Reach\n[Reach]\nDuration=-1\n{keys}")
        });
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=FIRER\n\
             [FIRER]\nStrength=500\nArmor=none\nSpeed=6\n{effect}"
        )))
        .expect("rules");
        assert_eq!(rules.kratos(), effect_keys.is_some());
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_22);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let id = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("firer");
        sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
        crate::sim::attach_effect::range_with_attach_effects(
            sim.entities().get(id).unwrap(),
            "GUN",
            authored,
            &rules,
        )
    };
    assert_eq!(range_under(None, -257), -257, "Kratos off");
    assert_eq!(
        range_under(Some("Status.SpeedMultiplier=2\n"), -257),
        -257,
        "an effect that leaves the range alone"
    );
    assert_eq!(
        range_under(Some("Status.RangeCell=-3\n"), 2 * 256),
        0,
        "an effect that takes more than the whole range"
    );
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
fn damage_self_waits_when_host_has_no_power() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "AttachEffectTypes=Hurt\n[Hurt]\nDuration=-1\nDamageSelf.Damage=10\nDamageSelf.ROF=0\n\
         DamageSelf.Powered=yes\nDamageSelf.Warhead=WH\nDamageSelf.IgnoreArmor=yes\n",
    );
    let mut effects = FrameEffects::empty();
    let health = |sim: &Simulation| {
        sim.entities()
            .health(target)
            .map(|health| health.current())
            .unwrap()
    };
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    let before = health(&sim);
    let owner = sim.entities().get(target).unwrap().owner();
    let mut low = crate::sim::power_system::PowerState::default();
    low.set_is_low_power_for_test(true);
    sim.power_states.map_mut_for_test().insert(owner, low);
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    assert_eq!(
        health(&sim),
        before,
        "Powered=yes pauses DamageSelf in low power"
    );
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    assert_eq!(health(&sim), before);
    let mut restored = crate::sim::power_system::PowerState::default();
    restored.set_is_low_power_for_test(false);
    sim.power_states.map_mut_for_test().insert(owner, restored);
    sim.update_kratos_attach_effects(target, &rules, &mut effects);
    assert_eq!(
        health(&sim),
        before - 10,
        "recovers and fires after power returns"
    );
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
fn immune_anti_warheads_refuses_fire_at_target() {
    use crate::sim::combat::fire_error::FireError;
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Ward\n[Ward]\nDuration=-1\nImmune.AntiWarheads=WH\n",
    );
    let frame = sim.session.binary_frame();
    if let Some((_, body)) = sim.substrate.entities.get_mut_with_body_facing(firer) {
        body.set(0x4000, frame);
    }
    assert_eq!(
        kratos_fire_error(&sim, &rules, "FIRER", firer, target),
        FireError::Ok
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        kratos_fire_error(&sim, &rules, "FIRER", firer, target),
        FireError::Illegal,
        "Kratos TechnoStatus::OnCanFire refuses a warhead listed in AntiWarheads"
    );
}

#[test]
fn immune_temporal_refuses_temporal_warhead_fire() {
    use crate::sim::combat::fire_error::FireError;
    let (mut sim, rules, firer, target) = scene(
        "Temporal=yes\n",
        "AttachEffectTypes=Ward\n[Ward]\nDuration=-1\nImmune.Temporal=yes\n",
    );
    let frame = sim.session.binary_frame();
    if let Some((_, body)) = sim.substrate.entities.get_mut_with_body_facing(firer) {
        body.set(0x4000, frame);
    }
    assert_eq!(
        kratos_fire_error(&sim, &rules, "FIRER", firer, target),
        FireError::Ok
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        kratos_fire_error(&sim, &rules, "FIRER", firer, target),
        FireError::Illegal,
        "Kratos AttachEffect::OnCanFire refuses Temporal weapons against Immune.Temporal"
    );
}

fn kratos_fire_error(
    sim: &Simulation,
    rules: &RuleSet,
    firer_type: &str,
    firer: u64,
    target: u64,
) -> crate::sim::combat::fire_error::FireError {
    crate::sim::combat::fire_error_world::FireSubject {
        occupancy: &sim.substrate.occupancy,
        entities: &sim.substrate.entities,
        spawn_managers: &sim.substrate.spawn_managers,
        bombs: &sim.bombs,
        voxel_anims: &sim.substrate.voxel_anims,
        interner: &sim.interner,
        terrain_objects: &sim.terrain_objects,
        session: &sim.session,
        alliances: &sim.house_alliances,
        active_wave_links: &sim.active_wave_links,
        houses: &sim.houses,
        terrain: sim.map.resolved_terrain.as_ref(),
        overlays: sim.map.overlay_grid.as_ref(),
        power_states: &sim.power_states,
        rules,
        fog: None,
        firer: sim.substrate.entities.get(firer).unwrap(),
        obj: rules.object(firer_type).unwrap(),
        target: Some(crate::sim::combat::TargetKind::Entity(target)),
        weapon_index: 0,
    }
    .fire_error(false)
}

fn ae_name_count(sim: &Simulation, rules: &RuleSet, id: u64, name: &str) -> usize {
    let Some(index) = rules.kratos_attach_effect_types().index_of(name) else {
        return 0;
    };
    sim.entities()
        .get(id)
        .map(|entity| {
            entity
                .kratos_attach_effects()
                .instances
                .iter()
                .filter(|instance| instance.type_index == index)
                .count()
        })
        .unwrap_or(0)
}

fn ammo_now(sim: &Simulation, id: u64) -> i32 {
    sim.entities()
        .get(id)
        .and_then(|entity| entity.ammo())
        .map(|ammo| ammo.current())
        .unwrap_or(-1)
}

#[test]
fn counter_count_trigger_modifies_counter_and_attaches() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "AttachEffectTypes=Cnt,Trig\n\
         [Cnt]\nDuration=-1\nCounter.Mark=pool\nCounter.Num=5\nCounter.Max=10\n\
         [Trig]\nDuration=-1\nCountTrigger.Mark=pool\nCountTrigger.TriggeredTimes=1\n\
         CountTrigger.Num=4\nCountTrigger.Action=ADD\nCountTrigger.AttachEffects=Marked\n\
         [Marked]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, target, "Cnt"), 1);
    assert_eq!(ae_name_count(&sim, &rules, target, "Marked"), 1);
    assert_eq!(ae_name_count(&sim, &rules, target, "Trig"), 0);
    let counter = sim
        .entities()
        .get(target)
        .unwrap()
        .kratos_attach_effects()
        .instances
        .iter()
        .find(|instance| {
            instance.type_index == rules.kratos_attach_effect_types().index_of("Cnt").unwrap()
        })
        .and_then(|instance| instance.counter_value);
    assert_eq!(counter, Some(9.0));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, target, "Trig"), 0);
    assert_eq!(ae_name_count(&sim, &rules, target, "Marked"), 1);
}

#[test]
fn ammo_trigger_changes_ammo_and_ends_after_triggered_times() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "AttachEffectTypes=Trig\nAmmo=10\n\
         [Trig]\nDuration=-1\nAmmoTrigger.Range=0,10\nAmmoTrigger.TriggeredTimes=1\n\
         AmmoTrigger.Num=-4\nAmmoTrigger.Action=ADD\nAmmoTrigger.AttachEffects=Marked\n\
         [Marked]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n",
    );
    assert_eq!(ammo_now(&sim, target), 10);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ammo_now(&sim, target), 6);
    assert_eq!(ae_name_count(&sim, &rules, target, "Marked"), 1);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, target, "Trig"), 0);
}

#[test]
fn ammo_module_subtracts_max_ammo_and_watch_removes() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "AttachEffectTypes=UseAll\nAmmo=10\n\
         [UseAll]\nDuration=-1\nAmmo.Num=MAXAMMO\nAmmo.Action=SUB\nAmmo.RemoveWhenNum=0,0\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ammo_now(&sim, target), 0);
    assert_eq!(ae_name_count(&sim, &rules, target, "UseAll"), 0);
}

#[test]
fn stack_watch_triggers_attach_and_removes_watched_effect() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "AttachEffectTypes=Watch,Stacker\n\
         [Watch]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n\
         [Stacker]\nDuration=-1\nStack.Watch=Watch\nStack.Level=1\nStack.Condition=eq\n\
         Stack.TriggeredTimes=1\nStack.AttachEffects=Bonus\nStack.RemoveAll=yes\n\
         [Bonus]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, target, "Bonus"), 1);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, target, "Watch"), 0);
    assert_eq!(ae_name_count(&sim, &rules, target, "Stacker"), 0);
    assert_eq!(ae_name_count(&sim, &rules, target, "Bonus"), 1);
}

#[test]
fn counter_shield_reaction_consumes_count_and_zeroes_damage() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Shield\n\
         [Shield]\nDuration=-1\nCounter.Mark=shield\nCounter.Num=5\n\
         Counter.Reaction=SHIELD\nCounter.Reaction.Protect=1\nCounter.Reaction.Percent=1\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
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
    let counter = sim
        .entities()
        .get(target)
        .unwrap()
        .kratos_attach_effects()
        .instances
        .iter()
        .find(|instance| {
            instance.type_index
                == rules
                    .kratos_attach_effect_types()
                    .index_of("Shield")
                    .unwrap()
        })
        .and_then(|instance| instance.counter_value);
    assert_eq!(counter, Some(4.0));
}

#[test]
fn copy_takes_watched_effects_from_host_and_attaches_to_source() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=1\nAttachEffectTypes=Copier\nAffectShooter=no\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\nAttachEffectTypes=Gift\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\nAttachEffectTypes=Gift\n\
         [Gift]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n\
         [Copier]\nDuration=-1\nCopy.Enable=yes\nCopy.From=Target\n\
         Copy.AttachTo=Source\nCopy.Watch=Gift\nCopy.TriggeredTimes=1\n",
    ))
    .expect("rules");
    let copier_index = rules
        .kratos_attach_effect_types()
        .index_of("Copier")
        .unwrap();
    let copier = &rules.kratos_attach_effect_types().types()[copier_index];
    assert!(copier.copy.activation.enabled, "Copy.Enable=yes");
    assert_eq!(copier.copy.watch.watch, vec!["Gift".to_string()]);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_31);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    // FIRER has a different source for its own Gift; copying must land on firer.
    let _ = firer;
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, target, "Gift"), 1);
    // Detonate attaches Copier to TARGET with FIRER as source (AffectShooter=no).
    detonate(&mut sim, &rules, firer, target);
    assert_eq!(ae_name_count(&sim, &rules, target, "Copier"), 1);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, target, "Copier"), 0);
    assert!(ae_name_count(&sim, &rules, firer, "Gift") >= 1);
}

#[test]
fn trace_attaches_effect_and_removes_target_effect() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=1\nAttachEffectTypes=Tracker\nAffectShooter=no\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\nAttachEffectTypes=Gift\n\
         [Gift]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n\
         [Seen]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n\
         [Tracker]\nDuration=-1\nTrace.Enable=yes\nTrace.From=Target\n\
         Trace.AttachTo=Source\nTrace.AttachFrom=InitialSource\nTrace.AttachEffects=Seen\n\
         Trace.RemoveEffectsTarget=Gift\nTrace.TriggeredTimes=1\n",
    ))
    .expect("rules");
    let tracker_index = rules
        .kratos_attach_effect_types()
        .index_of("Tracker")
        .unwrap();
    let tracker = &rules.kratos_attach_effect_types().types()[tracker_index];
    assert!(tracker.trace.activation.enabled, "Trace.Enable=yes");
    assert_eq!(tracker.trace.attach_effects, vec!["Seen".to_string()]);
    assert_eq!(
        tracker.trace.remove_effects_target,
        vec!["Gift".to_string()]
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_32);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, target, "Gift"), 1);
    detonate(&mut sim, &rules, firer, target);
    assert_eq!(ae_name_count(&sim, &rules, target, "Tracker"), 1);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, firer, "Seen"), 1);
    assert_eq!(ae_name_count(&sim, &rules, target, "Tracker"), 0);
    // The pending removal lands after the pass; the ended instance is retained
    // until the next pass and is then dropped.
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_name_count(&sim, &rules, target, "Gift"), 0);
}

#[test]
fn vampire_heals_the_attacker_for_real_damage_and_ends_at_triggered_times() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=0.4\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\nAttachEffectTypes=Bat\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
         [Bat]\nDuration=-1\nVampire.Percent=0.5\nVampire.TriggeredTimes=1\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_33);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 25, 25, 0, &rules)
        .expect("target");
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    sim.entities_mut_for_test()
        .health_mut(firer)
        .unwrap()
        .set(400);
    let position = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let warhead_type = rules.warhead("WH").expect("warhead");
    let warhead_id = sim.intern("WH");
    let owner = sim.entities().get(firer).unwrap().owner();
    crate::sim::combat::world_receiver::apply_area_damage(
        &mut sim,
        &rules,
        None,
        ProjectileCoord::new(position.x, position.y, position.z),
        100,
        warhead_type,
        false,
        (firer, Some(owner), warhead_id),
        &mut FrameEffects::empty(),
    );
    assert_eq!(
        sim.entities().health(firer).map(|health| health.current()),
        Some(450),
        "healed 50% of the 100 real damage"
    );
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_count(&sim, firer), 0, "TriggeredTimes=1 ends Bat");
}

#[test]
fn body_spin_turns_the_body_heading_each_frame() {
    let rules = rules_with("", "[Spinner]\nDuration=-1\nBodySpin.Speed=1024\n");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_34);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    sim.entities_mut_for_test()
        .body_facing_mut_for_test(id)
        .unwrap()
        .snap(0, 0);
    let _ = sim.kratos_ae_attach_one(
        id,
        "Spinner",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    let facing = sim.entities().body_facing(id).unwrap();
    assert_eq!(facing.destination(), 1024);
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    let facing = sim.entities().body_facing(id).unwrap();
    assert_eq!(facing.destination(), 2048);
}

#[test]
fn damage_reaction_reduce_scales_incoming_damage() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Guard\n[Guard]\nDuration=-1\nDamageReaction.Mode=REDUCE\nDamageReaction.Chance=1\nDamageReaction.ReducePercent=0.5\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(450)
    );
}

#[test]
fn damage_reaction_evasion_zeroes_the_hit_without_the_minimum_one() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Dodge\n[Dodge]\nDuration=-1\nDamageReaction.Mode=EVASION\nDamageReaction.Chance=1\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(500)
    );
}

#[test]
fn damage_reaction_uses_elite_override_and_resets_times_on_rank_change() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Guard\n[Guard]\nDuration=-1\nDamageReaction.Mode=REDUCE\nDamageReaction.Chance=1\nDamageReaction.ReducePercent=0.5\nDamageReaction.TriggeredTimes=3\nDamageReaction.EliteMode=EVASION\nDamageReaction.EliteChance=1\nDamageReaction.EliteTriggeredTimes=2\nDamageReaction.EliteResetTimes=yes\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(400)
    );
    sim.entities_mut_for_test()
        .get_mut(target)
        .unwrap()
        .veterancy
        .set_elite();
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(400),
        "elite ResetTimes cleared the rookie count so EVASION blocks this hit"
    );
}

#[test]
fn damage_reaction_prevent_compares_the_armor_estimated_real_damage() {
    let (mut sim, rules, firer, target) = scene(
        "Verses=50%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        "AttachEffectTypes=CheatDeath\n[CheatDeath]\nDuration=-1\nDamageReaction.Mode=PREVENT\nDamageReaction.Chance=1\nDamageReaction.TriggeredAttachEffects=Tag\n[Tag]\nDuration=-1\nMark.Names=Tagged\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    sim.entities_mut_for_test()
        .health_mut(target)
        .unwrap()
        .set(70);
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(20),
        "raw 100 is lethal but half-resisted 50 is not"
    );
    assert_eq!(ae_count(&sim, target), 1, "CheatDeath stays untriggered");
}

#[test]
fn damage_reaction_fortitude_clamps_and_prevent_ends_at_triggered_times() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Clamp\n[Clamp]\nDuration=-1\nDamageReaction.Mode=FORTITUDE\nDamageReaction.Chance=1\nDamageReaction.FortitudeMax=30\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(470)
    );

    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=CheatDeath\n[CheatDeath]\nDuration=-1\nDamageReaction.Mode=PREVENT\nDamageReaction.Chance=1\nDamageReaction.TriggeredTimes=1\nDamageReaction.TriggeredAttachEffects=Tag\n[Tag]\nDuration=-1\nMark.Names=Tagged\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    sim.entities_mut_for_test()
        .health_mut(target)
        .unwrap()
        .set(50);
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(50)
    );
    assert_eq!(ae_count(&sim, target), 2, "triggered effect attached");
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_count(&sim, target), 1, "TriggeredTimes ends CheatDeath");
}

#[test]
fn damage_control_reduce_and_fortitude_set_rewrite_damage() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Soft\n[Soft]\nDuration=-1\nDamageControl.Mode=REDUCE\nDamageControl.Value=30\nDamageControl.Chance=1\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(430)
    );

    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=SetFive\n[SetFive]\nDuration=-1\nDamageControl.Mode=FORTITUDE\nDamageControl.Value=50\nDamageControl.FortitudeCompare=GT\nDamageControl.FortitudeAction=SET\nDamageControl.FortitudeTarget=5\nDamageControl.Chance=1\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(495)
    );
}

#[test]
fn damage_reaction_anim_spawns_and_respects_anim_delay() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Guard\n[Guard]\nDuration=-1\nDamageReaction.Mode=REDUCE\nDamageReaction.Chance=1\nDamageReaction.ReducePercent=0.5\nDamageReaction.Anim=FLASH\nDamageReaction.AnimDelay=10\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(sim.anims().count(), 0);
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.anims().count(),
        1,
        "DamageReaction.Anim spawns when the reaction triggers"
    );
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.anims().count(),
        1,
        "DamageReaction.AnimDelay blocks another response anim on the same tick"
    );
}

#[test]
fn damage_control_anim_uses_anim_flh_relative_to_the_host() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Soft\n[Soft]\nDuration=-1\nDamageControl.Mode=REDUCE\nDamageControl.Value=30\nDamageControl.Chance=1\nDamageControl.Anim=FLASH\nDamageControl.AnimFLH=100,0,0\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    let spawned = sim
        .anims()
        .find_map(|(_, anim)| {
            (sim.interner().resolve(anim.type_id()) == "FLASH").then_some(anim.world_coord())
        })
        .expect("DamageControl.Anim spawned");
    assert_eq!(
        [spawned.x, spawned.y, spawned.z],
        [0, -100, 0],
        "AnimFLH rotates with the body facing from GetCoords; the owned anim stores host-relative coords"
    );
}

#[test]
fn damage_control_uses_elite_override_and_resets_times_on_rank_change() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Guard\n[Guard]\nDuration=-1\nDamageControl.Mode=REDUCE\nDamageControl.Value=30\nDamageControl.Chance=1\nDamageControl.TriggeredTimes=3\nDamageControl.EliteMode=EVASION\nDamageControl.EliteValue=1.0\nDamageControl.EliteChance=1\nDamageControl.EliteTriggeredTimes=2\nDamageControl.EliteResetTimes=yes\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(360)
    );
    sim.entities_mut_for_test()
        .get_mut(target)
        .unwrap()
        .veterancy
        .set_elite();
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(360),
        "elite data is selected and ResetTimes cleared the rookie count"
    );
}

#[test]
fn damage_control_evasion_and_prevent_regroup() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Dodge\n[Dodge]\nDuration=-1\nDamageControl.Mode=EVASION\nDamageControl.Value=1.0\nDamageControl.Chance=1\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(500)
    );

    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Regroup\n[Regroup]\nDuration=-1\nDamageControl.Mode=PREVENT\nDamageControl.Chance=1\nDamageControl.IMustRegroupMyForces=yes\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    sim.entities_mut_for_test()
        .health_mut(target)
        .unwrap()
        .set(50);
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(1)
    );
}

#[test]
fn revenge_reduces_self_damage_and_attaches_effect_to_attacker() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Thorns\n[Thorns]\nDuration=-1\nRevenge.Chance=1\nRevenge.Realtime=yes\nRevenge.DamageSelfPercent=0.5\nRevenge.AttachEffects=Tag\n[Tag]\nDuration=-1\nMark.Names=Tagged\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(450)
    );
    assert_eq!(ae_count(&sim, firer), 1, "attacker receives Tag");
}

#[test]
fn revenge_reflects_damage_to_the_attacker() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Thorns\n[Thorns]\nDuration=-1\nRevenge.Chance=1\nRevenge.Realtime=yes\nRevenge.DamageSelfPercent=0.5\nRevenge.DamageEnemyPercent=1.0\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(450)
    );
    let mut effects = FrameEffects::empty();
    sim.apply_call_follow_ups(&rules, &mut effects);
    assert_eq!(
        sim.entities().health(firer).map(|health| health.current()),
        Some(400),
        "100 real damage is reflected to the attacker"
    );
}

#[test]
fn revenge_weapon_index_fires_the_revengers_own_slot_at_the_attacker() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Primary=GUN\nAttachEffectTypes=Thorns\n[Thorns]\nDuration=-1\nRevenge.Chance=1\nRevenge.Realtime=yes\nRevenge.WeaponIndex=0\n",
    );
    let types = rules.kratos_attach_effect_types().types();
    let thorns = types
        .iter()
        .find(|ty| ty.name.eq_ignore_ascii_case("Thorns"))
        .expect("Thorns");
    assert_eq!(thorns.revenge.weapon_index, 0);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let target_kind = crate::sim::combat::TargetKind::Entity(firer);
    let desired = crate::sim::movement::turret::facing_toward_target(
        sim.entities().get(target).unwrap(),
        &target_kind,
        sim.entities(),
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
    )
    .expect("aim direction");
    let frame = sim.session.binary_frame();
    if let Some((entity, body_facing)) = sim.substrate.entities.get_mut_with_body_facing(target) {
        body_facing.set(desired, frame);
        if let Some(barrel) = entity.barrel_facing.as_mut() {
            barrel.set(desired, frame);
        }
    }
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert!(
        sim.entities()
            .get(target)
            .unwrap()
            .kratos_attach_effects()
            .instances[0]
            .counters
            .contains_key("revenge:trigger"),
        "revenge triggered"
    );
    assert!(
        sim.entities().health(firer).unwrap().current() < 500 || !sim.projectiles.is_empty(),
        "revenger fired its primary weapon slot back at the attacker"
    );
}

#[test]
fn revenge_custom_types_fire_without_a_host_weapon_slot() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Thorns\n[Thorns]\nDuration=-1\nRevenge.Chance=1\nRevenge.Realtime=yes\nRevenge.Types=GUN\n",
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert!(
        sim.entities().health(firer).unwrap().current() < 500 || !sim.projectiles.is_empty(),
        "revenge custom Types fired GUN at the attacker without needing Primary/Secondary"
    );
}

#[test]
fn turret_spin_turns_the_barrel_heading_each_frame() {
    let rules = rules_with("", "[Spinner]\nDuration=-1\nTurretSpin.Speed=512\n");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_35);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    sim.substrate.entities.get_mut(id).unwrap().barrel_facing =
        Some(crate::sim::movement::facing_class::FacingClass::new(0, 5));
    let _ = sim.kratos_ae_attach_one(
        id,
        "Spinner",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .barrel_facing
            .unwrap()
            .destination(),
        512
    );
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .barrel_facing
            .unwrap()
            .destination(),
        1024
    );
}

#[test]
fn broadcast_attaches_effect_to_targets_in_range() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Relay]\nDuration=-1\nBroadcast.Types=Buff\nBroadcast.RangeMax=5\nBroadcast.Rate=0\nBroadcast.AffectsEnemies=yes\n[Buff]\nDuration=-1\nStatus.FirepowerMultiplier=2\n",
    );
    let _ = sim.kratos_ae_attach_one(
        firer,
        "Relay",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    assert_eq!(ae_count(&sim, target), 1);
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

#[test]
fn teleport_moves_the_host_by_move_to_offsets() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Warp]\nDuration=-1\nTeleport.Enable=yes\nTeleport.MoveTo=0,512,0\n",
    );
    let before = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let _ = sim.kratos_ae_attach_one(
        target,
        "Warp",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let after = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let dx = i64::from(after.x) - i64::from(before.x);
    let dy = i64::from(after.y) - i64::from(before.y);
    assert_eq!(
        dx * dx + dy * dy,
        512 * 512,
        "MoveTo F/L/H offset is applied"
    );
}

#[test]
fn scatter_sets_a_destination_cell_from_move_to_flh() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Advance]\nDuration=-1\nScatter.Enable=yes\nScatter.MoveToFLH=0,512,0\n",
    );
    let before = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let _ = sim.kratos_ae_attach_one(
        target,
        "Advance",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let target_entity = sim.entities().get(target).unwrap();
    let nav = target_entity.navigation.nav_com();
    assert!(matches!(
        nav,
        Some(crate::sim::components::NavTargetRef::Cell { .. })
    ));
    if let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) = nav {
        let destination = crate::sim::sim_geo::DriveCoord {
            x: i32::from(rx) * 256 + 128,
            y: i32::from(ry) * 256 + 128,
            z: before.z,
        };
        let dx = i64::from(destination.x) - i64::from(before.x);
        let dy = i64::from(destination.y) - i64::from(before.y);
        assert_eq!(
            (dx, dy),
            (-512, 0),
            "2-cell left offset resolves to the destination cell"
        );
    }
}

#[test]
fn black_hole_pulls_enemy_units_toward_the_host() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Pull]\nDuration=-1\nBlackHole.Range=5\nBlackHole.CaptureSpeed=10\nBlackHole.AffectsCivilian=yes\n",
    );
    let before = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let attached = sim.kratos_ae_attach_one(
        firer,
        "Pull",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(
        matches!(
            attached,
            crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
                | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
        ),
        "Pull loads into the Kratos AE catalog"
    );
    assert_eq!(ae_count(&sim, firer), 1);
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    let after = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    assert!(after.x < before.x, "enemy target is pulled toward the host");
    assert_eq!(after.y, before.y);
}

#[test]
fn black_hole_skips_civilian_hosts() {
    let (mut sim, rules, firer, _target) = scene(
        "",
        "[Pull]\nDuration=-1\nBlackHole.Range=5\nBlackHole.CaptureSpeed=10\n\
         BlackHole.DeactiveWhenCivilian=yes\n",
    );
    let name = sim.intern("Neutral");
    let country = sim.intern("Civilian");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            name,
            2,
            Some(country),
            false,
            0,
            10,
        ));
    let host = sim
        .spawn_object("TARGET", "Neutral", 22, 20, 0, &rules)
        .expect("civilian host");
    let before = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(firer).unwrap().position,
    );
    sim.kratos_ae_attach_one(
        host,
        "Pull",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(host, &rules, &mut FrameEffects::empty());
    let after = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(firer).unwrap().position,
    );
    assert_eq!(
        (after.x, after.y),
        (before.x, before.y),
        "DeactiveWhenCivilian=yes suppresses pull on a Civilian-side owner"
    );
}

#[test]
fn gift_box_spawns_its_gift_when_the_host_dies() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Box]\nDuration=-1\nGiftBox.OpenWhenDestroyed=yes\nGiftBox.Types=GIFT\nGiftBox.Nums=1\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "Box",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 1000);
    let gifts = sim
        .entities()
        .iter_sorted()
        .filter(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .count();
    assert_eq!(gifts, 1, "death opens the gift box and spawns its carrier");
}

#[test]
fn gift_box_base_dynamic_fills_the_elite_list_too() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Box]\nDuration=-1\nGiftBox.OpenWhenDestroyed=yes\nGiftBox.Dynamic=yes\n\
         GiftBox.EliteDynamic=no\nGiftBox.EliteTypes=GIFT\nGiftBox.Nums=1\n",
    );
    sim.entities_mut_for_test()
        .get_mut(target)
        .unwrap()
        .veterancy
        .set_elite();
    sim.kratos_ae_attach_one(
        target,
        "Box",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 1000);
    let spawned: Vec<String> = sim
        .entities()
        .iter_sorted()
        .filter(|(id, _)| *id != target && *id != firer)
        .map(|(_, entity)| sim.interner.resolve(entity.type_ref()).to_owned())
        .collect();
    assert_eq!(
        spawned,
        vec!["TARGET".to_owned()],
        "base Dynamic fills Data.Gifts and EliteData.Gifts, overriding EliteTypes"
    );
}

#[test]
fn destroy_anim_plays_its_animation_when_the_host_dies() {
    let (mut sim, rules, firer, target) =
        scene("", "[Kaboom]\nDuration=-1\nDestroyAnim.Types=BOOM\n");
    let attached = sim.kratos_ae_attach_one(
        target,
        "Kaboom",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 1000);
    assert_eq!(
        sim.anims().count(),
        1,
        "death spawns the configured destroy animation"
    );
}

/// Clicking a unit draws its voice from the Main generator on that player's
/// machine alone, so nothing that changes the match may be rolled on it.
#[test]
fn what_one_player_clicks_never_changes_a_kratos_roll() {
    const EIGHT_HITS: &[i32] = &[10; 8];
    const DEATH: &[i32] = &[1000];
    // What is rolled, by which keys, whether the attacker carries the effect,
    // and the damage of each hit on the target.
    let rolls = [
        (
            "a dodge",
            "DamageReaction.Mode=EVASION\nDamageReaction.Chance=0.5\n",
            false,
            EIGHT_HITS,
        ),
        (
            "damage control",
            "DamageControl.Mode=EVASION\nDamageControl.Value=1.0\nDamageControl.Chance=0.5\n",
            false,
            EIGHT_HITS,
        ),
        (
            "revenge",
            "Revenge.Chance=0.5\nRevenge.Realtime=yes\nRevenge.DamageSelfPercent=0.5\n",
            false,
            EIGHT_HITS,
        ),
        (
            "a vampire's heal",
            "Vampire.Percent=0.5\nVampire.Chance=0.5\n",
            true,
            EIGHT_HITS,
        ),
        (
            "how many gifts",
            "GiftBox.OpenWhenDestroyed=yes\nGiftBox.Types=GIFT\nGiftBox.Nums=8\nGiftBox.Chances=0.5\n",
            false,
            DEATH,
        ),
        (
            "which gifts",
            "GiftBox.OpenWhenDestroyed=yes\nGiftBox.Types=GIFT,BLOCKER\nGiftBox.Nums=8\nGiftBox.RandomType=yes\n",
            false,
            DEATH,
        ),
        (
            "a random gift's chance",
            "GiftBox.OpenWhenDestroyed=yes\nGiftBox.Types=GIFT\nGiftBox.Nums=8\nGiftBox.RandomType=yes\nGiftBox.Chances=0.5\n",
            false,
            DEATH,
        ),
        (
            "a gift's cell",
            "GiftBox.OpenWhenDestroyed=yes\nGiftBox.Types=GIFT\nGiftBox.Nums=1\nGiftBox.RandomRange=3\n",
            false,
            DEATH,
        ),
        (
            "a destroy animation",
            "DestroyAnim.Types=BOOM,FLASH\nDestroyAnim.Random=yes\n",
            false,
            DEATH,
        ),
    ];
    // The match's hash, and what the rolls decided. The hash also holds the
    // shared generator, so only the second part can show that it decides.
    let outcome = |keys: &str, attacker_carries: bool, hits: &[i32], clicks: u32, shared: u32| {
        let (mut sim, rules, firer, target) = scene("", &format!("[Luck]\nDuration=-1\n{keys}"));
        // The hash tells names apart by the order they were first used in.
        for name in ["BOOM", "FLASH"] {
            sim.intern(name);
        }
        let carrier = if attacker_carries { firer } else { target };
        sim.kratos_ae_attach_one(
            carrier,
            "Luck",
            crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
            &rules,
        );
        sim.update_kratos_attach_effects(carrier, &rules, &mut FrameEffects::empty());
        assert_eq!(ae_count(&sim, carrier), 1, "{keys}");
        sim.entities_mut_for_test()
            .health_mut(firer)
            .unwrap()
            .set(200);
        for _ in 0..clicks {
            sim.main_rng.next_u32();
        }
        for _ in 0..shared {
            sim.scenario_rng.next_u32();
        }
        for &damage in hits {
            detonate_with_damage(&mut sim, &rules, firer, target, damage);
        }
        let units: Vec<_> = sim
            .entities()
            .iter_sorted()
            .map(|(id, unit)| {
                let health = sim.entities().health(id).map(|health| health.current());
                (
                    unit.type_ref(),
                    unit.position.rx(),
                    unit.position.ry(),
                    health,
                )
            })
            .collect();
        let anims: Vec<_> = sim.anims().map(|(_, anim)| anim.type_id()).collect();
        (sim.state_hash(), (units, anims))
    };
    let (mut by_clicks, mut not_by_shared) = (Vec::new(), Vec::new());
    for (rolled, keys, attacker_carries, hits) in rolls {
        let play = |clicks, shared| outcome(keys, attacker_carries, hits, clicks, shared);
        let (hash, decided) = play(0, 0);
        if (1..=8).any(|clicks| play(clicks, 0).0 != hash) {
            by_clicks.push(rolled);
        }
        if (1..=8).all(|shared| play(0, shared).1 == decided) {
            not_by_shared.push(rolled);
        }
    }
    assert!(by_clicks.is_empty(), "a click changes {by_clicks:?}");
    assert!(
        not_by_shared.is_empty(),
        "the shared generator does not decide {not_by_shared:?}"
    );
}

/// A unit at rest skips most of its turn, except on the machine where one of
/// its voice lines waits to be played. Kratos effects count their carrier's
/// turns, so a carrier must not rest: its effects would stand still, and in an
/// online match they would run on for one player alone.
#[test]
fn kratos_effects_run_on_while_their_carrier_has_nothing_to_do() {
    let rules = rules_with(
        "",
        "AttachEffectTypes=Brief\n\
         [Brief]\nDuration=20\n\
         [InfantryTypes]\n0=SOLDIER\n\
         [SOLDIER]\nStrength=125\nArmor=none\nSpeed=4\nSpeedType=Foot\nMovementZone=Infantry\n",
    );
    // The frame each carrier's effect ended on, and the match's hash per frame.
    let play = |streams: bool, rests: bool, voices_wait: bool| {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_20);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.separate_turn_streams(streams);
        sim.sleep_idle_objects(rests);
        let spawn = |sim: &mut Simulation, name: &str, house: &str, cell: u16| {
            sim.spawn_object(name, house, cell, cell, 0, &rules)
                .expect(name)
        };
        // A house without a building loses on the first frame.
        spawn(&mut sim, "BOXHOST", "Russians", 28);
        let mut carriers = vec![
            spawn(&mut sim, "GIFT", "Americans", 6),
            spawn(&mut sim, "SOLDIER", "Americans", 10),
            spawn(&mut sim, "BOXHOST", "Americans", 14),
            spawn(&mut sim, "GIFT", "Americans", 24),
        ];
        let frame = |sim: &mut Simulation| {
            sim.advance_app_frame(
                &[],
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("an ordinary frame");
        };
        let mut rested = vec![false; carriers.len()];
        for _ in 0..90 {
            frame(&mut sim);
            for (rested, &id) in rested.iter_mut().zip(&carriers) {
                *rested |=
                    sim.substrate.entities.sleeps_until(id).is_some() || sim.steady_for_test(id);
            }
        }
        assert_eq!(rested, vec![rests; carriers.len()], "without an effect");
        // The first three are given the effect. The others get it from their
        // type: one becomes that type, and one is new.
        for &id in &carriers[..3] {
            sim.kratos_ae_attach_one(
                id,
                "Brief",
                crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
                &rules,
            );
        }
        let target = crate::rules::superweapon_type::DeliveryType {
            category: crate::rules::object_type::ObjectCategory::Vehicle,
            id: "TARGET".to_owned(),
        };
        assert!(sim.convert_techno_type(
            carriers[3],
            &target,
            &rules,
            &mut FrameEffects::default()
        ));
        carriers.push(spawn(&mut sim, "TARGET", "Americans", 20));
        let mut started = vec![false; carriers.len()];
        let mut ended = vec![None; carriers.len()];
        let mut hashes = Vec::new();
        for n in 1..=40 {
            if voices_wait {
                sim.prepare_unit_voice_visits(carriers.iter().copied().collect());
            }
            frame(&mut sim);
            for (at, &id) in carriers.iter().enumerate() {
                let carries = ae_count(&sim, id) > 0;
                started[at] |= carries;
                if started[at] && !carries && ended[at].is_none() {
                    ended[at] = Some(n);
                }
            }
            hashes.push(sim.state_hash());
        }
        (ended, hashes)
    };
    // Real matches give each turn its own dice and plan the turns side by side.
    for streams in [false, true] {
        let awake = play(streams, false, false);
        assert!(awake.0.iter().all(Option::is_some), "{:?}", awake.0);
        let (at_rest, voices_wait) = (play(streams, true, false), play(streams, true, true));
        assert_eq!([&at_rest.0, &voices_wait.0], [&awake.0, &awake.0]);
        assert!(at_rest.1 == awake.1, "the match differs while they rest");
        assert!(voices_wait.1 == awake.1, "the match differs with a voice");
    }
}

#[test]
fn attack_beacon_recruits_a_nearby_idle_unit_to_target_the_host() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Beacon]\nDuration=-1\nAttackBeacon.Enable=yes\n\
         AttackBeacon.Force=yes\nAttackBeacon.RangeMax=5\n\
         AttackBeacon.DeactiveWhenCivilian=no\n",
    );
    let recruit = sim
        .spawn_object("FIRER", "Russians", 22, 20, 0, &rules)
        .expect("recruit");
    let attached = sim.kratos_ae_attach_one(
        target,
        "Beacon",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let target_kind = sim
        .entities()
        .hot_of(recruit)
        .expect("recruit hot row")
        .attack_target()
        .target();
    assert_eq!(
        target_kind,
        Some(crate::sim::combat::TargetKind::Entity(target)),
        "recruited unit targets the beacon host"
    );
    assert!(
        sim.entities()
            .get(recruit)
            .expect("recruit")
            .kratos_attach_effects()
            .attack_beacon_recruited,
        "recruitment sets TechnoStatus::AttackBeaconRecruited"
    );
    let mut effects = FrameEffects::empty();
    sim.kratos_ae_on_fire_target(
        recruit,
        0,
        (22, 20),
        (20, 20),
        crate::sim::combat::TargetKind::Entity(target),
        false,
        &rules,
        None,
        &mut effects,
    );
    assert_eq!(
        sim.entities()
            .hot_of(recruit)
            .expect("recruit hot row")
            .attack_target()
            .target(),
        None,
        "OnFire_AttackBeaconRecruit clears the forced target after one shot"
    );
    assert!(
        !sim.entities()
            .get(recruit)
            .expect("recruit")
            .kratos_attach_effects()
            .attack_beacon_recruited,
        "the recruited flag clears on fire"
    );
}

#[test]
fn animation_active_plays_on_start() {
    let (mut sim, rules, _firer, target) = scene("", "[Glow]\nDuration=-1\nActiveAnim=FLASH\n");
    let attached = sim.kratos_ae_attach_one(
        target,
        "Glow",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.anims().count(),
        1,
        "ActiveAnim spawns when the effect starts"
    );
}

#[test]
fn animation_idle_is_killed_and_done_plays_when_the_effect_ends() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Ring]\nDuration=2\nAnim.Idle.Type=FLASH\nDoneAnim=BOOM\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "Ring",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.anims().count(),
        1,
        "IdleAnim spawns while the effect runs"
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.anims().count(),
        1,
        "ending kills IdleAnim and leaves only DoneAnim"
    );
}

#[test]
fn animation_idle_remove_in_cloak_hides_and_respawns() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[CloakAnim]\nDuration=-1\nAnim.Idle.Type=BOOM\nAnim.Idle.RemoveInCloak=yes\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "CloakAnim",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(sim.anims().count(), 1, "idle animation shows while visible");
    sim.substrate.entities.install_cloak_state(target, 10, true);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.anims().count(),
        0,
        "cloaking kills the idle animation with RemoveInCloak"
    );
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .install_cloak(None);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.anims().count(),
        1,
        "uncloaking recreates the idle animation"
    );
}

#[test]
fn animation_translucent_in_cloak_fades_and_restores_idle_anim() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[CloakFade]\nDuration=-1\nAnim.Idle.Type=BOOM\nAnim.Idle.RemoveInCloak=no\nAnim.Idle.TranslucentInCloak=yes\n",
    );
    sim.kratos_ae_attach_one(
        target,
        "CloakFade",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let anim_id = *sim
        .anims()
        .find_map(|(id, _)| Some(id))
        .expect("idle animation spawned");
    assert!(
        !sim.substrate
            .anims
            .get(anim_id)
            .unwrap()
            .draw_runtime()
            .kratos_translucent
    );
    sim.substrate.entities.install_cloak_state(target, 10, true);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert!(
        sim.substrate
            .anims
            .get(anim_id)
            .unwrap()
            .draw_runtime()
            .kratos_translucent,
        "cloaking with RemoveInCloak=no turns the idle anim translucent"
    );
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .install_cloak(None);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert!(
        !sim.substrate
            .anims
            .get(anim_id)
            .unwrap()
            .draw_runtime()
            .kratos_translucent,
        "uncloaking restores opacity"
    );
}

#[test]
fn animation_visibility_limits_idle_anim_to_relation() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[OwnerOnly]\nDuration=-1\nAnim.Idle.Type=BOOM\nAnim.Idle.Visibility=OWNER\n",
    );
    sim.kratos_ae_attach_one(
        target,
        "OwnerOnly",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let (owner_house, enemy_house) = (
        sim.entities().get(target).unwrap().owner(),
        sim.entities().get(firer).unwrap().owner(),
    );
    assert_ne!(owner_house, enemy_house);
    let (_, anim) = sim.anims().next().expect("idle animation spawned");
    assert_eq!(anim.kratos_visibility(), 1);
    assert!(crate::sim::anim_class::anim_kratos_visible_to(
        anim,
        Some(owner_house),
        sim.interner(),
        sim.house_alliances(),
    ));
    assert!(!crate::sim::anim_class::anim_kratos_visible_to(
        anim,
        Some(enemy_house),
        sim.interner(),
        sim.house_alliances(),
    ));
}

#[test]
fn animation_offset_uses_body_facing_or_world_axes() {
    for (is_on_world, body_facing) in [(false, 0x8000), (true, 0x8000)] {
        let (mut sim, rules, _firer, target) = scene(
            "",
            &format!(
                "[Glow]\nDuration=-1\nAnim.Active.Type=FLASH\nAnim.Active.Offset=100,0,0\nAnim.Active.IsOnWorld={}\n",
                if is_on_world { "yes" } else { "no" }
            ),
        );
        *sim.entities_mut_for_test()
            .body_facing_mut_for_test(target)
            .unwrap() = crate::sim::movement::FacingClass::new(body_facing, 4);
        sim.kratos_ae_attach_one(
            target,
            "Glow",
            crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
            &rules,
        );
        sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
        let spawned = sim
            .anims()
            .find_map(|(_, anim)| {
                (sim.interner().resolve(anim.type_id()) == "FLASH").then_some(anim.world_coord())
            })
            .expect("ActiveAnim spawned");
        let expected = if is_on_world {
            [0, -100]
        } else {
            let rotated = crate::util::native_trig::facing_step_world_xy([0, 0], body_facing, 100);
            assert_ne!(
                rotated,
                [0, -100],
                "body facing must rotate the offset away from the world axes"
            );
            rotated
        };
        assert_eq!(
            [spawned.x, spawned.y],
            expected,
            "IsOnWorld={is_on_world} relative offset"
        );
        assert_eq!(spawned.z, 0);
    }
}

#[test]
fn animation_offset_on_turret_rotates_with_the_turret_facing() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Glow]\nDuration=-1\nAnim.Active.Type=FLASH\nAnim.Active.Offset=100,0,0\nAnim.Active.IsOnTurret=yes\n",
    );
    *sim.entities_mut_for_test()
        .body_facing_mut_for_test(target)
        .unwrap() = crate::sim::movement::FacingClass::new(0x8000, 4);
    sim.entities_mut_for_test()
        .get_mut(target)
        .unwrap()
        .barrel_facing = Some(crate::sim::movement::FacingClass::new(0x4000, 4));
    sim.kratos_ae_attach_one(
        target,
        "Glow",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let spawned = sim
        .anims()
        .find_map(|(_, anim)| {
            (sim.interner().resolve(anim.type_id()) == "FLASH").then_some(anim.world_coord())
        })
        .expect("ActiveAnim spawned");
    assert_eq!([spawned.x, spawned.y], [100, 0]);
}

#[test]
fn animation_hit_plays_when_the_host_receives_damage() {
    let (mut sim, rules, firer, target) = scene("", "[Ward]\nDuration=-1\nHitAnim=FLASH\n");
    let attached = sim.kratos_ae_attach_one(
        target,
        "Ward",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 10);
    assert_eq!(
        sim.anims().count(),
        1,
        "HitAnim spawns when the host takes damage"
    );
}

#[test]
fn damage_self_warhead_anim_plays_when_it_triggers() {
    let (mut sim, rules, _firer, target) = scene(
        "AnimList=FLASH\n",
        "[SelfBurn]\nDuration=-1\nDamageSelf.Damage=10\n\
         DamageSelf.ROF=100\nDamageSelf.Warhead=WH\nDamageSelf.WarheadAnim=yes\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "SelfBurn",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.anims().count(),
        1,
        "DamageSelf.WarheadAnim plays the warhead's animation"
    );
}

#[test]
fn fire_super_launches_on_a_matching_shot_and_honours_reload_and_trigger_limit() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SuperWeaponTypes]\n0=STRIKE\n\
         [STRIKE]\nType=GenericWarhead\nIsPowered=no\nRechargeTime=100\nSW.Warhead=WH\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\nAttachEffectTypes=Fire\n\
         [Fire]\nDuration=-1\nFireSuperWeapon.Types=STRIKE\n\
         FireSuperWeapon.Chances=1\nFireSuperWeapon.Reload=2\nFireSuperWeapon.TriggeredTimes=2\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_23);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    let owner = sim.entities().get(id).unwrap().owner();
    let frame = sim.session.binary_frame();
    crate::sim::superweapon::construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        frame,
        &rules,
        owner,
        false,
    );
    let sw_id = sim.intern("STRIKE");
    assert!(!sim.super_weapons[&owner][&sw_id].is_ready());
    let mut effects = FrameEffects::empty();
    sim.kratos_ae_on_fire(id, 0, (20, 20), (21, 20), &rules, None, &mut effects);
    assert!(
        !sim.super_weapons[&owner][&sw_id].is_ready(),
        "stock Launch consumes readiness"
    );
    let state = sim.entities().get(id).unwrap().kratos_attach_effects();
    assert_eq!(state.instances[0].trigger_count, 1);
    assert_eq!(state.instances[0].fire_super_reload, 2);
    // Reload blocks another launch until two attached-effect frames pass.
    sim.kratos_ae_on_fire(id, 0, (20, 20), (21, 20), &rules, None, &mut effects);
    assert_eq!(
        sim.entities()
            .get(id)
            .unwrap()
            .kratos_attach_effects()
            .instances[0]
            .trigger_count,
        1
    );
    sim.update_kratos_attach_effects(id, &rules, &mut effects);
    sim.update_kratos_attach_effects(id, &rules, &mut effects);
    // WeaponIndex defaults to -1, so a secondary-slot shot also matches.
    sim.kratos_ae_on_fire(id, 1, (20, 20), (21, 20), &rules, None, &mut effects);
    let state = sim.entities().get(id).unwrap().kratos_attach_effects();
    assert_eq!(state.instances[0].trigger_count, 2);
    assert!(state.instances[0].ended, "TriggeredTimes=2 ends the effect");
}

#[test]
fn attach_money_gates_check_source_house_balance() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AttachEffectTypes=Costly,ReceiverCost,ReceiverCap\n\
         [Costly]\nDuration=-1\nAttachNeedMoney=100\n\
         [ReceiverCost]\nDuration=-1\nReceiverNeedMoney=50\n\
         [ReceiverCap]\nDuration=-1\nReceiverNeedMoney=-50\n",
    );
    let owner = sim.entities().get(firer).unwrap().owner();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(50);
    let ctx = crate::sim::kratos_attach_effect::KratosAeAttachContext {
        source_entity: Some(firer),
        ..Default::default()
    };
    let filtered = |result| {
        matches!(
            result,
            crate::sim::kratos_attach_effect::KratosAeAttachResult::Filtered
                | crate::sim::kratos_attach_effect::KratosAeAttachResult::Disabled
        )
    };
    assert!(filtered(
        sim.kratos_ae_attach_one(target, "Costly", ctx, &rules)
    ));
    assert!(!filtered(sim.kratos_ae_attach_one(
        target,
        "ReceiverCost",
        ctx,
        &rules
    )));
    assert!(!filtered(sim.kratos_ae_attach_one(
        target,
        "ReceiverCap",
        ctx,
        &rules
    )));
    assert_eq!(ae_count(&sim, target), 2);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(100);
    assert!(!filtered(
        sim.kratos_ae_attach_one(target, "Costly", ctx, &rules)
    ));
    assert!(filtered(sim.kratos_ae_attach_one(
        target,
        "ReceiverCap",
        ctx,
        &rules
    )));
    assert_eq!(ae_count(&sim, target), 3);
}

#[test]
fn penetrates_iron_curtain_gates_attachment_on_curtained_targets() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "AttachEffectTypes=CurtainBlocked,CurtainPierce\n\
         [CurtainBlocked]\nDuration=-1\n\
         [CurtainPierce]\nDuration=-1\nPenetratesIronCurtain=yes\n",
    );
    let frame = sim.session.binary_frame();
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .set_invulnerability(Some(
            crate::sim::superweapon::invulnerability::InvulnerabilityState::new(
                crate::sim::timer::CdTimer::started(frame as i32, 100),
                crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
            ),
        ));
    let ctx = crate::sim::kratos_attach_effect::KratosAeAttachContext::default();
    let blocked = sim.kratos_ae_attach_one(target, "CurtainBlocked", ctx, &rules);
    assert!(
        matches!(
            blocked,
            crate::sim::kratos_attach_effect::KratosAeAttachResult::Filtered
        ),
        "a curtain rejects non-penetrating attachment"
    );
    let pierced = sim.kratos_ae_attach_one(target, "CurtainPierce", ctx, &rules);
    assert!(
        matches!(
            pierced,
            crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
                | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
        ),
        "PenetratesIronCurtain=yes attaches through the curtain"
    );
}

#[test]
fn gift_box_opens_when_host_health_crosses_threshold() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Box]\nDuration=-1\nGiftBox.OpenWhenHealthPercent=0.5\n\
         GiftBox.Types=GIFT\nGiftBox.Nums=1\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "Box",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 300);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let gifts = sim
        .entities()
        .iter_sorted()
        .filter(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .count();
    assert_eq!(gifts, 1, "crossing the health threshold opens the gift box");
}

#[test]
fn paintball_folds_color2_brightness_and_source_house() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Paint]\nDuration=-1\nPaintball.Color=255,64,8\nPaintball.IsHouseColor=yes\n\
         Paintball.BrightMultiplier=1.5\n",
    );
    let source_house = sim.entities().get(firer).unwrap().owner();
    let attached = sim.kratos_ae_attach_one(
        target,
        "Paint",
        crate::sim::kratos_attach_effect::KratosAeAttachContext {
            source_house: Some(source_house),
            ..Default::default()
        },
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let look = sim
        .entities()
        .get(target)
        .unwrap()
        .kratos_ae_stats()
        .paintball
        .expect("paintball folded");
    assert_eq!(
        look.color_rgb565,
        crate::sim::kratos_attach_effect::KratosAePaintballLook::rgb565_from_rgb([255, 64, 8])
    );
    assert_eq!(look.color_rgb565, 0xF800 | (16 << 5) | 1);
    assert!(look.is_house_color && look.change_color && look.change_bright);
    assert_eq!(look.bright_multiplier, 1.5);
    assert_eq!(look.source_house, Some(source_house));
    // `IsHouseColor` resolves pAEHouse first, then the host owner.
    let host_owner = sim.entities().get(target).unwrap().owner();
    assert_eq!(
        look.house_color_rgb565(Some(host_owner), |house| {
            if house == source_house {
                [255, 0, 0]
            } else {
                [0, 255, 0]
            }
        }),
        0xF800
    );
    let no_source = crate::sim::kratos_attach_effect::KratosAePaintballLook {
        source_house: None,
        ..look
    };
    assert_eq!(
        no_source.house_color_rgb565(Some(host_owner), |house| {
            if house == source_house {
                [255, 0, 0]
            } else {
                [0, 255, 0]
            }
        }),
        0x07E0
    );
}

#[test]
fn health_percent_band_pauses_and_resumes_an_effect() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Band]\nDuration=-1\nStatus.FirepowerMultiplier=2\n\
         ActiveWhenHealthPercent=0.5\nDeactiveWhenHealthPercent=0.1\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "Band",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    // Full health is above ActiveWhenHealthPercent: the effect is paused.
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let entity = sim.entities().get(target).unwrap();
    assert!(entity.kratos_attach_effects().instances[0].paused);
    assert_eq!(entity.kratos_ae_stats().firepower, 1.0);

    sim.entities_mut_for_test()
        .health_mut(target)
        .unwrap()
        .set(250);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let entity = sim.entities().get(target).unwrap();
    assert!(!entity.kratos_attach_effects().instances[0].paused);
    assert_eq!(entity.kratos_ae_stats().firepower, 2.0);

    // Below the lower edge the effect pauses again and its stats drop out.
    sim.entities_mut_for_test()
        .health_mut(target)
        .unwrap()
        .set(10);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let entity = sim.entities().get(target).unwrap();
    assert!(entity.kratos_attach_effects().instances[0].paused);
    assert_eq!(entity.kratos_ae_stats().firepower, 1.0);
}

#[test]
fn transform_switches_type_while_active_and_restores_it_at_the_end() {
    let (mut sim, rules, _firer, target) = scene("", "[Poly]\nDuration=2\nTransform.Type=GIFT\n");
    let attached = sim.kratos_ae_attach_one(
        target,
        "Poly",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.interner
            .resolve(sim.entities().get(target).unwrap().type_ref()),
        "GIFT"
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.interner
            .resolve(sim.entities().get(target).unwrap().type_ref()),
        "TARGET",
        "the original type is restored when Transform ends"
    );
}

#[test]
fn immune_modules_extend_the_shared_immunity_predicates() {
    use crate::sim::ext_modules::modifiers::Immunity;
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[Ward]\nDuration=-1\nImmune.Psionics=yes\nImmune.Radiation=yes\n\
         Immune.Poison=yes\nImmune.PsionicWeapons=yes\nImmune.Temporal=yes\n\
         Immune.EMP=yes\nImmune.Parasite=yes\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "Ward",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(
        matches!(
            attached,
            crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
                | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
        ),
        "attach result: {attached:?}"
    );
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let entity = sim.entities().get(target).unwrap();
    assert!(entity.module_immune(Immunity::MindControl, false));
    assert!(entity.module_immune(Immunity::Radiation, false));
    assert!(entity.module_immune(Immunity::Poison, false));
    assert!(entity.module_immune(Immunity::Psychic, false));
    assert!(entity.module_immune(Immunity::Chrono, false));
    assert!(entity.module_immune(Immunity::Emp, false));
}

#[test]
fn gift_box_health_number_sets_spawned_gift_health() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Box]\nDuration=-1\nGiftBox.OpenWhenHealthPercent=0.5\n\
         GiftBox.Types=GIFT\nGiftBox.Nums=1\nGiftBox.HealthNumber=25\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "Box",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 300);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let gift = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .expect("gift spawned");
    assert_eq!(sim.entities().health(gift).unwrap().current(), 25);
}

#[test]
fn gift_box_inherit_health_number_copies_host_health() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Box]\nDuration=-1\nGiftBox.OpenWhenHealthPercent=0.5\n\
         GiftBox.Types=GIFT\nGiftBox.Nums=1\nGiftBox.InheritHealthNumber=yes\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "Box",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 450);
    assert_eq!(sim.entities().health(target).unwrap().current(), 50);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let gift = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .expect("gift spawned");
    assert_eq!(sim.entities().health(gift).unwrap().current(), 50);
}

#[test]
fn host_rule_forces_shared_gift_box_flags() {
    let (_sim, rules, _firer, _target) = scene(
        "",
        "[HostBox]\nHost.OpenWhenDestroyed=yes\nHost.Types=GIFT\n\
         Host.Remove=yes\nHost.Explodes=yes\nHost.RandomToEmptyCell=no\n\
         Host.InheritROF=yes\nHost.InheritAE=yes\n",
    );
    let types = rules.kratos_attach_effect_types().types();
    let ty = types
        .iter()
        .find(|ty| ty.name.eq_ignore_ascii_case("HostBox"))
        .expect("HostBox type");
    let host = &ty.residual.host;
    assert!(host.enabled);
    assert!(!host.remove);
    assert!(!host.destroy);
    assert!(host.empty_cell);
    assert_eq!(host.random_range, 1);
    assert!(!host.inherit_rof);
    assert!(!host.inherit_ae);
}

#[test]
fn auto_weapon_fires_once_at_host_target() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\nAttachEffectTypes=Auto\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
         [Auto]\nDuration=-1\nAutoWeapon.WeaponIndex=0\nAutoWeapon.FireToTarget=yes\n\
         AutoWeapon.FireOnce=yes\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_27);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    let (entity, attack_target) = sim
        .substrate
        .entities
        .get_mut_with_attack_target(firer)
        .expect("firer attack target");
    let note = entity.note_names();
    attack_target.set(Some(crate::sim::combat::TargetKind::Entity(target)), note);
    let target_kind = crate::sim::combat::TargetKind::Entity(target);
    let desired = crate::sim::movement::turret::facing_toward_target(
        sim.entities().get(firer).unwrap(),
        &target_kind,
        sim.entities(),
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
    )
    .expect("aim direction");
    let frame = sim.session.binary_frame();
    if let Some((entity, body_facing)) = sim.substrate.entities.get_mut_with_body_facing(firer) {
        body_facing.set(desired, frame);
        if let Some(barrel) = entity.barrel_facing.as_mut() {
            barrel.set(desired, frame);
        }
    }
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    let state = sim.entities().get(firer).unwrap().kratos_attach_effects();
    assert!(state.instances[0].ended, "FireOnce ends after firing");
    assert!(
        sim.entities().health(target).unwrap().current() < 500 || !sim.projectiles.is_empty(),
        "AutoWeapon fired the host weapon at its target"
    );
}

#[test]
fn auto_weapon_custom_types_fire_and_respect_per_weapon_rof() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nAttachEffectTypes=Auto\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [Auto]\nDuration=-1\nAutoWeapon.Types=GUN\nAutoWeapon.FireToTarget=yes\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_28);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    let (entity, attack_target) = sim
        .substrate
        .entities
        .get_mut_with_attack_target(firer)
        .expect("firer attack target");
    let note = entity.note_names();
    attack_target.set(Some(crate::sim::combat::TargetKind::Entity(target)), note);
    let target_kind = crate::sim::combat::TargetKind::Entity(target);
    let desired = crate::sim::movement::turret::facing_toward_target(
        sim.entities().get(firer).unwrap(),
        &target_kind,
        sim.entities(),
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
    )
    .expect("aim direction");
    let frame = sim.session.binary_frame();
    if let Some((entity, body_facing)) = sim.substrate.entities.get_mut_with_body_facing(firer) {
        body_facing.set(desired, frame);
        if let Some(barrel) = entity.barrel_facing.as_mut() {
            barrel.set(desired, frame);
        }
    }
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    let after_first = sim.projectiles.len()
        + sim
            .entities()
            .health(target)
            .map(|health| 500 - health.current())
            .unwrap_or(0) as usize;
    assert!(
        after_first > 0,
        "AutoWeapon custom Types fired without a host Primary weapon"
    );
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    let after_second = sim.projectiles.len()
        + sim
            .entities()
            .health(target)
            .map(|health| 500 - health.current())
            .unwrap_or(0) as usize;
    assert_eq!(
        after_second, after_first,
        "the per-AE AutoWeapon ROF timer suppresses a same-frame refire"
    );
}

#[test]
fn auto_weapon_default_fake_target_fires_without_a_host_target() {
    let rules = override_rules(
        "AttachEffectTypes=Auto\n",
        "[Auto]\nDuration=-1\nAutoWeapon.Types=GUN\nAutoWeapon.FireOnce=yes\n\
         AutoWeapon.TargetFLH=32,0,0\n",
    );
    let (mut sim, firer, _target) = override_scene(&rules);
    assert!(
        sim.entities()
            .hot_of(firer)
            .expect("firer")
            .attack_target()
            .target()
            .is_none(),
        "precondition: the host has no target"
    );
    let host_coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(firer).expect("firer").position,
    );
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    assert!(
        !sim.projectiles.is_empty(),
        "AutoWeapon launches its weapon toward TargetFLH"
    );
    let projectile = sim.projectiles.iter().next().expect("projectile").1;
    let target = projectile.launch_target();
    assert_eq!(
        (target.x, target.y),
        (host_coord.x + 32, host_coord.y),
        "TargetFLH aims at the exact sub-cell hidden target, not the cell centre"
    );
    assert!(
        sim.entities()
            .get(firer)
            .expect("firer")
            .kratos_attach_effects()
            .instances
            .is_empty(),
        "FireOnce consumes the AutoWeapon effect"
    );
}

#[test]
fn auto_weapon_fake_target_range_uses_the_exact_point() {
    let rules = override_rules(
        "AttachEffectTypes=Auto\n",
        "[Auto]\nDuration=-1\nAutoWeapon.Types=GUN\nAutoWeapon.FireOnce=yes\n\
         AutoWeapon.TargetFLH=1290,0,0\n",
    );
    let (mut sim, firer, _target) = override_scene(&rules);
    let host_coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(firer).expect("firer").position,
    );
    let point = [host_coord.x + 1290, host_coord.y, host_coord.z];
    let distance = crate::sim::combat::object_distance_to_point(
        firer,
        point,
        sim.entities(),
        &sim.terrain_objects,
        &sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
    );
    assert_eq!(rules.weapon("GUN").expect("GUN").range_leptons, 1280);
    assert!(distance.is_some_and(|distance| distance > 1280));
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    assert!(
        sim.projectiles.is_empty(),
        "a 5-cell round to the cell centre is in range, but the exact TargetFLH \
         point is out of range"
    );
}

#[test]
fn auto_weapon_attacker_mark_swaps_the_shooter_for_each_receiver_attack_mode() {
    for receiver_attack in [true, false] {
        let rules = override_rules(
            "",
            &format!(
                "\n[Auto]\nDuration=-1\nAutoWeapon.Types=GUN\n\
                 AutoWeapon.IsAttackerMark=yes\nAutoWeapon.ReceiverAttack={}\n\
                 AutoWeapon.FireOnce=yes\n",
                if receiver_attack { "yes" } else { "no" }
            ),
        );
        let (mut sim, firer, target) = override_scene(&rules);
        let firer_house = sim.entities().get(firer).expect("firer").owner();
        let attached = sim.kratos_ae_attach_one(
            target,
            "Auto",
            crate::sim::kratos_attach_effect::KratosAeAttachContext {
                source_entity: Some(firer),
                source_house: Some(firer_house),
                ..Default::default()
            },
            &rules,
        );
        assert!(matches!(
            attached,
            crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
                | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
        ));
        sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
        assert!(
            sim.projectiles.len() > 0,
            "IsAttackerMark with ReceiverAttack={receiver_attack} fired GUN"
        );
    }
}

#[test]
fn auto_weapon_receiver_own_bullet_and_spawn_owner_override_the_attacking_house() {
    for (receiver_own_bullet, attack_from_spawn_owner) in
        [(true, false), (false, false), (true, true)]
    {
        let rules = override_rules(
            "",
            &format!(
                "\n[Auto]\nDuration=-1\nAutoWeapon.Types=GUN\n\
                 AutoWeapon.IsAttackerMark=yes\nAutoWeapon.ReceiverAttack=yes\n\
                 AutoWeapon.ReceiverOwnBullet={}\n\
                 AutoWeapon.AttackFromSpawnOwner={}\nAutoWeapon.FireOnce=yes\n",
                if receiver_own_bullet { "yes" } else { "no" },
                if attack_from_spawn_owner { "yes" } else { "no" },
            ),
        );
        let (mut sim, firer, target) = override_scene(&rules);
        let firer_house = sim.entities().get(firer).expect("firer").owner();
        let target_house = sim.entities().get(target).expect("target").owner();
        if attack_from_spawn_owner {
            sim.entities_mut_for_test()
                .get_mut(target)
                .expect("target")
                .seldom
                .spawn_owner_id
                .set_for_test(Some(firer));
        }
        let attached = sim.kratos_ae_attach_one(
            target,
            "Auto",
            crate::sim::kratos_attach_effect::KratosAeAttachContext {
                source_entity: Some(firer),
                source_house: Some(firer_house),
                ..Default::default()
            },
            &rules,
        );
        assert!(matches!(
            attached,
            crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
                | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
        ));
        sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
        let projectile = sim
            .projectiles
            .iter()
            .next()
            .map(|(_, projectile)| projectile)
            .expect("AutoWeapon fired GUN");
        let expected = if attack_from_spawn_owner {
            firer_house
        } else if receiver_own_bullet {
            target_house
        } else {
            firer_house
        };
        assert_eq!(
            projectile.phobos_firer_house(),
            Some(expected),
            "receiver_own_bullet={receiver_own_bullet}, \
             attack_from_spawn_owner={attack_from_spawn_owner} must set the attacking house"
        );
    }
}

#[test]
fn fire_super_elite_data_launches_the_elite_super() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SuperWeaponTypes]\n0=STRIKE\n1=ELITE\n\
         [STRIKE]\nType=GenericWarhead\nIsPowered=no\nRechargeTime=100\nSW.Warhead=WH\n\
         [ELITE]\nType=GenericWarhead\nIsPowered=no\nRechargeTime=100\nSW.Warhead=WH\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\nAttachEffectTypes=Fire\n\
         [Fire]\nDuration=-1\nFireSuperWeapon.Types=STRIKE\n\
         FireSuperWeapon.RealLaunch=yes\nFireSuperWeapon.EliteTypes=ELITE\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_28);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .veterancy
        .set_rank_for_test(100);
    sim.update_kratos_attach_effects(id, &rules, &mut FrameEffects::empty());
    let owner = sim.entities().get(id).unwrap().owner();
    let frame = sim.session.binary_frame();
    crate::sim::superweapon::construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        frame,
        &rules,
        owner,
        false,
    );
    let strike = sim.intern("STRIKE");
    let elite = sim.intern("ELITE");
    for name in ["STRIKE", "ELITE"] {
        let sw_id = sim.intern(name);
        let sw = rules.super_weapon(name).expect("super").clone();
        sim.super_weapons
            .instance_mut(&owner, &sw_id)
            .expect("house super")
            .force_charged_for_kratos(&sw, frame);
    }
    let mut effects = FrameEffects::empty();
    sim.kratos_ae_on_fire(id, 0, (20, 20), (21, 20), &rules, None, &mut effects);
    assert!(
        sim.super_weapons[&owner][&elite].is_ready(),
        "elite data uses ELITE instead of the base super"
    );
    assert!(
        !sim.super_weapons[&owner][&strike].is_ready(),
        "elite data uses ELITE instead of the base super"
    );
}

#[test]
fn gift_box_elite_data_overrides_gift_types() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Box]\nDuration=-1\nGiftBox.OpenWhenHealthPercent=0.5\n\
         GiftBox.Types=GIFT\nGiftBox.Nums=1\n\
         GiftBox.EliteTypes=FIRER\nGiftBox.EliteNums=1\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "Box",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.entities_mut_for_test()
        .get_mut(target)
        .unwrap()
        .veterancy
        .set_rank_for_test(200);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 300);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let count = |sim: &Simulation, name: &str| {
        sim.entities()
            .iter_sorted()
            .filter(|(_, entity)| sim.interner.resolve(entity.type_ref()) == name)
            .count()
    };
    assert_eq!(count(&sim, "FIRER"), 2, "elite host spawns EliteTypes");
    assert_eq!(
        count(&sim, "GIFT"),
        0,
        "base Types is not used by elite hosts"
    );
}

#[test]
fn attack_beacon_skips_targets_the_host_cannot_attack() {
    let (mut sim, rules, _firer, target) = scene(
        "Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n",
        "Primary=GUN\n[Beacon]\nDuration=-1\nAttackBeacon.Enable=yes\n\
         AttackBeacon.Force=yes\nAttackBeacon.RangeMax=5\n\
         AttackBeacon.DeactiveWhenCivilian=no\n",
    );
    let recruit = sim
        .spawn_object("FIRER", "Russians", 22, 20, 0, &rules)
        .expect("recruit");
    let attached = sim.kratos_ae_attach_one(
        target,
        "Beacon",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let target_of_recruit = sim
        .entities()
        .hot_of(recruit)
        .and_then(|hot| hot.attack_target().target());
    assert_eq!(target_of_recruit, None);
}

#[test]
fn host_gift_force_mission_queues_guard_and_inherits_selection() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[HostBox]\nDuration=-1\nHost.Types=GIFT\nHost.Nums=1\n\
         Host.Delay=0\nHost.ForceMission=Guard\n",
    );
    sim.entities_mut_for_test()
        .set_selected_for_test(target, true);
    let attached = sim.kratos_ae_attach_one(
        target,
        "HostBox",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let gift = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .expect("spawned gift");
    let mission = sim.entities().mission(gift).unwrap();
    assert!(
        mission.queued().known() == Some(crate::rules::mission_data::MissionType::Guard)
            || mission.current().known() == Some(crate::rules::mission_data::MissionType::Guard)
    );
    assert!(sim.entities().is_selected(gift));
}

#[test]
fn host_effect_spawns_gifts_periodically_until_triggered_times() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[HostBox]\nDuration=-1\nHost.Types=GIFT\nHost.Nums=1\n\
         Host.Delay=2\nHost.TriggeredTimes=2\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "HostBox",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    let gift_count = |sim: &Simulation| {
        sim.entities()
            .iter_sorted()
            .filter(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
            .count()
    };
    for _ in 0..3 {
        sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    }
    assert_eq!(gift_count(&sim), 1, "first host spawn fires after Delay");
    for _ in 0..3 {
        sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    }
    assert_eq!(
        gift_count(&sim),
        2,
        "second host spawn reaches TriggeredTimes"
    );
    let state = sim.entities().get(target).unwrap().kratos_attach_effects();
    assert!(
        state.instances.iter().all(|instance| instance.ended),
        "Host ends after TriggeredTimes spawns"
    );
}

#[test]
fn gift_box_inherits_experience_and_ammo_from_host() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n2=GIFT\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=1\n\
         [GIFT]\nStrength=100\nArmor=none\nSpeed=6\nTrainable=yes\nAmmo=5\n\
         Primary=GUN\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\nTrainable=yes\nAmmo=5\n\
         Primary=GUN\n\
         [Box]\nDuration=-1\nGiftBox.OpenWhenHealthPercent=0.5\n\
         GiftBox.Types=GIFT\nGiftBox.Nums=1\nGiftBox.HealthNumber=80\n\
         GiftBox.InheritExp=yes\nGiftBox.InheritAmmo=yes\n",
    ))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_29);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    {
        let entity = sim.entities_mut_for_test().get_mut(target).unwrap();
        entity.veterancy.set_rank_for_test(200);
        entity.ammo_mut().unwrap().set_clamped_kratos(2, 5);
    }
    let attached = sim.kratos_ae_attach_one(
        target,
        "Box",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 300);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let gift = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .expect("gift spawned");
    let entity = sim.entities().get(gift).unwrap();
    assert_eq!(entity.veterancy.rank(), 200, "InheritExp copies host rank");
    assert_eq!(
        entity.ammo().unwrap().current(),
        2,
        "InheritAmmo copies host ammo"
    );
}

#[test]
fn deselect_effect_deselects_a_selected_host() {
    let (mut sim, rules, _firer, target) =
        scene("", "[Unselect]\nDuration=-1\nSelect.Disable=yes\n");
    sim.entities_mut_for_test()
        .set_selected_for_test(target, true);
    assert!(sim.entities().is_selected(target));
    let attached = sim.kratos_ae_attach_one(
        target,
        "Unselect",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert!(
        !sim.entities().is_selected(target),
        "Select.Disable deselects the host"
    );
}

#[test]
fn gift_box_remove_effects_and_inherit_ae_move_the_surviving_effects() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[Keep]\nDuration=-1\nInheritable=yes\nStatus.FirepowerMultiplier=1\n\
         [RemoveMe]\nDuration=-1\nInheritable=yes\nStatus.FirepowerMultiplier=1\n\
         [Box]\nDuration=-1\nGiftBox.OpenWhenDestroyed=yes\nGiftBox.Remove=yes\n\
         GiftBox.Types=GIFT\nGiftBox.Nums=1\n\
         GiftBox.RemoveEffects=RemoveMe\nGiftBox.InheritAE=yes\n",
    );
    let context = crate::sim::kratos_attach_effect::KratosAeAttachContext::default();
    for name in ["Keep", "RemoveMe", "Box"] {
        let result = sim.kratos_ae_attach_one(target, name, context, &rules);
        assert!(
            matches!(
                result,
                crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
                    | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
            ),
            "attach {name} failed: {result:?}"
        );
    }
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    detonate_with_damage(&mut sim, &rules, firer, target, 1000);
    let gift = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .expect("gift spawned on death");
    assert_eq!(ae_name_count(&sim, &rules, gift, "Keep"), 1);
    assert_eq!(ae_name_count(&sim, &rules, gift, "RemoveMe"), 0);
    assert_eq!(ae_name_count(&sim, &rules, gift, "Box"), 0);
}

fn gift_cell(sim: &Simulation) -> (u16, u16) {
    let gift = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .expect("gift spawned");
    let entity = sim.entities().get(gift).unwrap();
    (entity.position.rx(), entity.position.ry())
}

fn gift_box_rules(extra: &str) -> RuleSet {
    rules_with(
        "Verses=100%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n",
        &format!(
            "[Box]\nDuration=-1\nGiftBox.OpenWhenDestroyed=yes\n\
             GiftBox.Types=GIFT\nGiftBox.Nums=1\n{extra}"
        ),
    )
}

fn attach_gift_box(sim: &mut Simulation, rules: &RuleSet, host: u64) {
    let attached = sim.kratos_ae_attach_one(
        host,
        "Box",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(host, rules, &mut FrameEffects::empty());
}

#[test]
fn gift_box_random_to_empty_cell_release_requires_an_empty_candidate() {
    let rules = gift_box_rules("GiftBox.RandomRange=1\nGiftBox.RandomToEmptyCell=yes\n");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_20);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let host = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("host");
    let empty = (1, 0);
    for (ox, oy) in crate::sim::cell_rect::cell_spread_offsets(1) {
        if (ox, oy) == empty || (ox, oy) == (0, 0) || (ox, oy) == (-1, 0) {
            continue;
        }
        sim.spawn_object(
            "BLOCKER",
            "Russians",
            (21 + i32::from(ox)) as u16,
            (20 + i32::from(oy)) as u16,
            0,
            &rules,
        )
        .expect("blocker");
    }
    attach_gift_box(&mut sim, &rules, host);
    detonate_with_damage(&mut sim, &rules, firer, host, 1000);
    assert_eq!(
        gift_cell(&sim),
        (22, 20),
        "RandomToEmptyCell=yes requires an empty offset"
    );
}

#[test]
fn gift_box_random_offsets_fall_back_to_the_host_cell_when_none_are_clear() {
    let rules = gift_box_rules("GiftBox.RandomRange=1\nGiftBox.RandomToEmptyCell=yes\n");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_20);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let host = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("host");
    for (ox, oy) in crate::sim::cell_rect::cell_spread_offsets(1) {
        if (ox, oy) == (0, 0) || (ox, oy) == (-1, 0) {
            continue;
        }
        sim.spawn_object(
            "BLOCKER",
            "Russians",
            (21 + i32::from(ox)) as u16,
            (20 + i32::from(oy)) as u16,
            0,
            &rules,
        )
        .expect("blocker");
    }
    attach_gift_box(&mut sim, &rules, host);
    detonate_with_damage(&mut sim, &rules, firer, host, 1000);
    assert_eq!(
        gift_cell(&sim),
        (21, 20),
        "all occupied offsets fall back to the host cell"
    );
}

#[test]
fn gift_box_releases_at_the_building_foundation_centre() {
    let rules = rules_with(
        "CellSpread=0\n",
        "[Box]\nDuration=-1\nGiftBox.OpenWhenDestroyed=yes\n\
         GiftBox.Types=GIFT\nGiftBox.Nums=1\nGiftBox.RealCoords=yes\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_20);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    assert!(rules.object("BOXHOST").is_some(), "BOXHOST parsed");
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let host = sim
        .spawn_object("BOXHOST", "Russians", 23, 23, 0, &rules)
        .expect("building host");
    let expected = {
        let (entity, status) = sim.entities().get_with_status(host).unwrap();
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        (
            crate::util::lepton::lepton_to_cell(coord.x) as u16,
            crate::util::lepton::lepton_to_cell(coord.y) as u16,
        )
    };
    attach_gift_box(&mut sim, &rules, host);
    detonate_with_damage(&mut sim, &rules, firer, host, 1000);
    assert_eq!(gift_cell(&sim), expected);
}

const OVERRIDE_VERSES: &str = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

fn override_rules_ini(frier_extra: &str, target_extra: &str) -> IniFile {
    IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         2=ALTUNIT\n3=ELITEUNIT\n4=DEATHUNIT\n5=CUSTOMUNIT\n6=FLHUNIT\n\
         [ALTUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=ALT\n\
         [ELITEUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=ELITE_WEAPON\n\
         [DEATHUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=DEATH\n\
         [CUSTOMUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=CUSTOM\n\
         [FLHUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=ALTFLH\n\
         [WeaponTypes]\n0=GUN\n1=ALT\n2=ELITE_WEAPON\n3=DEATH\n4=CUSTOM\n5=ALTFLH\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [ALT]\nDamage=1\nRange=5\nROF=20\nWarhead=ALT_WH\n\
         [ALTFLH]\nDamage=1\nRange=5\nROF=20\nWarhead=ALT_WH\n\
         AttachFire.UseAlternateFLH=yes\n\
         [ELITE_WEAPON]\nDamage=1\nRange=5\nROF=20\nWarhead=ELITE_WH\n\
         [DEATH]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [CUSTOM]\nDamage=1\nRange=5\nROF=20\nWarhead=CUSTOM_WH\n\
         [Warheads]\n0=WH\n1=ALT_WH\n2=ELITE_WH\n3=CUSTOM_WH\n\
         [WH]\nCellSpread=0\n{OVERRIDE_VERSES}\
         [ALT_WH]\nCellSpread=1\nAttachEffectTypes=Overridden\n{OVERRIDE_VERSES}\
         [ELITE_WH]\nCellSpread=0\nAttachEffectTypes=EliteMark\n{OVERRIDE_VERSES}\
         [CUSTOM_WH]\nCellSpread=0\nAttachEffectTypes=CustomMark\n{OVERRIDE_VERSES}\
         [Overridden]\nDuration=-1\n[EliteMark]\nDuration=-1\n\
         [CustomMark]\nDuration=-1\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n{frier_extra}\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n{target_extra}"
    ))
}

fn override_rules(frier_extra: &str, target_extra: &str) -> RuleSet {
    RuleSet::from_ini(&override_rules_ini(frier_extra, target_extra)).expect("override rules")
}

fn override_rules_with_art(frier_extra: &str, target_extra: &str, art: &str) -> RuleSet {
    let ini = override_rules_ini(frier_extra, target_extra);
    let art_ini = IniFile::from_str(art);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini)
        .expect("override rules with fixed art");
    rules.install_art_fixture(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    rules
}

fn override_scene(rules: &RuleSet) -> (Simulation, u64, u64) {
    assert!(rules.kratos(), "override rules switch Kratos on");
    assert!(rules.weapon("ALT").is_some(), "ALT weapon is loaded");
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x5A_AA_40);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, rules)
        .expect("target");
    let target_kind = crate::sim::combat::TargetKind::Entity(target);
    let desired = crate::sim::movement::turret::facing_toward_target(
        sim.entities().get(firer).unwrap(),
        &target_kind,
        sim.entities(),
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
    )
    .expect("aim direction");
    let frame = sim.session.binary_frame();
    if let Some((entity, body_facing)) = sim.substrate.entities.get_mut_with_body_facing(firer) {
        body_facing.set(desired, frame);
        if let Some(barrel) = entity.barrel_facing.as_mut() {
            barrel.set(desired, frame);
        }
    }
    sim.update_kratos_attach_effects(firer, rules, &mut FrameEffects::empty());
    sim.update_kratos_attach_effects(target, rules, &mut FrameEffects::empty());
    (sim, firer, target)
}

fn fired_weapon_name(sim: &Simulation, name: &str) -> bool {
    sim.projectiles.iter().any(|(_, projectile)| {
        projectile
            .payload()
            .installed_weapon()
            .map(|id| sim.interner.resolve(id))
            == Some(name)
    })
}

#[test]
fn override_weapon_replaces_the_fired_slot_weapon() {
    let rules = override_rules(
        "AttachEffectTypes=Swap\n",
        "[Swap]\nDuration=-1\nOverrideWeapon.Types=ALT\n",
    );
    let (mut sim, firer, target) = override_scene(&rules);
    assert_eq!(ae_name_count(&sim, &rules, firer, "Swap"), 1);
    assert!(sim.fire_weapon_now(
        firer,
        crate::sim::combat::TargetKind::Entity(target),
        0,
        &rules,
        None,
        &mut FrameEffects::empty(),
    ));
    assert!(
        ae_name_count(&sim, &rules, target, "Overridden") > 0 || fired_weapon_name(&sim, "ALT"),
        "OverrideWeapon.Types replaced GUN on the fired slot"
    );
    assert!(!fired_weapon_name(&sim, "GUN"));
}

#[test]
fn override_weapon_selector_honours_index_chance_elite_and_death_gate() {
    let rules = override_rules(
        "AttachEffectTypes=Swap\n",
        "[Swap]\nDuration=-1\nOverrideWeapon.Types=ALT\n\
         OverrideWeapon.Index=1\nOverrideWeapon.Chance=1\n",
    );
    let (mut sim, firer, _target) = override_scene(&rules);
    assert!(
        sim.kratos_override_weapon(firer, 0, false, &rules)
            .is_none()
    );
    assert_eq!(
        sim.kratos_override_weapon(firer, 1, false, &rules)
            .map(|weapon| weapon.id.as_str()),
        Some("ALT")
    );

    let rules = override_rules(
        "AttachEffectTypes=Swap\n",
        "[Swap]\nDuration=-1\nOverrideWeapon.Types=ALT\nOverrideWeapon.Chance=0\n",
    );
    let (mut sim, firer, _target) = override_scene(&rules);
    assert!(
        sim.kratos_override_weapon(firer, 0, false, &rules)
            .is_none()
    );

    let rules = override_rules(
        "AttachEffectTypes=Swap\n",
        "[Swap]\nDuration=-1\nOverrideWeapon.Types=ALT\n\
         OverrideWeapon.UseToDeathWeapon=yes\n",
    );
    let (mut sim, firer, _target) = override_scene(&rules);
    assert!(
        sim.kratos_override_weapon(firer, 0, false, &rules)
            .is_none()
    );
    assert_eq!(
        sim.kratos_override_weapon(firer, -1, true, &rules)
            .map(|weapon| weapon.id.as_str()),
        Some("ALT")
    );

    let rules = override_rules(
        "AttachEffectTypes=Swap\n",
        "[Swap]\nDuration=-1\nOverrideWeapon.Types=ALT\n\
         OverrideWeapon.EliteTypes=ELITE_WEAPON\n",
    );
    let (mut sim, firer, _target) = override_scene(&rules);
    sim.entities_mut_for_test()
        .get_mut(firer)
        .unwrap()
        .veterancy
        .set_elite();
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.kratos_override_weapon(firer, 0, false, &rules)
            .map(|weapon| weapon.id.as_str()),
        Some("ELITE_WEAPON")
    );
}

#[test]
fn override_weapon_does_not_replace_custom_weapon_fire() {
    let rules = override_rules(
        "AttachEffectTypes=Swap\n",
        "[Swap]\nDuration=-1\nOverrideWeapon.Types=ALT\n",
    );
    let (mut sim, firer, target) = override_scene(&rules);
    assert!(sim.fire_custom_weapon_now(
        firer,
        crate::sim::combat::TargetKind::Entity(target),
        "CUSTOM",
        0,
        &rules,
        None,
        &mut FrameEffects::empty(),
    ));
    assert!(
        ae_name_count(&sim, &rules, target, "CustomMark") > 0 || fired_weapon_name(&sim, "CUSTOM"),
        "custom weapon fires unchanged"
    );
    assert_eq!(
        ae_name_count(&sim, &rules, target, "Overridden"),
        0,
        "OverrideWeapon does not apply to AttachFire custom weapons"
    );
    assert!(!fired_weapon_name(&sim, "ALT"));
}

#[test]
fn override_weapon_replaces_the_death_weapon_when_enabled() {
    let rules = override_rules(
        "",
        "DeathWeapon=DEATH\nExplodes=yes\nAttachEffectTypes=Swap\n\
         [Swap]\nDuration=-1\nOverrideWeapon.Types=ALT\n\
         OverrideWeapon.UseToDeathWeapon=yes\n",
    );
    let (mut sim, firer, target) = override_scene(&rules);
    assert_eq!(
        sim.kratos_override_weapon(target, -1, true, &rules)
            .map(|weapon| weapon.id.as_str()),
        Some("ALT")
    );
    detonate_with_damage(&mut sim, &rules, firer, target, 1000);
    assert!(
        ae_name_count(&sim, &rules, firer, "Overridden") > 0,
        "death weapon fires the OverrideWeapon payload"
    );
}

fn fired_weapon_count(sim: &Simulation, name: &str) -> usize {
    sim.projectiles
        .iter()
        .filter(|(_, projectile)| {
            projectile
                .payload()
                .installed_weapon()
                .map(|id| sim.interner.resolve(id))
                == Some(name)
        })
        .count()
}

#[test]
fn extra_fire_primary_fires_the_configured_weapon_on_a_matching_shot() {
    let rules = override_rules(
        "AttachEffectTypes=Extra\n",
        "[Extra]\nDuration=-1\nExtraFire.Primary=ALT\n",
    );
    let (mut sim, firer, target) = override_scene(&rules);
    let mut effects = FrameEffects::empty();
    sim.kratos_ae_on_fire_target(
        firer,
        0,
        (20, 20),
        (21, 20),
        crate::sim::combat::TargetKind::Entity(target),
        true,
        &rules,
        None,
        &mut effects,
    );
    assert_eq!(
        fired_weapon_count(&sim, "ALT"),
        1,
        "ExtraFire.Primary fires ALT through AttachFire"
    );
    assert!(
        fired_weapon_name(&sim, "ALT"),
        "the extra weapon's bullet is in flight"
    );
}

#[test]
fn extra_fire_weapon_x_uses_the_fired_slot_and_honours_its_rof() {
    let rules = override_rules(
        "WeaponCount=1\nAttachEffectTypes=Extra\n",
        "[Extra]\nDuration=-1\nExtraFire.Weapon1=ALT\nExtraFire.Primary=GUN\n",
    );
    let (mut sim, firer, target) = override_scene(&rules);
    let mut effects = FrameEffects::empty();
    let fire = |sim: &mut Simulation, effects: &mut FrameEffects<'_>| {
        sim.kratos_ae_on_fire_target(
            firer,
            0,
            (20, 20),
            (21, 20),
            crate::sim::combat::TargetKind::Entity(target),
            true,
            &rules,
            None,
            effects,
        );
    };
    fire(&mut sim, &mut effects);
    assert_eq!(
        fired_weapon_count(&sim, "ALT"),
        1,
        "WeaponCount>0 selects ExtraFire.Weapon1 for slot 0"
    );
    assert_eq!(
        fired_weapon_count(&sim, "GUN"),
        0,
        "WeaponX replaces Primary when WeaponCount>0"
    );
    fire(&mut sim, &mut effects);
    assert_eq!(
        fired_weapon_count(&sim, "ALT"),
        1,
        "the per-weapon ROF timer blocks a second same-frame extra shot"
    );
}

fn set_firer_facing(sim: &mut Simulation, firer: u64, facing: u16) {
    let frame = sim.session.binary_frame();
    if let Some((entity, body_facing)) = sim.substrate.entities.get_mut_with_body_facing(firer) {
        body_facing.set(facing, frame);
        if let Some(barrel) = entity.barrel_facing.as_mut() {
            barrel.set(facing, frame);
        }
    }
}

fn fired_projectile_origin(
    sim: &Simulation,
    name: &str,
) -> crate::sim::projectile::ProjectileCoord {
    sim.projectiles
        .iter()
        .find_map(|(_, projectile)| {
            (projectile
                .payload()
                .installed_weapon()
                .map(|id| sim.interner.resolve(id))
                == Some(name))
            .then(|| projectile.launch_origin())
        })
        .unwrap_or_else(|| {
            let present: Vec<Option<&str>> = sim
                .projectiles
                .iter()
                .map(|(_, projectile)| {
                    projectile
                        .payload()
                        .installed_weapon()
                        .map(|id| sim.interner.resolve(id))
                })
                .collect();
            panic!("fired projectile {name} missing; in flight: {present:?}")
        })
}

fn object_coord(sim: &Simulation, id: u64) -> crate::sim::projectile::ProjectileCoord {
    let (entity, status) = sim.entities().get_with_status(id).expect("object");
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z)
}

#[test]
fn extra_fire_flh_and_on_target_move_the_extra_weapon_launch_point() {
    let run = |extra: &str| {
        let rules = override_rules(
            "AttachEffectTypes=Extra\n",
            &format!("[Extra]\nDuration=-1\nExtraFire.Primary=ALT\n{extra}"),
        );
        let (mut sim, firer, target) = override_scene(&rules);
        set_firer_facing(&mut sim, firer, 0);
        let mut effects = FrameEffects::empty();
        sim.kratos_ae_on_fire_target(
            firer,
            0,
            (20, 20),
            (21, 20),
            crate::sim::combat::TargetKind::Entity(target),
            true,
            &rules,
            None,
            &mut effects,
        );
        (
            fired_projectile_origin(&sim, "ALT"),
            object_coord(&sim, target),
        )
    };
    let (base, _) = run("");
    let (flh, _) = run("ExtraFire.PrimaryFLH=64,32,16\n");
    assert!(
        (flh.x - base.x + 32).abs() <= 2,
        "facing 0 rotates PrimaryFLH's left lateral offset: got {}",
        flh.x - base.x
    );
    assert_eq!(
        (flh.y - base.y, flh.z - base.z),
        (-64, 16),
        "facing 0 rotates PrimaryFLH forward and height"
    );
    let (on_target, target_coord) =
        run("ExtraFire.PrimaryFLH=64,32,16\nExtraFire.PrimaryOnTarget=yes\n");
    assert_eq!(
        on_target.z - target_coord.z,
        16,
        "OnTarget applies the FLH height around the target coordinate"
    );
    assert!(
        (on_target.x - target_coord.x - 64).abs() <= 2
            && (on_target.y - target_coord.y + 32).abs() <= 2,
        "OnTarget rotates the FLH around the target by the shooter-to-target direction"
    );
}

#[test]
fn extra_fire_on_body_ignores_turret_turn_and_turret_offset() {
    let run = |firer_extra: &str, extra: &str, barrel_facing: u16| {
        let rules = override_rules_with_art(
            &format!("Turret=yes\nAttachEffectTypes=Extra\n{firer_extra}"),
            &format!("[Extra]\nDuration=-1\n{extra}"),
            "[FIRER]\nTurretOffset=100\n",
        );
        let (mut sim, firer, target) = override_scene(&rules);
        let frame = sim.session.binary_frame();
        if let Some((entity, body)) = sim.substrate.entities.get_mut_with_body_facing(firer) {
            body.set(0, frame);
            entity.barrel_facing = Some(crate::sim::movement::FacingClass::new(barrel_facing, 5));
        }
        let mut effects = FrameEffects::empty();
        sim.kratos_ae_on_fire_target(
            firer,
            0,
            (20, 20),
            (21, 20),
            crate::sim::combat::TargetKind::Entity(target),
            true,
            &rules,
            None,
            &mut effects,
        );
        let origin = fired_projectile_origin(&sim, "ALT");
        let base = object_coord(&sim, firer);
        (origin.x - base.x, origin.y - base.y)
    };
    let horizontal = |(x, y): (i32, i32)| i64::from(x).abs() + i64::from(y).abs();
    let primary = "ExtraFire.Primary=ALT\nExtraFire.PrimaryFLH=64,0,0\n";
    let on_body_primary = format!("{primary}ExtraFire.PrimaryOnBody=yes\n");
    let body_turned = run("", &on_body_primary, 0x4000);
    let body_aligned = run("", &on_body_primary, 0);
    assert_eq!(
        body_turned, body_aligned,
        "OnBody keeps the FLH on the body heading while the turret faces elsewhere"
    );
    assert!(
        (horizontal(body_turned) - 64).abs() <= 2,
        "OnBody skips TurretOffset: got {body_turned:?}"
    );
    let turret_aligned = run("", primary, 0);
    let turret_turned = run("", primary, 0x4000);
    assert!(
        (horizontal(turret_aligned) - 164).abs() <= 2
            && (horizontal(turret_turned) - 164).abs() <= 2,
        "default FLH follows the turret heading and adds TurretOffset"
    );
    assert_ne!(turret_turned, turret_aligned);
    let weapon_body = run(
        "WeaponCount=1\n",
        "ExtraFire.Weapon1=ALT\nExtraFire.Weapon1FLH=64,0,0\nExtraFire.Weapon1OnBody=yes\n",
        0x4000,
    );
    assert!(
        (horizontal(weapon_body) - 64).abs() <= 2,
        "WeaponNOnBody applies to the WeaponX FLH: got {weapon_body:?}"
    );
}

#[test]
fn auto_weapon_fire_flh_and_on_target_override_the_launch_point() {
    let run = |extra: &str| {
        let rules = override_rules(
            "AttachEffectTypes=Auto\n",
            &format!(
                "[Auto]\nDuration=-1\nAutoWeapon.Types=GUN\nAutoWeapon.FireToTarget=yes\n\
                 AutoWeapon.FireOnce=yes\n{extra}"
            ),
        );
        let (mut sim, firer, target) = override_scene(&rules);
        let (entity, attack_target) = sim
            .substrate
            .entities
            .get_mut_with_attack_target(firer)
            .expect("firer attack target");
        let note = entity.note_names();
        attack_target.set(Some(crate::sim::combat::TargetKind::Entity(target)), note);
        set_firer_facing(&mut sim, firer, 0);
        sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
        (
            fired_projectile_origin(&sim, "GUN"),
            object_coord(&sim, target),
        )
    };
    let (base, _) = run("");
    let (flh, _) = run("AutoWeapon.FireFLH=64,32,16\n");
    assert!(
        (flh.x - base.x + 32).abs() <= 2,
        "AutoWeapon.FireFLH rotates its left lateral offset: got {}",
        flh.x - base.x
    );
    assert_eq!(
        (flh.y - base.y, flh.z - base.z),
        (-64, 16),
        "AutoWeapon.FireFLH launches through the Kratos AttachFire forward and height offset"
    );
    let (on_target, target_coord) = run("AutoWeapon.FireFLH=64,32,16\nAutoWeapon.IsOnTarget=yes\n");
    assert_eq!(
        on_target.z - target_coord.z,
        16,
        "AutoWeapon.IsOnTarget applies FireFLH around the target"
    );
    assert!(
        (on_target.x - target_coord.x - 64).abs() <= 2
            && (on_target.y - target_coord.y + 32).abs() <= 2,
        "AutoWeapon.IsOnTarget rotates the FLH around the target by the shooter-to-target direction"
    );
}

#[test]
fn extra_fire_elite_flh_inherits_an_enabled_base_flh() {
    let run = |extra_flh: &str| {
        let rules = override_rules(
            "AttachEffectTypes=Extra\n",
            &format!("[Extra]\nDuration=-1\nExtraFire.ElitePrimary=ALT\n{extra_flh}"),
        );
        let (mut sim, firer, target) = override_scene(&rules);
        sim.entities_mut_for_test()
            .get_mut(firer)
            .unwrap()
            .veterancy
            .set_elite();
        sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
        set_firer_facing(&mut sim, firer, 0);
        let mut effects = FrameEffects::empty();
        sim.kratos_ae_on_fire_target(
            firer,
            0,
            (20, 20),
            (21, 20),
            crate::sim::combat::TargetKind::Entity(target),
            true,
            &rules,
            None,
            &mut effects,
        );
        fired_projectile_origin(&sim, "ALT")
    };
    let base = run("");
    let inherited = run("ExtraFire.PrimaryFLH=64,0,16\n");
    assert_eq!(
        inherited.y - base.y,
        -64,
        "elite ExtraFire without EliteFLH inherits the enabled base FLH"
    );
    assert_eq!(inherited.z - base.z, 16);
    assert!((inherited.x - base.x).abs() <= 2);
}

#[test]
fn extra_fire_flh_falls_back_to_art_and_rules_flh_wins() {
    let art = "[SHOOTER]\nExtraFire.PrimaryFLH=64,0,16\n";
    let run = |extra_flh: &str| {
        let rules = override_rules_with_art(
            "Image=SHOOTER\nAttachEffectTypes=Extra\n",
            &format!("[Extra]\nDuration=-1\nExtraFire.Primary=ALT\n{extra_flh}"),
            art,
        );
        let (mut sim, firer, target) = override_scene(&rules);
        set_firer_facing(&mut sim, firer, 0);
        let mut effects = FrameEffects::empty();
        sim.kratos_ae_on_fire_target(
            firer,
            0,
            (20, 20),
            (21, 20),
            crate::sim::combat::TargetKind::Entity(target),
            true,
            &rules,
            None,
            &mut effects,
        );
        fired_projectile_origin(&sim, "ALT")
    };
    let art_flh = run("");
    let rules_flh = run("ExtraFire.PrimaryFLH=32,0,8\n");
    assert_eq!(
        rules_flh.y - art_flh.y,
        32,
        "an enabled rules FLH overrides the ART ExtraFire.PrimaryFLH fallback"
    );
    assert_eq!(rules_flh.z - art_flh.z, -8);
    assert!((rules_flh.x - art_flh.x).abs() <= 2);
}

fn board_transport_for_extra_fire(
    sim: &mut Simulation,
    transport: u64,
    passenger: u64,
    head_first: Vec<u64>,
) {
    let mut cargo = crate::sim::passenger::PassengerCargo::new(6, 0.0);
    cargo.set_passengers_for_test(head_first);
    let role = crate::sim::passenger::PassengerRole::transport(cargo);
    sim.entities_mut_for_test()
        .get_mut(transport)
        .unwrap()
        .set_passenger_role_for_test(role);
    let role = crate::sim::passenger::PassengerRole::boarded_for_test(transport, false);
    sim.entities_mut_for_test()
        .get_mut(passenger)
        .unwrap()
        .set_passenger_role_for_test(role);
}

#[test]
fn extra_fire_use_alternate_flh_reads_the_transport_cargo_port() {
    let art = "[TARGET]\nAlternateFLH0=64,0,0\nAlternateFLH1=128,0,32\n";
    let run = |weapon: &str| {
        let rules = override_rules_with_art(
            "AttachEffectTypes=Extra\n",
            &format!(
                "[Extra]\nDuration=-1\nExtraFire.Primary={weapon}\n\
                 ExtraFire.PrimaryFLH=32,0,16\n"
            ),
            art,
        );
        let weapon_rules = rules.weapon(weapon).expect("extra fire weapon loaded");
        assert_eq!(
            weapon_rules
                .kratos_attach_effect
                .attach_fire
                .use_alternate_flh,
            weapon == "ALTFLH",
            "AttachFire.UseAlternateFLH parses on ALTFLH"
        );
        let (mut sim, firer, target) = override_scene(&rules);
        board_transport_for_extra_fire(&mut sim, target, firer, vec![999_999, firer]);
        set_firer_facing(&mut sim, firer, 0);
        let mut effects = FrameEffects::empty();
        sim.kratos_ae_on_fire_target(
            firer,
            0,
            (20, 20),
            (21, 20),
            crate::sim::combat::TargetKind::Entity(target),
            true,
            &rules,
            None,
            &mut effects,
        );
        fired_projectile_origin(&sim, weapon)
    };
    let base = run("ALT");
    let alternate = run("ALTFLH");
    assert_eq!(
        alternate.y - base.y,
        -96,
        "UseAlternateFLH takes AlternateFLH1 for the second cargo entry, not the rules FLH"
    );
    assert_eq!(
        alternate.z - base.z,
        16,
        "the transport AlternateFLH height replaces the rules FLH height"
    );
    assert!((alternate.x - base.x).abs() <= 2);
}

#[test]
fn auto_weapon_launch_from_projectile_uses_the_warhead_location() {
    let run = |launch_from_projectile: bool| {
        let rules = rules_with(
            "AttachEffectTypes=Auto\nAffectShooter=no\n",
            &format!(
                "[Auto]\nDuration=-1\nAutoWeapon.Types=GUN\n\
                 AutoWeapon.IsAttackerMark=yes\nAutoWeapon.ReceiverAttack=yes\n\
                 AutoWeapon.FireOnce=yes\nAutoWeapon.LaunchFromProjectile={}\n",
                if launch_from_projectile { "yes" } else { "no" }
            ),
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_41);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let firer = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("firer");
        let target = sim
            .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
            .expect("target");
        let target_position = crate::sim::movement::ground_pose::position_world_coord(
            &sim.entities().get(target).unwrap().position,
        );
        let impact = ProjectileCoord::new(
            target_position.x + 64,
            target_position.y - 32,
            target_position.z + 8,
        );
        let warhead_type = rules.warhead("WH").expect("warhead");
        let warhead_id = sim.intern("WH");
        let owner = sim.entities().get(firer).unwrap().owner();
        crate::sim::combat::world_receiver::apply_area_damage(
            &mut sim,
            &rules,
            None,
            impact,
            1,
            warhead_type,
            false,
            (firer, Some(owner), warhead_id),
            &mut FrameEffects::empty(),
        );
        let instance = sim
            .entities()
            .get(target)
            .unwrap()
            .kratos_attach_effects()
            .instances
            .first()
            .expect("warhead attached AutoWeapon to the target")
            .clone();
        assert!(instance.from_warhead);
        assert_eq!(instance.warhead_location, [impact.x, impact.y, impact.z]);
        sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
        (
            fired_projectile_origin(&sim, "GUN"),
            [impact.x, impact.y, impact.z],
        )
    };
    let (from_warhead, impact) = run(true);
    assert_eq!(
        (from_warhead.x, from_warhead.y, from_warhead.z),
        (impact[0], impact[1], impact[2]),
        "LaunchFromProjectile=yes launches from the AE warhead location"
    );
    let (without_override, impact) = run(false);
    assert_ne!(
        (without_override.x, without_override.y, without_override.z),
        (impact[0], impact[1], impact[2]),
        "LaunchFromProjectile=no keeps the normal shooter launch point"
    );
}

fn attach_fire_filter_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=FIRER\n1=TARGET\n2=FILTERUNIT\n3=FILTERVSUNIT\n\
             4=FILTEROWNUNIT\n5=FILTERHPUNIT\n6=FILTERFLAGUNIT\n\
             [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=FILTER_FIRE\n\
             [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
             [FILTERUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=FILTER_FIRE\n\
             [FILTERVSUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=FILTER_VERSUS\n\
             [FILTEROWNUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=FILTER_OWN\n\
             [FILTERHPUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=FILTER_HP\n\
             [FILTERFLAGUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=FILTER_FLAG\n\
             [WeaponTypes]\n0=FILTER_FIRE\n1=FILTER_VERSUS\n2=FILTER_OWN\n\
             3=FILTER_HP\n4=FILTER_FLAG\n\
             [FILTER_FIRE]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
             [FILTER_VERSUS]\nDamage=1\nRange=5\nROF=20\nWarhead=ZERO_WH\n\
             AttachFire.CheckVersus=yes\n\
             [FILTER_OWN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
             AttachFire.AffectsAllies=no\n\
             [FILTER_HP]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
             AttachFire.OnlyFireWhenHP=0.5,1.0\n\
             [FILTER_FLAG]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
             AttachFire.CheckAA=yes\nAttachFire.CheckAAOnly=yes\n\
             AttachFire.CheckAG=yes\nAttachFire.CheckVersus=no\n\
             AttachFire.OnlyFireWhenHP=0.9,0.1\n\
             AttachFire.OnlyFireWhenTargetHP=0.2,0.8\n\
             AttachFire.AffectTerrain=no\nAttachFire.AffectCell=no\n\
             AttachFire.AffectUnit=no\nAttachFire.AffectsAllies=yes\n\
             AttachFire.AffectsOwner=no\nAttachFire.AffectTypes=TARGET\n\
             AttachFire.OnlyAffectMarks=Tag\n\
             [Warheads]\n0=WH\n1=ZERO_WH\n\
             [WH]\nCellSpread=0\n{OVERRIDE_VERSES}\
             [ZERO_WH]\nCellSpread=0\n\
             Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n"
    )))
    .expect("attach fire filter rules")
}

#[test]
fn attach_fire_filter_gates_custom_weapon_targets() {
    let rules = attach_fire_filter_rules();
    assert!(rules.kratos(), "AttachFire keys switch Kratos on");
    let flags = &rules
        .weapon("FILTER_FLAG")
        .unwrap()
        .kratos_attach_effect
        .attach_fire;
    assert!(flags.check_aa && flags.check_aa_only && flags.check_ag);
    assert!(!flags.check_versus);
    // Kratos `Parser<double>` reads through `%f` (single precision) and
    // widens to `double`.
    assert_eq!(flags.only_fire_when_hp, [0.1_f32 as f64, 0.9_f32 as f64]);
    assert_eq!(
        flags.only_fire_when_target_hp,
        [0.2_f32 as f64, 0.8_f32 as f64]
    );
    assert!(flags.check_shooter_hp && flags.check_target_hp);
    assert!(!flags.affect_terrain && !flags.affect_cell);
    assert!(!flags.filter.affect_unit);
    assert!(!flags.filter.affects_owner && flags.filter.affects_allies);
    assert_eq!(flags.filter.affect_types, ["TARGET"]);
    assert_eq!(flags.filter.only_affect_marks, ["Tag"]);

    let make_scene = |seed: u64| {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let firer = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("firer");
        let target = sim
            .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
            .expect("target");
        (sim, firer, target)
    };
    let fire = |sim: &mut Simulation, firer: u64, target: u64, weapon: &str| {
        sim.fire_custom_weapon_now(
            firer,
            crate::sim::combat::TargetKind::Entity(target),
            weapon,
            0,
            &rules,
            None,
            &mut FrameEffects::empty(),
        )
    };

    let (mut sim, firer, target) = make_scene(0x5A_AA_50);
    assert!(
        fire(&mut sim, firer, target, "FILTER_FIRE"),
        "baseline custom weapon passes the default filter"
    );
    assert!(
        !fire(&mut sim, firer, target, "FILTER_VERSUS"),
        "CheckVersus refuses a warhead with zero versus"
    );
    assert!(
        fire(&mut sim, firer, target, "FILTER_OWN"),
        "AttachFire house filters allow an enemy target"
    );
    let ally = sim
        .spawn_object("TARGET", "Americans", 19, 20, 0, &rules)
        .expect("same-house target");
    let same_house = fire(&mut sim, firer, ally, "FILTER_OWN");
    assert!(
        !same_house,
        "AttachFire.AffectsAllies=no also refuses the owner's house by default"
    );
    sim.entities_mut_for_test()
        .health_mut(firer)
        .unwrap()
        .set(100);
    assert!(
        !fire(&mut sim, firer, target, "FILTER_HP"),
        "OnlyFireWhenHP refuses a shooter below its lower bound"
    );

    let (mut sim, firer, target) = make_scene(0x5A_AA_51);
    sim.entities_mut_for_test()
        .health_mut(firer)
        .unwrap()
        .set(400);
    assert!(
        fire(&mut sim, firer, target, "FILTER_HP"),
        "OnlyFireWhenHP allows a shooter inside its percentage range"
    );
}

fn radial_fire_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [General]\nGravity=6\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n2=RADIALUNIT\n3=RADIALZUNIT\n\
         4=SIMBURSTUNIT\n5=SIMDELAYUNIT\n6=SIMALTUNIT\n7=SIMPAIRUNIT\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=PLAIN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
         [RADIALUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=RADIAL\n\
         [RADIALZUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=RADIALZ\n\
         [SIMBURSTUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=SIMBURST\n\
         [SIMDELAYUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=SIMDELAY\n\
         [SIMALTUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=SIMALT\n\
         [SIMPAIRUNIT]\nStrength=100\nArmor=none\nSpeed=6\nPrimary=SIMPAIR\n\
         [WeaponTypes]\n0=PLAIN\n1=RADIAL\n2=RADIALZ\n3=SIMBURST\n\
         4=SIMDELAY\n5=SIMALT\n6=SIMPAIR\n\
         [PLAIN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\nBurst=3\n\
         Projectile=Shell\nSpeed=100\n\
         [RADIAL]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\nBurst=3\n\
         Projectile=Shell\nSpeed=100\n\
         AttachFire.RadialFire=yes\nAttachFire.RadialAngle=90\nAttachFire.RadialZ=no\n\
         [RADIALZ]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\nBurst=3\n\
         Projectile=Shell\nSpeed=100\n\
         AttachFire.RadialFire=yes\nAttachFire.RadialAngle=0\nAttachFire.RadialZ=yes\n\
         [SIMBURST]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\nBurst=3\n\
         Projectile=Shell\nSpeed=100\n\
         AttachFire.SimulateBurst=yes\nAttachFire.SimulateBurstDelay=5\n\
         AttachFire.SimulateBurstMode=2\n\
         [SIMDELAY]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\nBurst=3\n\
         Projectile=Shell\nSpeed=100\n\
         AttachFire.SimulateBurst=yes\nAttachFire.SimulateBurstDelay=5\n\
         AttachFire.RadialFire=yes\nAttachFire.RadialAngle=90\nAttachFire.RadialZ=no\n\
         [SIMALT]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\nBurst=3\n\
         Projectile=Shell\nSpeed=100\n\
         AttachFire.SimulateBurst=yes\nAttachFire.SimulateBurstDelay=1\n\
         AttachFire.SimulateBurstMode=1\n\
         [SIMPAIR]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\nBurst=2\n\
         Projectile=Shell\nSpeed=100\n\
         AttachFire.SimulateBurst=yes\nAttachFire.SimulateBurstDelay=2\n\
         AttachFire.SimulateBurstMode=3\n\
         [Shell]\nROT=0\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=0\n{OVERRIDE_VERSES}"
    )))
    .expect("radial fire rules")
}

fn radial_scene(rules: &RuleSet, seed: u64) -> (Simulation, u64, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, seed);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, rules)
        .expect("target");
    set_firer_facing(&mut sim, firer, 0);
    let (entity, attack_target) = sim
        .substrate
        .entities
        .get_mut_with_attack_target(firer)
        .expect("firer attack target");
    let note = entity.note_names();
    attack_target.set(Some(crate::sim::combat::TargetKind::Entity(target)), note);
    (sim, firer, target)
}

fn custom_weapon_velocities(sim: &Simulation, weapon: &str) -> Vec<[f64; 3]> {
    let mut values: Vec<[f64; 3]> = sim
        .projectiles
        .iter()
        .filter_map(|(_, projectile)| {
            (projectile
                .payload()
                .installed_weapon()
                .map(|id| sim.interner.resolve(id))
                == Some(weapon))
            .then(|| {
                let velocity = projectile.velocity();
                [
                    f64::from_bits(velocity.x.bits()),
                    f64::from_bits(velocity.y.bits()),
                    f64::from_bits(velocity.z.bits()),
                ]
            })
        })
        .collect();
    values.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
    values
}

#[test]
fn attach_fire_radial_and_simulate_burst_keys_parse_with_native_defaults() {
    let rules = radial_fire_rules();
    assert!(rules.kratos());
    assert!(rules.weapon("RADIAL").is_some());
    assert!(rules.weapon("RADIALZ").is_some());
    assert!(rules.weapon("SIMBURST").is_some());
    let radial_weapon = rules.weapon("RADIAL").unwrap();
    assert!(radial_weapon.kratos_attach_effect.attach_fire.radial_fire);
    let plain = &rules
        .weapon("PLAIN")
        .unwrap()
        .kratos_attach_effect
        .attach_fire;
    assert!(!plain.radial_fire && !plain.simulate_burst);
    assert_eq!(plain.radial_angle, 180);
    assert!(plain.radial_z);
    assert_eq!(plain.simulate_burst_delay, 7);
    assert_eq!(plain.simulate_burst_mode, 0);
    let radial = &rules
        .weapon("RADIAL")
        .unwrap()
        .kratos_attach_effect
        .attach_fire;
    assert!(radial.radial_fire);
    assert_eq!(radial.radial_angle, 90);
    assert!(!radial.radial_z);
    let simulate = &rules
        .weapon("SIMBURST")
        .unwrap()
        .kratos_attach_effect
        .attach_fire;
    assert!(simulate.simulate_burst);
    assert_eq!(simulate.simulate_burst_delay, 5);
    assert_eq!(simulate.simulate_burst_mode, 2);
}

#[test]
fn attach_fire_custom_burst_launches_every_shot_and_radial_fire_fans_them() {
    let rules = radial_fire_rules();
    let (mut sim, firer, target) = radial_scene(&rules, 0x5A_AA_60);
    let mut effects = FrameEffects::empty();
    assert!(sim.fire_custom_weapon_now(
        firer,
        crate::sim::combat::TargetKind::Entity(target),
        "PLAIN",
        0,
        &rules,
        None,
        &mut effects,
    ));
    let plain = custom_weapon_velocities(&sim, "PLAIN");
    assert_eq!(
        plain.len(),
        3,
        "AttachFire spreads a Burst=3 custom weapon into all three shots"
    );
    assert_eq!(plain[0], plain[1]);
    assert_eq!(plain[1], plain[2]);

    let (mut sim, firer, target) = radial_scene(&rules, 0x5A_AA_61);
    assert!(sim.fire_custom_weapon_now(
        firer,
        crate::sim::combat::TargetKind::Entity(target),
        "RADIAL",
        0,
        &rules,
        None,
        &mut effects,
    ));
    let radial = custom_weapon_velocities(&sim, "RADIAL");
    assert_eq!(radial.len(), 3);
    assert!(
        radial.iter().all(|velocity| velocity[1] < 0.0),
        "facing 0 makes the RadialAngle=90 fan face north: {radial:?}"
    );
    assert!(
        radial[0][0] < 0.0 && radial[2][0] > 0.0,
        "outer shots spread to both sides of the facing"
    );
    assert!(
        radial.iter().all(|velocity| velocity[2] == 0.0),
        "RadialZ=no keeps every shot in the horizontal plane"
    );
}

fn custom_weapon_origins(sim: &Simulation, weapon: &str) -> Vec<(i32, i32)> {
    sim.projectiles
        .iter()
        .filter_map(|(_, projectile)| {
            (projectile
                .payload()
                .installed_weapon()
                .map(|id| sim.interner.resolve(id))
                == Some(weapon))
            .then(|| {
                let origin = projectile.launch_origin();
                (origin.x, origin.y)
            })
        })
        .collect()
}

fn radial_launch() -> crate::sim::combat::fire_coord::CustomFireLaunch {
    crate::sim::combat::fire_coord::CustomFireLaunch {
        flh: [0, 100, 0],
        is_on_target: false,
        on_body: true,
        source_pos: None,
    }
}

#[test]
fn attach_fire_simulate_burst_releases_one_radial_shot_per_delay() {
    let rules = radial_fire_rules();
    let (mut sim, firer, target) = radial_scene(&rules, 0x5A_AA_63);
    assert!(sim.fire_custom_weapon_now(
        firer,
        crate::sim::combat::TargetKind::Entity(target),
        "SIMDELAY",
        0,
        &rules,
        None,
        &mut FrameEffects::empty(),
    ));
    let after_first = custom_weapon_velocities(&sim, "SIMDELAY");
    assert_eq!(after_first.len(), 1);
    assert!(after_first[0][0] < 0.0, "index 0 is the left fan shot");

    for _ in 0..4 {
        sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    }
    assert_eq!(
        custom_weapon_velocities(&sim, "SIMDELAY").len(),
        1,
        "shots wait SimulateBurstDelay=5 updates"
    );
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    let after_second = custom_weapon_velocities(&sim, "SIMDELAY");
    assert_eq!(after_second.len(), 2);
    assert!(
        after_second[1][0].abs() < 1.0 && after_second[1][1] < 0.0,
        "index 1 is the centred fan shot: {after_second:?}"
    );

    for _ in 0..4 {
        sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    }
    assert_eq!(custom_weapon_velocities(&sim, "SIMDELAY").len(), 2);
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    let all = custom_weapon_velocities(&sim, "SIMDELAY");
    assert_eq!(all.len(), 3);
    assert!(all[2][0] > 0.0, "index 2 is the right fan shot");
    assert!(
        sim.substrate
            .entities
            .get(firer)
            .unwrap()
            .kratos_attach_effects()
            .simulate_bursts
            .is_empty()
    );
}

#[test]
fn attach_fire_simulate_burst_modes_mirror_the_flh_y() {
    let rules = radial_fire_rules();
    let launch = radial_launch();
    let (mut sim, firer, target) = radial_scene(&rules, 0x5A_AA_64);
    assert!(sim.fire_custom_weapon_now_with_range(
        firer,
        crate::sim::combat::TargetKind::Entity(target),
        "SIMALT",
        0,
        true,
        None,
        None,
        Some(launch),
        None,
        &rules,
        None,
        &mut FrameEffects::empty(),
    ));
    let first = custom_weapon_origins(&sim, "SIMALT");
    assert_eq!(first.len(), 1);
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    let second = custom_weapon_origins(&sim, "SIMALT");
    assert_eq!(second.len(), 2);
    assert_ne!(second[1], first[0], "mode 1 flips the FLH on the next shot");
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    let third = custom_weapon_origins(&sim, "SIMALT");
    assert_eq!(third.len(), 3);
    assert_eq!(third[2], first[0], "mode 1 flips back on the third shot");

    let (mut sim, firer, target) = radial_scene(&rules, 0x5A_AA_65);
    assert!(sim.fire_custom_weapon_now_with_range(
        firer,
        crate::sim::combat::TargetKind::Entity(target),
        "SIMBURST",
        0,
        true,
        None,
        None,
        Some(launch),
        None,
        &rules,
        None,
        &mut FrameEffects::empty(),
    ));
    let first = custom_weapon_origins(&sim, "SIMBURST");
    assert_eq!(first.len(), 1);
    for _ in 0..5 {
        sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    }
    let second = custom_weapon_origins(&sim, "SIMBURST");
    assert_eq!(second.len(), 2);
    assert_eq!(
        second[1], first[0],
        "mode 2 keeps the first half on the same side"
    );
    for _ in 0..5 {
        sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    }
    let third = custom_weapon_origins(&sim, "SIMBURST");
    assert_eq!(third.len(), 3);
    assert_ne!(
        third[2], first[0],
        "mode 2 mirrors the second half of the burst"
    );
}

#[test]
fn attach_fire_simulate_burst_mode3_fires_mirrored_pairs_on_each_step() {
    let rules = radial_fire_rules();
    let (mut sim, firer, target) = radial_scene(&rules, 0x5A_AA_66);
    assert!(sim.fire_custom_weapon_now_with_range(
        firer,
        crate::sim::combat::TargetKind::Entity(target),
        "SIMPAIR",
        0,
        true,
        None,
        None,
        Some(radial_launch()),
        None,
        &rules,
        None,
        &mut FrameEffects::empty(),
    ));
    let first = custom_weapon_origins(&sim, "SIMPAIR");
    assert_eq!(first.len(), 2, "mode 3 fires both sides immediately");
    assert_ne!(first[0], first[1]);
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    assert_eq!(custom_weapon_origins(&sim, "SIMPAIR").len(), 2);
    sim.update_kratos_attach_effects(firer, &rules, &mut FrameEffects::empty());
    let second = custom_weapon_origins(&sim, "SIMPAIR");
    assert_eq!(second.len(), 4, "mode 3 fires another mirrored pair");
    let mut first_pair = vec![first[0], first[1]];
    let mut second_pair = vec![second[2], second[3]];
    first_pair.sort();
    second_pair.sort();
    assert_eq!(first_pair, second_pair);
    assert!(
        sim.substrate
            .entities
            .get(firer)
            .unwrap()
            .kratos_attach_effects()
            .simulate_bursts
            .is_empty()
    );
}

#[test]
fn attach_fire_radial_z_tilts_the_middle_shot_upward() {
    let rules = radial_fire_rules();
    let (mut sim, firer, target) = radial_scene(&rules, 0x5A_AA_62);
    assert!(sim.fire_custom_weapon_now(
        firer,
        crate::sim::combat::TargetKind::Entity(target),
        "RADIALZ",
        0,
        &rules,
        None,
        &mut FrameEffects::empty(),
    ));
    let radial = custom_weapon_velocities(&sim, "RADIALZ");
    assert_eq!(radial.len(), 3);
    assert!(
        radial.iter().all(|velocity| velocity[1] < 0.0),
        "RadialAngle=0 keeps every shot on the firing facing: {radial:?}"
    );
    assert_eq!(
        radial.iter().filter(|velocity| velocity[2] > 0.0).count(),
        1,
        "RadialZ gives the odd middle shot a positive Z velocity"
    );
}

#[test]
fn stand_spawns_at_the_offset_and_follows_its_master() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[StandTest]\nDuration=-1\nStand.Type=GIFT\nStand.Offset=64,0,0\n\
         Stand.Direction=4\n",
    );
    let firer_owner = sim.entities().get(firer).unwrap().owner();
    let attached = sim.kratos_ae_attach_one(
        target,
        "StandTest",
        crate::sim::kratos_attach_effect::KratosAeAttachContext {
            source_entity: Some(firer),
            source_house: Some(firer_owner),
            ..Default::default()
        },
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    let frame = sim.session.binary_frame();
    let east = crate::util::direction_tables::facing16_between([0, 0], [100, 0]);
    if let Some((entity, body)) = sim.substrate.entities.get_mut_with_body_facing(target) {
        body.snap(east, frame);
        if let Some(barrel) = entity.barrel_facing.as_mut() {
            barrel.snap(east, frame);
        }
    }
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let stands: Vec<u64> = sim
        .entities()
        .iter_sorted()
        .filter(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        stands.len(),
        1,
        "the Stand module creates its configured unit"
    );
    let stand = stands[0];
    let host_coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let stand_coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(stand).unwrap().position,
    );
    assert_eq!(
        (stand_coord.x, stand_coord.y),
        (host_coord.x + 64, host_coord.y)
    );
    assert_eq!(
        sim.entities().get(stand).unwrap().owner(),
        firer_owner,
        "the stand starts in the AE source house"
    );
    let stand_facing = sim
        .entities_mut_for_test()
        .get_mut_with_body_facing(stand)
        .map(|(_, facing)| facing.current(frame))
        .unwrap();
    assert_eq!(
        stand_facing,
        east.wrapping_sub(0x4000),
        "Direction=4 turns the stand 90 degrees clockwise from the master"
    );

    if let Some(entity) = sim.entities_mut_for_test().get_mut(target) {
        entity
            .position
            .put_location(crate::sim::sim_geo::DriveCoord {
                x: host_coord.x + 256,
                y: host_coord.y + 64,
                z: host_coord.z,
            });
    }
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let moved_host = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let moved_stand = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(stand).unwrap().position,
    );
    assert_eq!(
        (moved_stand.x, moved_stand.y),
        (moved_host.x + 64, moved_host.y),
        "the stand tracks the master's FLH offset every frame"
    );
}

#[test]
fn stand_disappears_when_its_effect_ends() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[StandTest]\nDuration=2\nStand.Type=GIFT\nStand.Offset=0,0,0\n",
    );
    let attached = sim.kratos_ae_attach_one(
        target,
        "StandTest",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    let count_stands = |sim: &Simulation| {
        sim.entities()
            .iter_sorted()
            .filter(|(id, entity)| {
                sim.interner.resolve(entity.type_ref()) == "GIFT"
                    && crate::sim::kratos_attach_effect::kratos_entity_alive(sim.entities(), *id)
            })
            .count()
    };
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(count_stands(&sim), 1);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    sim.apply_call_follow_ups_for_test(&rules);
    assert_eq!(
        count_stands(&sim),
        0,
        "expiring AttachEffect removes its stand"
    );
}

#[test]
fn stand_same_house_syncs_to_the_master_owner() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "[StandTest]\nDuration=-1\nStand.Type=GIFT\nStand.SameHouse=yes\n\
         Stand.IsVirtualTurret=yes\n",
    );
    let firer_owner = sim.entities().get(firer).unwrap().owner();
    let target_owner = sim.entities().get(target).unwrap().owner();
    assert_ne!(firer_owner, target_owner, "fixture houses differ");
    let attached = sim.kratos_ae_attach_one(
        target,
        "StandTest",
        crate::sim::kratos_attach_effect::KratosAeAttachContext {
            source_entity: Some(firer),
            source_house: Some(firer_owner),
            ..Default::default()
        },
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    let stand = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .expect("stand spawned");
    assert_eq!(sim.entities().get(stand).unwrap().owner(), firer_owner);
    sim.update_kratos_attach_effects(target, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.entities().get(stand).unwrap().owner(),
        target_owner,
        "SameHouse with IsVirtualTurret follows the master's owner"
    );
}

fn direct_kratos_damage(sim: &mut Simulation, rules: &RuleSet, target: u64, damage: i32) {
    let warhead = sim.intern("WH");
    let hit = crate::sim::combat::EntityDamageEvent::direct_receiver(
        target,
        damage,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        warhead,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    sim.commit_direct_damage_receiver(rules, None, hit, &mut FrameEffects::empty());
}

fn spawn_test_stand(sim: &mut Simulation, rules: &RuleSet, master: u64) -> u64 {
    let attached = sim.kratos_ae_attach_one(
        master,
        "StandTest",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(master, rules, &mut FrameEffects::empty());
    let stand = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .expect("stand spawned");
    stand
}

#[test]
fn stand_damage_from_master_splits_incoming_damage() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[StandTest]\nDuration=-1\nStand.Type=GIFT\nStand.Immune=no\nStand.DamageFromMaster=0.5\n",
    );
    let stand = spawn_test_stand(&mut sim, &rules, target);
    direct_kratos_damage(&mut sim, &rules, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(450),
        "the master keeps the unshared half of the hit"
    );
    assert_eq!(
        sim.entities().health(stand).map(|health| health.current()),
        Some(50),
        "the stand receives the shared half"
    );
    direct_kratos_damage(&mut sim, &rules, target, -40);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(490),
        "healing is not shared unless AllowShareRepair is enabled"
    );
    assert_eq!(
        sim.entities().health(stand).map(|health| health.current()),
        Some(50)
    );
}

#[test]
fn stand_damage_to_master_and_immune_handle_stand_receiver() {
    let (mut sim, rules, _firer, target) = scene(
        "",
        "[StandTest]\nDuration=-1\nStand.Type=GIFT\nStand.Immune=no\nStand.DamageToMaster=0.5\n",
    );
    let stand = spawn_test_stand(&mut sim, &rules, target);
    direct_kratos_damage(&mut sim, &rules, stand, 100);
    assert_eq!(
        sim.entities().health(stand).map(|health| health.current()),
        Some(50),
        "the stand keeps the unshared half of the hit"
    );
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(450),
        "the master receives the shared half"
    );
    if let Some(entity) = sim.entities_mut_for_test().get_mut(stand) {
        let mut state = entity.take_kratos_attach_effects();
        if let Some(link) = state.stand_link.as_mut() {
            link.data.immune = true;
        }
        entity.set_kratos_attach_effects(state);
    }
    direct_kratos_damage(&mut sim, &rules, stand, 100);
    assert_eq!(
        sim.entities().health(stand).map(|health| health.current()),
        Some(50),
        "Immune zeroes damage on the stand"
    );
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(450),
        "Immune skips the transfer to the master"
    );
}

#[test]
fn ignore_stand_share_damage_warhead_skips_master_split() {
    let (mut sim, rules, _firer, target) = scene(
        "IgnoreStandShareDamage=yes\n",
        "[StandTest]\nDuration=-1\nStand.Type=GIFT\nStand.Immune=no\nStand.DamageFromMaster=0.5\n",
    );
    let stand = spawn_test_stand(&mut sim, &rules, target);
    direct_kratos_damage(&mut sim, &rules, target, 100);
    assert_eq!(
        sim.entities().health(target).map(|health| health.current()),
        Some(400),
        "the master takes the full hit"
    );
    assert_eq!(
        sim.entities().health(stand).map(|health| health.current()),
        Some(100),
        "the stand receives no share"
    );
}

#[test]
fn stand_use_master_ammo_debits_the_master_and_restarts_reload() {
    let rules = override_rules(
        "Ammo=5\nReload=20\nAttachEffectTypes=StandMaster\n",
        "[StandMaster]\nDuration=-1\nStand.Type=ALTUNIT\nStand.Immune=no\n\
         Stand.UseMasterAmmo=yes\nStand.Offset=0,0,0\n",
    );
    let (mut sim, master, target) = override_scene(&rules);
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    let stand = sim
        .entities()
        .get(master)
        .and_then(|entity| {
            entity
                .kratos_attach_effects()
                .instances
                .iter()
                .find_map(|instance| instance.stand_id)
        })
        .expect("stand spawned");
    assert_eq!(
        sim.entities()
            .get(master)
            .unwrap()
            .ammo()
            .map(|a| a.current()),
        Some(5)
    );
    assert!(sim.fire_weapon_now(
        stand,
        crate::sim::combat::TargetKind::Entity(target),
        0,
        &rules,
        None,
        &mut FrameEffects::empty(),
    ));
    assert_eq!(
        sim.entities()
            .get(master)
            .unwrap()
            .ammo()
            .map(|a| a.current()),
        Some(4),
        "UseMasterAmmo debits one round from the master"
    );
    let frame = sim.session.binary_frame() as i32;
    assert!(
        sim.entities()
            .get(master)
            .unwrap()
            .ammo_reload_timer()
            .remaining(frame)
            > 0,
        "the master's reload clock starts after the shared shot"
    );
}

#[test]
fn stand_use_master_ammo_leaves_an_empty_master_untouched() {
    let rules = override_rules(
        "Ammo=0\nReload=20\nAttachEffectTypes=StandMaster\n",
        "[StandMaster]\nDuration=-1\nStand.Type=ALTUNIT\nStand.Immune=no\n\
         Stand.UseMasterAmmo=yes\nStand.Offset=0,0,0\n",
    );
    let (mut sim, master, target) = override_scene(&rules);
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    let stand = sim
        .entities()
        .get(master)
        .and_then(|entity| {
            entity
                .kratos_attach_effects()
                .instances
                .iter()
                .find_map(|instance| instance.stand_id)
        })
        .expect("stand spawned");
    assert!(sim.fire_weapon_now(
        stand,
        crate::sim::combat::TargetKind::Entity(target),
        0,
        &rules,
        None,
        &mut FrameEffects::empty(),
    ));
    assert_eq!(
        sim.entities()
            .get(master)
            .unwrap()
            .ammo()
            .map(|a| a.current()),
        Some(0),
        "an empty master does not go negative"
    );
    let frame = sim.session.binary_frame() as i32;
    assert_eq!(
        sim.entities()
            .get(master)
            .unwrap()
            .ammo_reload_timer()
            .remaining(frame),
        0,
        "an empty master does not start reloading"
    );
}

fn try_select_stand(sim: &mut Simulation, rules: &RuleSet, id: u64) -> bool {
    sim.techno_select(id, crate::sim::world::UninitContext::new(rules))
}

#[test]
fn stand_virtual_unit_refuses_selection_and_select_to_master_selects_master() {
    let (mut sim, rules, firer, _target) = scene(
        "",
        "[StandTest]\nDuration=-1\nStand.Type=GIFT\nStand.SelectToMaster=yes\n",
    );
    let stand = spawn_test_stand(&mut sim, &rules, firer);
    assert!(!sim.can_select_object(stand, &rules));
    assert!(
        !try_select_stand(&mut sim, &rules, stand),
        "a VirtualUnit stand refuses selection"
    );
    assert!(!sim.entities().is_selected(stand));
    assert!(
        sim.entities().is_selected(firer),
        "SelectToMaster redirects the selection to its master"
    );
}

#[test]
fn stand_virtual_unit_no_makes_the_stand_selectable() {
    let (mut sim, rules, firer, _target) = scene(
        "",
        "[StandTest]\nDuration=-1\nStand.Type=GIFT\nStand.VirtualUnit=no\n",
    );
    let stand = spawn_test_stand(&mut sim, &rules, firer);
    assert!(sim.can_select_object(stand, &rules));
    assert!(try_select_stand(&mut sim, &rules, stand));
    assert!(sim.entities().is_selected(stand));
    assert!(
        !sim.entities().is_selected(firer),
        "without SelectToMaster the master is not selected"
    );
}

fn stand_experience_rules(stand_extra: &str, master_extra: &str) -> RuleSet {
    stand_motion_rules(stand_extra, master_extra, "")
}

fn stand_motion_rules(stand_extra: &str, master_extra: &str, gift_extra: &str) -> RuleSet {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n2=GIFT\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=0\n\
         [GIFT]\nStrength=100\nArmor=none\nSpeed=6\nTrainable=yes\nCost=1000\nPrimary=GUN\n{gift_extra}\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nTrainable=yes\nCost=1000\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\nTrainable=yes\nCost=1000\n{master_extra}\
         [StandTest]\nDuration=-1\nStand.Type=GIFT\n{stand_extra}"
    )))
    .expect("stand experience rules");
    assert!(rules.kratos(), "Stand keys switch Kratos on");
    rules
}

fn stand_train_rules(host_extra: &str, ae_sections: &str) -> RuleSet {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=GIFT\n2=GIFT2\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=0\n\
         [GIFT]\nStrength=100\nArmor=none\nSpeed=6\nTrainable=yes\nCost=1000\nPrimary=GUN\nLocomotor=Drive\n\
         [GIFT2]\nStrength=100\nArmor=none\nSpeed=6\nTrainable=yes\nCost=1000\nPrimary=GUN\nLocomotor=Drive\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nTrainable=yes\nCost=1000\n{host_extra}\
         {ae_sections}"
    )))
    .expect("stand train rules");
    assert!(rules.kratos(), "Stand keys switch Kratos on");
    rules
}

fn train_stand_world(sim: &Simulation, id: u64) -> [i32; 3] {
    let coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(id).unwrap().position,
    );
    [coord.x, coord.y, coord.z]
}

fn set_train_master_world(sim: &mut Simulation, master: u64, to: [i32; 3]) {
    if let Some(entity) = sim.entities_mut_for_test().get_mut(master) {
        entity
            .position
            .put_location(crate::sim::sim_geo::DriveCoord {
                x: to[0],
                y: to[1],
                z: to[2],
            });
    }
}

fn record_stand_kill(sim: &mut Simulation, rules: &RuleSet, killer: u64, victim: u64) {
    sim.substrate
        .entities
        .health_mut_for_test(victim)
        .unwrap()
        .set_for_test(0);
    sim.record_the_kill(
        victim,
        crate::sim::combat::KillSource::Techno(Some(killer)),
        crate::sim::combat::KillCallback::Terminal,
        crate::sim::world::UninitContext::new(rules),
    );
}

#[test]
fn stand_kill_experience_transfers_to_master_and_skips_the_stand_award() {
    use crate::sim::combat::veterancy::accumulate;
    use crate::util::native_x87::NativeF32Bits;
    let rules = stand_experience_rules("Stand.ExperienceToMaster=0.5\n", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_41);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let victim = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("victim");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    record_stand_kill(&mut sim, &rules, stand, victim);
    let expected_master = accumulate(
        NativeF32Bits::POSITIVE_ZERO,
        1000,
        500,
        rules.general.veteran_ratio,
        rules.general.veteran_cap,
    );
    assert_eq!(
        sim.entities().get(master).unwrap().veterancy.raw(),
        expected_master,
        "the master receives ExperienceToMaster's share of the award"
    );
    assert_eq!(
        sim.entities().get(stand).unwrap().veterancy.raw(),
        NativeF32Bits::POSITIVE_ZERO,
        "a rookie Stand gives the whole award away and skips its own award"
    );
}

#[test]
fn stand_experience_to_spawn_owner_redirects_a_spawned_master() {
    use crate::sim::combat::veterancy::accumulate;
    use crate::util::native_x87::NativeF32Bits;
    let rules = stand_experience_rules(
        "Stand.ExperienceToMaster=0.25\nStand.ExperienceToSpawnOwner=yes\n",
        "Spawned=yes\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_42);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let spawn_owner = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("spawn owner");
    let master = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("master");
    let victim = sim
        .spawn_object("TARGET", "Americans", 22, 20, 0, &rules)
        .expect("victim");
    sim.entities_mut_for_test()
        .get_mut(master)
        .unwrap()
        .seldom
        .spawn_owner_id
        .set_for_test(Some(spawn_owner));
    let stand = spawn_test_stand(&mut sim, &rules, master);
    record_stand_kill(&mut sim, &rules, stand, victim);
    let expected_spawn_owner = accumulate(
        NativeF32Bits::POSITIVE_ZERO,
        1000,
        250,
        rules.general.veteran_ratio,
        rules.general.veteran_cap,
    );
    assert_eq!(
        sim.entities().get(spawn_owner).unwrap().veterancy.raw(),
        expected_spawn_owner,
        "ExperienceToSpawnOwner pays the spawned master's spawn owner"
    );
    assert_eq!(
        sim.entities().get(master).unwrap().veterancy.raw(),
        NativeF32Bits::POSITIVE_ZERO,
        "the spawned master keeps nothing"
    );
    assert_eq!(
        sim.entities().get(stand).unwrap().veterancy.raw(),
        NativeF32Bits::POSITIVE_ZERO,
        "the Stand keeps nothing"
    );
}

#[test]
fn stand_death_weapon_owner_is_redirected_to_its_trainable_master() {
    let rules = stand_experience_rules("", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_43);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    let detonation = crate::sim::combat::death_weapon_detonation(
        &mut sim.interner,
        &sim.substrate,
        &sim.map.resolved_terrain,
        stand,
        &rules,
        None,
    )
    .expect("Stand's death weapon detonates");
    assert_eq!(
        detonation.source_id, master,
        "the death weapon bullet is owned by the trainable master"
    );
}

#[test]
fn stand_stick_on_floor_snaps_grounded_stand_and_keeps_airborne_offset() {
    let rules = stand_experience_rules(
        "Stand.Offset=0,0,100\nStand.SameMoving=yes\nStand.StickOnFloor=yes\n",
        "",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_47);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    let host_coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(master).unwrap().position,
    );
    let spawned_stand = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(stand).unwrap().position,
    );
    assert_eq!(
        spawned_stand.z,
        host_coord.z + 100,
        "the spawn offset starts the Stand 100 leptons above its master"
    );
    let terrain = sim.map.resolved_terrain.as_ref();
    let path_grid = sim.path_grid();
    let stand_ground = crate::sim::movement::ground_pose::ground_surface_z_at(
        [spawned_stand.x, spawned_stand.y],
        false,
        terrain,
        path_grid,
    )
    .expect("flat test terrain has a ground surface");
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    let snapped = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(stand).unwrap().position,
    );
    assert_eq!(
        snapped.z, stand_ground,
        "a grounded master's Stand snaps to its own cell's floor"
    );

    if let Some(entity) = sim.entities_mut_for_test().get_mut(master) {
        entity
            .position
            .put_location(crate::sim::sim_geo::DriveCoord {
                x: host_coord.x,
                y: host_coord.y,
                z: host_coord.z + 200,
            });
    }
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    let airborne_stand = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(stand).unwrap().position,
    );
    assert_eq!(
        airborne_stand.z,
        host_coord.z + 300,
        "an airborne master keeps the Stand's full FLH Z offset"
    );
}

#[test]
fn stand_same_tilter_copies_master_tilt_and_rotates_by_facing() {
    let rules = stand_experience_rules(
        "Stand.FreeDirection=yes\nStand.Offset=0,0,0\nStand.SameTilter=yes\n",
        "",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    let frame = sim.session.binary_frame();
    let east = crate::util::direction_tables::facing16_between([0, 0], [100, 0]);
    if let Some((entity, body)) = sim.substrate.entities.get_mut_with_body_facing(master) {
        body.snap(east, frame);
        if let Some(barrel) = entity.barrel_facing.as_mut() {
            barrel.snap(east, frame);
        }
    }
    let mut master_rocking = crate::sim::rocking::RockingState::default();
    master_rocking.set_angles_native_for_test([0.25, -0.5]);
    sim.entities_mut_for_test()
        .set_rocking_for_test(master, Some(master_rocking));
    if let Some((entity, body)) = sim.substrate.entities.get_mut_with_body_facing(stand) {
        body.snap(east, frame);
        if let Some(barrel) = entity.barrel_facing.as_mut() {
            barrel.snap(east, frame);
        }
    }
    let mut stand_rocking = crate::sim::rocking::RockingState::default();
    stand_rocking.set_angles_native_for_test([9.0, 9.0]);
    stand_rocking.set_vel_sideways_native(crate::util::native_x87::NativeF32Bits::from_bits(
        1.0f32.to_bits(),
    ));
    stand_rocking.set_vel_forwards_native(crate::util::native_x87::NativeF32Bits::from_bits(
        2.0f32.to_bits(),
    ));
    sim.entities_mut_for_test()
        .set_rocking_for_test(stand, Some(stand_rocking));
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    let master_bits = sim.entities().rocking(master).unwrap().native_bits();
    let stand_bits = sim.entities().rocking(stand).unwrap().native_bits();
    assert_eq!(
        &stand_bits[0..2],
        &master_bits[0..2],
        "aligned facings copy the master's tilt words unchanged"
    );
    assert_eq!(
        &stand_bits[2..4],
        &[0, 0],
        "the Stand's own rocking rates are cleared"
    );

    if let Some((_, body)) = sim.substrate.entities.get_mut_with_body_facing(stand) {
        body.snap(east.wrapping_add(0x4000), frame);
    }
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    let [sideways, forwards] = sim.entities().rocking(stand).unwrap().angles_native();
    assert!(
        (forwards - 0.25).abs() < 0.01 && (sideways - 0.5).abs() < 0.01,
        "a quarter-turn facing difference rotates the tilt: sideways={sideways} forwards={forwards}"
    );
}

#[test]
fn stand_remove_at_sinking_removes_the_stand() {
    let rules = stand_experience_rules("Stand.RemoveAtSinking=yes\n", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_49);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    *sim.entities_mut_for_test()
        .get_mut(master)
        .unwrap()
        .sinking_mut() = crate::sim::world::SinkingState::active_for_test();
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    sim.apply_call_follow_ups_for_test(&rules);
    assert!(
        !crate::sim::kratos_attach_effect::kratos_entity_alive(sim.entities(), stand),
        "RemoveAtSinking removes the Stand peacefully when the master sinks"
    );
    assert!(
        sim.entities()
            .get(master)
            .unwrap()
            .kratos_attach_effects()
            .instances
            .iter()
            .all(|instance| instance.stand_id.is_none()),
        "the instance no longer points at the removed Stand"
    );
}

#[test]
fn stand_update_placement_remove_keeps_it_out_of_cell_occupancy() {
    let rules = stand_experience_rules("Stand.Offset=0,0,0\n", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4B);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    let start = {
        let entity = sim.entities().get(stand).unwrap();
        (entity.position.rx(), entity.position.ry())
    };
    assert!(
        sim.substrate.occupancy.contains_entity(20, 20, master),
        "the master remains in its cell list"
    );
    assert!(
        !sim.substrate
            .occupancy
            .contains_entity(start.0, start.1, stand),
        "spawning the Stand removes it from the cell occupancy list"
    );
    let master_coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(master).unwrap().position,
    );
    if let Some(entity) = sim.entities_mut_for_test().get_mut(master) {
        entity
            .position
            .put_location(crate::sim::sim_geo::DriveCoord {
                x: master_coord.x + 4 * 256,
                y: master_coord.y + 2 * 256,
                z: master_coord.z,
            });
    }
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    let moved = {
        let entity = sim.entities().get(stand).unwrap();
        (entity.position.rx(), entity.position.ry())
    };
    assert_ne!(moved, start, "the Stand followed the moved master");
    assert!(
        !sim.substrate
            .occupancy
            .contains_entity(moved.0, moved.1, stand),
        "following a master does not put the Stand back into a cell list"
    );
}

#[test]
fn stand_z_offset_orders_ground_ysort_relative_to_master() {
    for (z_offset, extra, stand_before_master) in [
        (-5, "", true),
        (5, "", false),
        (-5, "Stand.IsTrain=yes\n", false),
    ] {
        let rules = stand_motion_rules(
            &format!("Stand.Offset=0,0,0\nStand.ZOffset={z_offset}\n{extra}"),
            "",
            "Locomotor=Drive\n",
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4D);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let master = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("master");
        let stand = spawn_test_stand(&mut sim, &rules, master);
        let order = sim.ground_draw_order(Some(&rules));
        let master_index = order
            .iter()
            .position(|&id| id == master)
            .expect("master in Ground order");
        let stand_index = order
            .iter()
            .position(|&id| id == stand)
            .expect("stand in Ground order");
        if stand_before_master {
            assert!(
                stand_index < master_index,
                "negative ZOffset ({z_offset}, {extra:?}) draws the Stand below its master"
            );
        } else {
            assert!(
                stand_index > master_index,
                "positive ZOffset or IsTrain ({z_offset}, {extra:?}) keeps the Stand above its master"
            );
        }
    }
}

#[test]
fn stand_air_layer_follows_master_and_orders_by_z_offset() {
    use crate::sim::world::display_layers::DisplayLayer;
    for (z_offset, extra, stand_before_master) in [
        (-5, "", true),
        (5, "", false),
        (-5, "Stand.IsTrain=yes\n", false),
    ] {
        let rules = stand_motion_rules(
            &format!("Stand.Offset=0,0,0\nStand.ZOffset={z_offset}\n{extra}"),
            "",
            "Locomotor=Drive\n",
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4E);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let master = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("master");
        let stand = spawn_test_stand(&mut sim, &rules, master);
        Simulation::submit_object_display(&mut sim.substrate, master, DisplayLayer::AIR);
        sim.resubmit_entity_display_with_rules_for_test(stand, &rules);
        let is_train = extra.contains("Stand.IsTrain=yes");
        if is_train {
            assert_eq!(
                sim.display_layers().layer_of(stand),
                Some(DisplayLayer::GROUND),
                "IsTrain Stands keep their own layer"
            );
            Simulation::submit_object_display(&mut sim.substrate, stand, DisplayLayer::AIR);
        } else {
            assert_eq!(
                sim.display_layers().layer_of(stand),
                Some(DisplayLayer::AIR),
                "a non-train Foot Stand follows its master's layer"
            );
            if !stand_before_master {
                // Resubmit the master after its Stand so submission order
                // would put it later; ZOffset >= 0 must still keep the Stand above.
                Simulation::submit_object_display(&mut sim.substrate, master, DisplayLayer::AIR);
            }
        }
        let air_order: Vec<u64> = sim
            .display_draw_order(Some(&rules))
            .into_iter()
            .filter(|(layer, _)| *layer == DisplayLayer::AIR)
            .map(|(_, id)| id)
            .collect();
        let master_index = air_order
            .iter()
            .position(|&id| id == master)
            .expect("master in Air order");
        let stand_index = air_order
            .iter()
            .position(|&id| id == stand)
            .expect("stand in Air order");
        if stand_before_master {
            assert!(
                stand_index < master_index,
                "Air Stand with ZOffset {z_offset} ({extra:?}) draws below its master"
            );
        } else {
            assert!(
                stand_index > master_index,
                "Air Stand with ZOffset {z_offset} or IsTrain ({extra:?}) draws above its master"
            );
        }
    }
}

#[test]
fn stand_building_update_placement_remove_releases_every_foundation_cell() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=FIRER\n\
             [BuildingTypes]\n0=BOXHOST\n\
             [FIRER]\nStrength=500\nArmor=none\nSpeed=6\n\
             [BOXHOST]\nStrength=500\nArmor=none\n\
             [StandTest]\nDuration=-1\nStand.Type=BOXHOST\n",
        ),
        &IniFile::from_str("[BOXHOST]\nFoundation=2x2\n"),
    )
    .expect("building stand rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4C);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let attached = sim.kratos_ae_attach_one(
        master,
        "StandTest",
        crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
        &rules,
    );
    assert!(matches!(
        attached,
        crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
            | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
    ));
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    let stand = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "BOXHOST")
        .map(|(id, _)| id)
        .expect("building stand spawned");
    assert_eq!(
        sim.entities().get(stand).unwrap().category(),
        crate::map::entities::EntityCategory::Structure
    );
    let cells = crate::sim::occupancy::entity_occupancy_cells(sim.entities().get(stand).unwrap());
    assert!(
        cells.len() >= 4,
        "BOXHOST's 2x2 foundation covers multiple cells: {cells:?}"
    );
    for &(rx, ry) in &cells {
        assert!(
            !sim.substrate.occupancy.contains_entity(rx, ry, stand),
            "the building Stand is not in cell occupancy at ({rx}, {ry})"
        );
    }
}

#[test]
fn stand_master_going_down_clears_targets_and_sleeps_the_stand() {
    use crate::rules::mission_data::MissionType;
    use crate::sim::combat::TargetKind;
    let rules = stand_experience_rules("", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4A);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let victim = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    if let Some((entity, attack_target)) = sim.substrate.entities.get_mut_with_attack_target(master)
    {
        let note = entity.note_names();
        attack_target.set(Some(TargetKind::Entity(victim)), note);
    }
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.substrate
            .entities
            .hot_of(stand)
            .and_then(|hot| hot.attack_target().target()),
        Some(TargetKind::Entity(victim)),
        "the Stand shares the master's target before the master goes down"
    );
    *sim.entities_mut_for_test()
        .get_mut(master)
        .unwrap()
        .sinking_mut() = crate::sim::world::SinkingState::active_for_test();
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.substrate
            .entities
            .hot_of(stand)
            .and_then(|hot| hot.attack_target().target()),
        None,
        "a sinking master clears its Stand's target"
    );
    let mission = sim.substrate.entities.hot_of(stand).unwrap().mission();
    assert!(
        mission.current().known() == Some(MissionType::Sleep)
            || mission.queued().known() == Some(MissionType::Sleep),
        "the Stand is sent to Sleep while its master goes down"
    );
}

#[test]
fn a_key_press_orders_unselected_stands_of_the_same_house_and_theirs() {
    use crate::sim::kratos_attach_effect::KratosAeAttachContext;
    let rules = stand_experience_rules("Stand.VirtualUnit=no\n", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_44);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let stand_of = |sim: &Simulation, master: u64| {
        let master = sim.entities().get(master).unwrap();
        master.kratos_attach_effects().instances[0]
            .stand_id
            .expect("stand spawned")
    };
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    spawn_test_stand(&mut sim, &rules, stand);
    let inner = stand_of(&sim, stand);
    let ordered = |sim: &Simulation, unit: u64, selected: &[u64]| {
        sim.stands_ordered_with(unit, selected, &rules)
    };
    assert_eq!(ordered(&sim, master, &[master]), [stand, inner]);
    assert_eq!(ordered(&sim, master, &[master, inner]), [stand]);
    // A selected Stand gets the key's own order, which takes its Stands along.
    assert!(ordered(&sim, master, &[master, stand]).is_empty());
    assert_eq!(ordered(&sim, stand, &[master, stand]), [inner]);
    *sim.entities_mut_for_test()
        .get_mut(inner)
        .unwrap()
        .sinking_mut() = crate::sim::world::SinkingState::active_for_test();
    assert_eq!(ordered(&sim, master, &[master]), [stand], "one is sinking");

    // The other house's effect gave this unit a Stand of theirs.
    let host = sim
        .spawn_object("TARGET", "Americans", 10, 10, 0, &rules)
        .expect("host");
    let russians = sim.interner.get("Russians");
    sim.kratos_ae_attach_one(
        host,
        "StandTest",
        KratosAeAttachContext {
            source_house: russians,
            ..Default::default()
        },
        &rules,
    );
    sim.update_kratos_attach_effects(host, &rules, &mut FrameEffects::empty());
    let theirs = stand_of(&sim, host);
    assert_eq!(sim.entities().owner_of(theirs), russians);
    assert!(ordered(&sim, host, &[host]).is_empty());
}

#[test]
fn a_stand_that_cannot_be_selected_still_guards_and_stops_when_ordered() {
    use crate::sim::combat::TargetKind;
    use crate::sim::command::Command;
    let rules = stand_experience_rules("", "");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_45);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    assert!(!sim.can_select_object(stand, &rules));
    let own_cell = {
        let stand = sim.entities().get(stand).unwrap();
        TargetKind::Cell(stand.position.rx(), stand.position.ry())
    };
    let moving = |sim: &Simulation| {
        let stand = sim.entities().get(stand).unwrap();
        stand.navigation.nav_com().is_some()
    };
    assert!(sim.apply_command(
        "Americans",
        &Command::Guard {
            entity_id: stand,
            target: Some(own_cell),
        },
        Some(&rules),
    ));
    assert_eq!(
        sim.entities().get(stand).unwrap().archive_target(),
        Some(own_cell)
    );
    assert!(moving(&sim));
    assert!(sim.apply_command(
        "Americans",
        &Command::Stop { entity_id: stand },
        Some(&rules),
    ));
    assert!(!moving(&sim));
}

/// Every player's game carries out an order, but only the one who gave it has
/// anything selected, so the outcome may not depend on the selection.
#[test]
fn stop_and_guard_do_the_same_whatever_this_player_has_selected() {
    use crate::sim::combat::TargetKind;
    use crate::sim::command::Command;
    let rules = stand_experience_rules("Stand.VirtualUnit=no\n", "");
    let outcome = |guard: bool, stand_selected: bool| {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_46);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let master = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("master");
        let stand = spawn_test_stand(&mut sim, &rules, master);
        // Stop has something to end on both.
        for entity_id in [master, stand] {
            assert!(sim.apply_command(
                "Americans",
                &Command::Guard {
                    entity_id,
                    target: Some(TargetKind::Cell(25, 25)),
                },
                Some(&rules),
            ));
        }
        if stand_selected {
            assert!(try_select_stand(&mut sim, &rules, stand));
        }
        let before = sim.state_hash();
        let order = if guard {
            Command::Guard {
                entity_id: master,
                target: Some(TargetKind::Cell(30, 30)),
            }
        } else {
            Command::Stop { entity_id: master }
        };
        assert!(sim.apply_command("Americans", &order, Some(&rules)));
        (before, sim.state_hash())
    };
    for guard in [true, false] {
        assert_eq!(
            outcome(guard, false),
            outcome(guard, true),
            "guard: {guard}"
        );
    }
}

#[test]
fn stand_explodes_with_rocket_when_its_rocket_master_detonates() {
    let rules = stand_experience_rules(
        "Stand.Explodes=no\nStand.ExplodesWithRocket=yes\nStand.ExplodesWithMaster=no\n",
        "MissileSpawn=yes\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4B);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("TARGET", "Americans", 20, 20, 0, &rules)
        .expect("rocket master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    sim.kratos_on_rocket_explosion(master, &rules);
    assert!(
        crate::sim::kratos_attach_effect::kratos_entity_alive(sim.entities(), stand),
        "the explosion is queued as damage instead of removing the Stand at once"
    );
    assert!(
        sim.entities()
            .get(stand)
            .unwrap()
            .kratos_attach_effects()
            .stand_link
            .is_some(),
        "ExplodesWithRocket keeps the Stand linked until the queued hit kills it"
    );
    sim.apply_call_follow_ups_for_test(&rules);
    assert!(
        !crate::sim::kratos_attach_effect::kratos_entity_alive(sim.entities(), stand),
        "the Stand dies from the queued explosion"
    );
    assert!(
        sim.entities()
            .get(master)
            .unwrap()
            .kratos_attach_effects()
            .instances
            .iter()
            .all(|instance| instance.stand_id.is_none()),
        "the effect forgets the Stand before the rocket's own UnInit"
    );
}

#[test]
fn stand_rocket_explosion_without_explode_keys_removes_peacefully() {
    // ExplodesWithRocket=no and Explodes=no: the Stand disappears without exploding.
    let rules = stand_experience_rules(
        "Stand.Explodes=no\nStand.ExplodesWithRocket=no\n",
        "MissileSpawn=yes\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4C);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("TARGET", "Americans", 20, 20, 0, &rules)
        .expect("rocket master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    sim.kratos_on_rocket_explosion(master, &rules);
    assert!(
        sim.entities()
            .get(stand)
            .unwrap()
            .kratos_attach_effects()
            .stand_link
            .is_none(),
        "without Explodes/ExplodesWithRocket the Stand is removed peacefully, not exploded"
    );
    sim.apply_call_follow_ups_for_test(&rules);
    assert!(
        !crate::sim::kratos_attach_effect::kratos_entity_alive(sim.entities(), stand),
        "the rocket explosion still removes the Stand"
    );
    assert!(
        sim.entities()
            .get(master)
            .unwrap()
            .kratos_attach_effects()
            .instances
            .iter()
            .all(|instance| instance.stand_id.is_none()),
        "the effect forgets the Stand"
    );

    // ExplodesWithMaster=yes: the Stand disappears peacefully even with ExplodesWithRocket.
    let rules = stand_experience_rules(
        "Stand.Explodes=no\nStand.ExplodesWithRocket=yes\nStand.ExplodesWithMaster=yes\n",
        "MissileSpawn=yes\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4D);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("TARGET", "Americans", 20, 20, 0, &rules)
        .expect("rocket master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    sim.kratos_on_rocket_explosion(master, &rules);
    assert!(
        crate::sim::kratos_attach_effect::kratos_entity_alive(sim.entities(), stand),
        "ExplodesWithMaster removes the Stand peacefully; it stays linked only until the Teardown"
    );
    assert!(
        sim.entities()
            .get(stand)
            .unwrap()
            .kratos_attach_effects()
            .stand_link
            .is_none(),
        "ExplodesWithMaster clears the link before the Teardown, unlike an exploding removal"
    );
    sim.apply_call_follow_ups_for_test(&rules);
    assert!(!crate::sim::kratos_attach_effect::kratos_entity_alive(
        sim.entities(),
        stand
    ));
}

#[test]
fn stand_same_moving_advances_counter_snaps_facing_and_clears_on_stop() {
    let rules = stand_motion_rules(
        "Stand.SameMoving=yes\nStand.Offset=0,0,0\n",
        "",
        "Locomotor=Drive\nWalkRate=3\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4E);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let stand = spawn_test_stand(&mut sim, &rules, master);
    let frame = sim.session.binary_frame();
    let east = 0x2000;
    if let Some((_, body)) = sim.substrate.entities.get_mut_with_body_facing(master) {
        body.snap(east, frame);
    }
    if let Some((_, body)) = sim.substrate.entities.get_mut_with_body_facing(stand) {
        body.snap(0, frame);
    }
    let move_id =
        crate::sim::mission::MissionId::from_known(crate::rules::mission_data::MissionType::Move);
    let guard_id =
        crate::sim::mission::MissionId::from_known(crate::rules::mission_data::MissionType::Guard);
    sim.substrate
        .entities
        .mission_mut_for_test(master)
        .unwrap()
        .set_current_for_test(move_id, 0);
    let shift_master = |sim: &mut crate::sim::world::Simulation, master: u64| {
        let host = crate::sim::movement::ground_pose::position_world_coord(
            &sim.entities().get(master).unwrap().position,
        );
        if let Some(entity) = sim.entities_mut_for_test().get_mut(master) {
            entity
                .position
                .put_location(crate::sim::sim_geo::DriveCoord {
                    x: host.x + 256,
                    y: host.y,
                    z: host.z,
                });
        }
    };
    shift_master(&mut sim, master);
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.entities().body_facing(stand).unwrap().current(frame),
        east,
        "SameMoving snaps a non-train stand's body facing to the master's current facing"
    );
    assert_eq!(
        sim.entities().body_frame_counter(stand).unwrap().get(),
        1,
        "the first moving sync advances WalkedFramesSoFar once"
    );
    assert!(
        sim.entities()
            .get(stand)
            .unwrap()
            .kratos_attach_effects()
            .stand_link
            .as_ref()
            .unwrap()
            .stand_is_moving
    );
    // Staying on the same anchor while the master still has Move does not advance.
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.entities().body_frame_counter(stand).unwrap().get(),
        1,
        "a stationary anchor does not keep advancing the Stand's body frames"
    );
    // WalkRate=3: the timer expires on the third moving frame.
    shift_master(&mut sim, master);
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    assert_eq!(sim.entities().body_frame_counter(stand).unwrap().get(), 1);
    shift_master(&mut sim, master);
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.entities().body_frame_counter(stand).unwrap().get(),
        2,
        "the body counter advances again after WalkRate frames"
    );
    // The master stops: StandIsMoving and the location latch clear.
    sim.substrate
        .entities
        .mission_mut_for_test(master)
        .unwrap()
        .set_current_for_test(guard_id, 0);
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    assert!(
        !sim.entities()
            .get(stand)
            .unwrap()
            .kratos_attach_effects()
            .stand_link
            .as_ref()
            .unwrap()
            .stand_is_moving,
        "stopping the master clears StandIsMoving"
    );
    let counter_after_stop = sim.entities().body_frame_counter(stand).unwrap().get();
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    assert_eq!(
        sim.entities().body_frame_counter(stand).unwrap().get(),
        counter_after_stop,
        "a stopped master no longer advances the Stand's body frames"
    );
}

#[test]
fn stand_same_moving_writes_walk_and_mech_animation_bytes() {
    for (locomotor, is_walk) in [("Walk", true), ("Mech", false)] {
        let rules = stand_motion_rules(
            "Stand.SameMoving=yes\nStand.Offset=0,0,0\n",
            "",
            &format!("Locomotor={locomotor}\nWalkRate=100\n"),
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_4F);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let master = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("master");
        let stand = spawn_test_stand(&mut sim, &rules, master);
        sim.substrate
            .entities
            .mission_mut_for_test(master)
            .unwrap()
            .set_current_for_test(
                crate::sim::mission::MissionId::from_known(
                    crate::rules::mission_data::MissionType::Move,
                ),
                0,
            );
        let host = crate::sim::movement::ground_pose::position_world_coord(
            &sim.entities().get(master).unwrap().position,
        );
        if let Some(entity) = sim.entities_mut_for_test().get_mut(master) {
            entity
                .position
                .put_location(crate::sim::sim_geo::DriveCoord {
                    x: host.x + 256,
                    y: host.y,
                    z: host.z,
                });
        }
        sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
        let loco = sim
            .entities()
            .get(stand)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap();
        if is_walk {
            assert_eq!(
                loco.active_kind(),
                crate::rules::locomotor_type::LocomotorKind::Walk
            );
            assert_eq!(
                loco.walk_animation_moving(),
                Some(true),
                "SameMoving sets Walk's Is_Really_Moving_Now"
            );
        } else {
            assert_eq!(
                loco.active_kind(),
                crate::rules::locomotor_type::LocomotorKind::Mech
            );
            assert_eq!(
                loco.walk_is_moving(),
                Some(true),
                "SameMoving sets Mech's IsMoving"
            );
        }
        sim.substrate
            .entities
            .mission_mut_for_test(master)
            .unwrap()
            .set_current_for_test(
                crate::sim::mission::MissionId::from_known(
                    crate::rules::mission_data::MissionType::Guard,
                ),
                0,
            );
        sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
        let loco = sim
            .entities()
            .get(stand)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap();
        if is_walk {
            assert_eq!(loco.walk_animation_moving(), Some(false));
        } else {
            assert_eq!(loco.walk_is_moving(), Some(false));
        }
    }
}

#[test]
fn stand_train_cabins_follow_spaced_location_marks() {
    let rules = stand_train_rules(
        "StandTrainCabinLength=256\n",
        "[StandTest]\nDuration=-1\nStand.Type=GIFT\nStand.IsTrain=yes\nStand.Offset=0,0,0\n\
         Stand.LockDirection=yes\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_50);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    let frame = sim.session.binary_frame();
    let east = 0x2000;
    if let Some((_, body)) = sim.substrate.entities.get_mut_with_body_facing(master) {
        body.snap(east, frame);
    }
    let stand = spawn_test_stand(&mut sim, &rules, master);
    let origin = train_stand_world(&sim, master);

    let mut positions = vec![origin];
    for step in 1..=3 {
        let next = [origin[0] + step * 256, origin[1], origin[2]];
        set_train_master_world(&mut sim, master, next);
        sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
        positions.push(next);
        let stand_pos = train_stand_world(&sim, stand);
        match step {
            1 => assert_eq!(
                stand_pos, positions[1],
                "the first mark holds the train Stand at the current position"
            ),
            2 => assert_eq!(
                stand_pos, positions[1],
                "after one cabin length the train Stand holds the previous mark"
            ),
            3 => assert_eq!(
                stand_pos, positions[2],
                "capacity trimming keeps the newest marks and advances the cabin one mark"
            ),
            _ => unreachable!(),
        }
    }
    assert_eq!(
        sim.entities().body_facing(stand).unwrap().current(frame),
        east,
        "a train Stand takes its facing from the recorded location mark"
    );
}

#[test]
fn stand_train_cabins_share_marks_and_cabin_head_inserts_at_front() {
    let rules = stand_train_rules(
        "StandTrainCabinLength=256\n",
        "[StandB]\nDuration=-1\nStand.Type=GIFT2\nStand.IsTrain=yes\nStand.CabinHead=yes\n\
         Stand.Offset=0,0,0\nStand.LockDirection=yes\n\
         [StandA]\nDuration=-1\nStand.Type=GIFT\nStand.IsTrain=yes\n\
         Stand.Offset=0,0,0\nStand.LockDirection=yes\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_51);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    for name in ["StandB", "StandA"] {
        assert!(matches!(
            sim.kratos_ae_attach_one(
                master,
                name,
                crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
                &rules
            ),
            crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
                | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
        ));
    }
    let order: Vec<usize> = sim
        .entities()
        .get(master)
        .unwrap()
        .kratos_attach_effects()
        .instances
        .iter()
        .map(|instance| instance.type_index)
        .collect();
    assert_eq!(
        order,
        vec![
            rules
                .kratos_attach_effect_types()
                .index_of("StandA")
                .unwrap(),
            rules
                .kratos_attach_effect_types()
                .index_of("StandB")
                .unwrap(),
        ],
        "default train insertion puts StandA in front of the existing CabinHead StandB"
    );
    sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
    let stand_a = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT")
        .map(|(id, _)| id)
        .expect("StandA stand");
    let stand_b = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GIFT2")
        .map(|(id, _)| id)
        .expect("StandB stand");
    let origin = train_stand_world(&sim, master);
    let mut positions = vec![origin];
    for step in 1..=3 {
        let next = [origin[0] + step * 256, origin[1], origin[2]];
        set_train_master_world(&mut sim, master, next);
        sim.update_kratos_attach_effects(master, &rules, &mut FrameEffects::empty());
        positions.push(next);
    }
    assert_eq!(
        train_stand_world(&sim, stand_a),
        positions[2],
        "the earlier child takes the first cabin-length mark"
    );
    assert_eq!(
        train_stand_world(&sim, stand_b),
        positions[1],
        "the next child continues from the previous mark index"
    );
}

#[test]
fn stand_train_cabin_groups_order_children_like_kratos() {
    let rules = stand_train_rules(
        "",
        "[G1]\nDuration=-1\nStand.Type=GIFT\nStand.IsTrain=yes\nStand.CabinGroup=5\n\
         Stand.Offset=0,0,0\n\
         [G2]\nDuration=-1\nStand.Type=GIFT\nStand.IsTrain=yes\nStand.CabinGroup=5\n\
         Stand.Offset=0,0,0\n\
         [G3]\nDuration=-1\nStand.Type=GIFT\nStand.IsTrain=yes\nStand.CabinGroup=5\n\
         Stand.CabinHead=yes\nStand.Offset=0,0,0\n\
         [G4]\nDuration=-1\nStand.Type=GIFT\nStand.IsTrain=yes\nStand.Offset=0,0,0\n\
         [G5]\nDuration=-1\nStand.Type=GIFT\nStand.IsTrain=yes\nStand.CabinHead=yes\n\
         Stand.Offset=0,0,0\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_52);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let master = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("master");
    for name in ["G1", "G2", "G3", "G4", "G5"] {
        assert!(matches!(
            sim.kratos_ae_attach_one(
                master,
                name,
                crate::sim::kratos_attach_effect::KratosAeAttachContext::default(),
                &rules
            ),
            crate::sim::kratos_attach_effect::KratosAeAttachResult::Attached
                | crate::sim::kratos_attach_effect::KratosAeAttachResult::Merged
        ));
    }
    let index = |name: &str| rules.kratos_attach_effect_types().index_of(name).unwrap();
    let order: Vec<usize> = sim
        .entities()
        .get(master)
        .unwrap()
        .kratos_attach_effects()
        .instances
        .iter()
        .map(|instance| instance.type_index)
        .collect();
    assert_eq!(
        order,
        vec![
            index("G4"),
            index("G2"),
            index("G3"),
            index("G1"),
            index("G5")
        ],
        "group insertions mirror FindInsertIndex for CabinGroup and CabinHead"
    );
}

#[test]
fn kratos_percent_values_parse_like_parser_double() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         AttachFire.OnlyFireWhenHP=0%,50%\nAttachFire.OnlyFireWhenTargetHP=25%,75%\n\
         [Warheads]\n0=WH\n\
         [WH]\nAttachEffectTypes=Buff\nAttachEffectChances=50%,100%\n\
         GetEffectTypes=Buff\nGetEffectChances=25%\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
         [Buff]\nDuration=-1\n",
    ))
    .expect("rules");
    let warhead = rules.warhead("WH").expect("warhead");
    assert_eq!(
        warhead.kratos_attach_effect.assign.attach_chances,
        vec![0.5, 1.0]
    );
    assert_eq!(warhead.kratos_attach_effect.assign.get_chances, vec![0.25]);
    let weapon = rules.weapon("GUN").expect("GUN");
    assert!(weapon.kratos_attach_effect.attach_fire.check_shooter_hp);
    assert_eq!(
        weapon.kratos_attach_effect.attach_fire.only_fire_when_hp,
        [0.0, 0.5]
    );
    assert!(weapon.kratos_attach_effect.attach_fire.check_target_hp);
    assert_eq!(
        weapon
            .kratos_attach_effect
            .attach_fire
            .only_fire_when_target_hp,
        [0.25, 0.75]
    );
}

#[test]
fn warhead_attach_respects_can_damage_me_verses_and_zero_damage() {
    let malformed_verses = "Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n";
    let (mut sim, rules, firer, target) = scene(
        &format!("AttachEffectTypes=Mark\n{malformed_verses}"),
        "[Mark]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n",
    );
    detonate_with_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(ae_count(&sim, target), 0, "zero Verses blocks warhead AE");

    let full_verses = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let (mut sim, rules, firer, target) = scene(
        &format!("AttachEffectTypes=Mark\n{full_verses}"),
        "[Mark]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n",
    );
    detonate_with_damage(&mut sim, &rules, firer, target, 0);
    assert_eq!(
        ae_count(&sim, target),
        0,
        "zero damage needs AllowZeroDamage"
    );

    let (mut sim, rules, firer, target) = scene(
        &format!("AttachEffectTypes=Mark\nAllowZeroDamage=yes\n{full_verses}"),
        "[Mark]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n",
    );
    detonate_with_damage(&mut sim, &rules, firer, target, 0);
    assert_eq!(
        ae_count(&sim, target),
        1,
        "AllowZeroDamage admits zero damage"
    );
}

#[test]
fn warhead_attach_effects_require_damage_uses_real_damage_at_distance() {
    let rules = rules_with(
        "AttachEffectTypes=Mark\nCellSpread=10\nPercentAtMax=1%\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         EffectsRequireDamage=yes\n",
        "[Mark]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n",
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_20);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .expect("target");
    let position = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    // 8 cells from the impact inside a 10-cell spread: the 1-damage hit
    // falls off to 0 while the MaxDamage Verses preview stays non-zero.
    let impact = ProjectileCoord::new(position.x + 8 * 256, position.y, position.z);
    let warhead_type = rules.warhead("WH").expect("warhead");
    let warhead_id = sim.intern("WH");
    let owner = sim.entities().get(firer).unwrap().owner();
    crate::sim::combat::world_receiver::apply_area_damage(
        &mut sim,
        &rules,
        None,
        impact,
        1,
        warhead_type,
        false,
        (firer, Some(owner), warhead_id),
        &mut FrameEffects::empty(),
    );
    assert_eq!(
        ae_count(&sim, target),
        0,
        "real falloff damage of zero blocks AE"
    );
}

#[test]
fn warhead_attach_respects_affect_stand() {
    for (affect_stand, expected) in [("", 0usize), ("AffectStand=yes\n", 1usize)] {
        let (mut sim, rules, firer, _target) = scene(
            &format!(
                "AttachEffectTypes=Mark\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{affect_stand}"
            ),
            "[Mark]\nDuration=-1\nStatus.ArmorMultiplier=0.5\n\
             [StandTest]\nDuration=-1\nStand.Type=GIFT\n",
        );
        let stand = spawn_test_stand(&mut sim, &rules, firer);
        detonate(&mut sim, &rules, firer, stand);
        assert_eq!(
            ae_count(&sim, stand),
            expected,
            "AffectStand={affect_stand:?} controls whether stands receive warhead AE"
        );
    }
}

#[test]
fn ae_types_named_by_module_lists_are_discovered() {
    let rules = rules_with(
        "AttachEffectTypes=Root\n",
        "[Root]\nDuration=-1\nStack.AttachEffects=PlainStack\nBroadcast.Types=PlainBroadcast\n\
         [PlainStack]\nDuration=10\nAnimation=BOOM\n\
         [PlainBroadcast]\nDuration=10\nAnimation=BOOM\n",
    );
    assert!(
        rules
            .kratos_attach_effect_types()
            .index_of("PlainStack")
            .is_some(),
        "Stack.AttachEffects names an AE type using only shared keys"
    );
    assert!(
        rules
            .kratos_attach_effect_types()
            .index_of("PlainBroadcast")
            .is_some(),
        "Broadcast.Types names an AE type using only shared keys"
    );
}
