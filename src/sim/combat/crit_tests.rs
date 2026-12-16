//! Phobos warhead critical hits through the production detonation path.

use super::world_receiver::{ReceiverRun, apply_area_damage_in_run, commit_projectiles};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::movement::ground_pose::object_get_coords;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

/// Two rival houses on the flat arena; `sections` appends further type bodies
/// (`[CRITWH]`, ...) and `warheads` the extra `[Warheads]` registry rows.
fn scene(
    warheads: &str,
    wh_ini: &str,
    target_ini: &str,
    sections: &str,
    target_house: &str,
) -> (Simulation, RuleSet, u64, u64) {
    scene_with_firer(warheads, wh_ini, target_ini, sections, "", target_house)
}

fn scene_with_firer(
    warheads: &str,
    wh_ini: &str,
    target_ini: &str,
    sections: &str,
    firer_ini: &str,
    target_house: &str,
) -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=0\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n{warheads}\
         [WH]\n{wh_ini}\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n{firer_ini}\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n{target_ini}\n\
         {sections}"
    )))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", target_house, 22, 20, 0, &rules)
        .expect("target");
    (sim, rules, firer, target)
}

fn health(sim: &Simulation, id: u64) -> i32 {
    sim.entities().health(id).expect("entity").current()
}

fn detonation(
    sim: &mut Simulation,
    warhead: &str,
    source: u64,
    target: u64,
    damage: i32,
) -> ProjectileDetonation {
    let coords = {
        let (target, status) = sim.entities().get_with_status(target).expect("target");
        object_get_coords(
            target,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    ProjectileDetonation {
        projectile_id: target,
        source_id: source,
        target: ProjectileTarget::Entity(target),
        impact: ProjectileCoord::new(coords.x, coords.y, coords.z),
        payload: ProjectilePayload::new(damage, sim.interner.intern(warhead), None, false),
        reason: ProjectileDetonationReason::ReachedTarget,
    }
}

fn shoot(
    sim: &mut Simulation,
    rules: &RuleSet,
    warhead: &str,
    source: u64,
    target: u64,
    damage: i32,
) -> super::LogicProjectileCommit {
    let detonation = detonation(sim, warhead, source, target, damage);
    let mut run = ReceiverRun::default();
    let commit = commit_projectiles(sim, &mut run, &[detonation], rules, None);
    run.finish();
    commit
}

/// A zero-spread direct `DamageAreaWithTarget` whose collected cell omits
/// the intended target still damages it; the switch must not drop the native
/// insertion before the crit/AE pass.
#[test]
fn phobos_zero_spread_direct_area_keeps_the_intended_target() {
    let (mut sim, rules, firer, target) = scene("", "Crit.Chance=0\n", "", "", "Russians");
    let impact = {
        let (firer, status) = sim.entities().get_with_status(firer).expect("firer");
        object_get_coords(firer, status.on_bridge(), sim.map.resolved_terrain.as_ref())
    };
    let warhead = rules.warhead("WH").expect("warhead");
    let source_house = sim.entities().get(firer).map(|entity| entity.owner());
    let warhead_ref = sim.interner.intern("WH");
    let mut run = ReceiverRun::default();
    let mut pings = Vec::new();
    apply_area_damage_in_run(
        &mut sim,
        &mut run,
        &rules,
        None,
        ProjectileCoord::new(impact.x, impact.y, impact.z),
        50,
        warhead,
        true,
        (firer, source_house, warhead_ref),
        Some(target),
        &mut pings,
    );
    run.finish();
    assert_eq!(
        health(&sim, target),
        450,
        "the intended target keeps the main damage outside its collected cell"
    );
}

/// One `WarheadTypeExt::Detonate` per-target pass of `WH` at `target`'s cell,
/// with `intended` as the bullet target and no collected receivers.
fn detonate_once(
    sim: &mut Simulation,
    rules: &RuleSet,
    firer: u64,
    target: u64,
    intended: Option<u64>,
) {
    let warhead = rules.warhead("WH").expect("warhead");
    let warhead_ref = sim.interner.intern("WH");
    let source_house = sim.entities().get(firer).map(|entity| entity.owner());
    let impact = detonation(sim, "WH", firer, target, 0).impact;
    let mut run = ReceiverRun::default();
    let mut effects = super::effects::DeathEffects::default();
    super::crit::detonate(
        sim,
        &mut run,
        rules,
        None,
        warhead,
        warhead_ref,
        firer,
        source_house,
        impact,
        intended,
        Some(&[]),
        &mut effects,
    );
    run.finish();
}

/// `SelectDamageAnimation_CritAnim` (`0x48A5B3`) runs before the `AnimList`
/// empty test, so a warhead with only `Crit.AnimList` still shows it; the
/// `0x48A4F3` hook selects a negative packet by its magnitude.
#[test]
fn crit_anim_list_shows_without_an_anim_list() {
    let (mut sim, rules, _firer, _target) = scene(
        "",
        "Crit.Chance=1.0\nCrit.AnimList=LOW,HIGH\n",
        "",
        "",
        "Russians",
    );
    let warhead = rules.warhead("WH").expect("warhead");
    let coordinate = ProjectileCoord::new(22 * 256 + 128, 20 * 256 + 128, 0);
    let mut selected = |damage: i32| {
        super::detonation_anim::select(
            &mut sim.interner,
            &mut sim.scenario_rng,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &sim.lightning_storm,
            &rules,
            warhead,
            damage,
            0,
            coordinate,
            true,
        )
        .map(|id| sim.interner.resolve(id).to_owned())
    };
    assert_eq!(
        selected(30),
        Some("HIGH".to_owned()),
        "30 is the second band"
    );
    assert_eq!(
        selected(-10),
        Some("LOW".to_owned()),
        "-10 selects as 10, not as a huge unsigned value"
    );
}

/// `Crit.Warhead.FullDetonation=no`: `DamageAreaWithTarget` runs the crit
/// warhead's area damage without a bullet, so the target takes its damage and
/// no detonation animation is selected.
#[test]
fn crit_warhead_area_arm_damages_the_target() {
    let sections = "[CRITWH]\nCellSpread=1\n";
    let (mut sim, rules, firer, target) = scene(
        "1=CRITWH\n",
        "Crit.Chance=1.0\nCrit.ExtraDamage=30\nCrit.Warhead=CRITWH\n\
         Crit.Warhead.FullDetonation=no\n",
        "",
        sections,
        "Russians",
    );
    let (mut plain, plain_rules, plain_firer, plain_target) = scene(
        "1=CRITWH\n",
        "Crit.Warhead=CRITWH\nCrit.Warhead.FullDetonation=no\n",
        "",
        sections,
        "Russians",
    );
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    shoot(&mut plain, &plain_rules, "WH", plain_firer, plain_target, 0);
    assert_eq!(
        health(&plain, plain_target) - health(&sim, target),
        30,
        "the crit warhead's area damage reached the target"
    );
}

/// The `CRITIMMUNE` Phobos rank ability and a `Crit.AffectsTarget` that does
/// not list the target's class each stop the same always-crit warhead.
#[test]
fn crit_immune_ability_and_target_filter_stop_the_crit() {
    let crit_damage = |wh_ini: &str, target_ini: &str, veteran: bool| {
        let (mut sim, rules, firer, target) = scene("", wh_ini, target_ini, "", "Russians");
        let (mut plain, plain_rules, plain_firer, plain_target) =
            scene("", "", target_ini, "", "Russians");
        if veteran {
            for (world, id) in [(&mut sim, target), (&mut plain, plain_target)] {
                world
                    .substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .veterancy
                    .set_veteran();
            }
        }
        shoot(&mut sim, &rules, "WH", firer, target, 0);
        shoot(&mut plain, &plain_rules, "WH", plain_firer, plain_target, 0);
        health(&plain, plain_target) - health(&sim, target)
    };

    assert_eq!(
        crit_damage(
            "Crit.Chance=1.0\nCrit.ExtraDamage=50\n",
            "VeteranAbilities=CRITIMMUNE\n",
            true,
        ),
        0,
        "a veteran with CRITIMMUNE refuses the crit"
    );
    assert_eq!(
        crit_damage(
            "Crit.Chance=1.0\nCrit.ExtraDamage=50\nCrit.AffectsTarget=aircraft\n",
            "",
            false,
        ),
        0,
        "an aircraft-only filter skips a ground unit"
    );
    assert_eq!(
        crit_damage(
            "Crit.Chance=1.0\nCrit.ExtraDamage=50\n",
            "VeteranAbilities=CRITIMMUNE\n",
            false,
        ),
        50,
        "a rookie with the same list is not immune"
    );
}

/// `Crit.AffectsTarget` follows Phobos `IsStrange`: a 1x1 `UndeploysInto`
/// building passes the `units` bit, while an ordinary building passes only
/// the `buildings` bit.
#[test]
fn crit_affects_target_classifies_strange_buildings_as_units() {
    let probe = |filter: &str, building: &str| {
        let ini = format!(
            "[Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=FIRER\n\
             [BuildingTypes]\n0=PLAIN\n1=STRANGE\n\
             [WeaponTypes]\n0=GUN\n\
             [GUN]\nDamage=0\nRange=5\nROF=20\nWarhead=WH\n\
             [Warheads]\n0=WH\n\
             [WH]\nCrit.Chance=1.0\nCrit.ExtraDamage=50\n\
             Crit.AffectsTarget={filter}\n\
             [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
             [PLAIN]\nStrength=1000\nArmor=none\n\
             [STRANGE]\nStrength=1000\nArmor=none\nUndeploysInto=FIRER\n"
        );
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(&ini),
            &IniFile::from_str("[PLAIN]\nFoundation=1x1\n[STRANGE]\nFoundation=1x1\n"),
        )
        .expect("rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let firer = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("firer");
        let target = sim
            .spawn_object(building, "Russians", 22, 20, 0, &rules)
            .expect("building");
        let before = health(&sim, target);
        shoot(&mut sim, &rules, "WH", firer, target, 0);
        before - health(&sim, target)
    };

    assert_eq!(
        probe("units", "STRANGE"),
        50,
        "a strange building satisfies the units bit"
    );
    assert_eq!(
        probe("units", "PLAIN"),
        0,
        "an ordinary building does not satisfy the units bit"
    );
    assert_eq!(
        probe("buildings", "PLAIN"),
        50,
        "an ordinary building satisfies the buildings bit"
    );
    assert_eq!(
        probe("buildings", "STRANGE"),
        0,
        "a strange building does not satisfy the buildings bit"
    );
}

/// `Crit.ActiveChanceAnims` picks one entry with a `RandomRanged(0, len-1)`
/// draw after the crit and `ReturnWarhead` buffers.
#[test]
fn crit_active_chance_anims_draw_after_the_buffers() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Crit.Chance=1.0\nCrit.ExtraDamage=0\nCrit.ActiveChanceAnims=ONE,TWO\n",
        "",
        "",
        "Russians",
    );
    detonate_once(&mut sim, &rules, firer, target, None);
    let mut expected = {
        let (sim, _rules, _firer, _target) = scene("", "", "", "", "Russians");
        sim.scenario_rng.clone()
    };
    expected.random_double();
    expected.random_double();
    expected.next_range_i32_inclusive(0, 1);
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected.logical_state(),
        "two buffers, then one anim pick"
    );
}

/// `CRITCHANCE` + `VeteranCritChance` scale the warhead chance; the same
/// rules without the rank ability keep the base chance.
#[test]
fn crit_chance_rank_ability_scales_the_warhead_chance() {
    let scene_for = |firer_ini: &str, veteran: bool| {
        let (mut sim, rules, firer, target) = scene_with_firer(
            "",
            "Crit.Chance=0.05
Crit.ExtraDamage=50
",
            "",
            "",
            firer_ini,
            "Russians",
        );
        if veteran {
            sim.substrate
                .entities
                .get_mut(firer)
                .unwrap()
                .veterancy
                .set_veteran();
        }
        // The shot's dice must miss the base 0.05 chance.
        let mut probe = sim.scenario_rng.clone();
        assert!(probe.random_double() > 0.05);
        (sim, rules, firer, target)
    };
    let control_health = |firer_ini: &str, veteran: bool| {
        let (mut sim, rules, firer, target) = scene_for(firer_ini, veteran);
        shoot(&mut sim, &rules, "WH", firer, target, 0);
        health(&sim, target)
    };

    let control = control_health("", false);
    let (mut sim, rules, firer, target) = scene_for(
        "VeteranAbilities=CRITCHANCE
VeteranCritChance=20
",
        true,
    );
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    assert_eq!(
        control - health(&sim, target),
        50,
        "0.05 x 20 reaches a certain crit"
    );

    let (mut sim, rules, firer, target) = scene_for(
        "VeteranCritChance=20
",
        true,
    );
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    assert_eq!(
        control - health(&sim, target),
        0,
        "without the ability the chance stays at 0.05"
    );
}

/// `Crit.ExtraDamage.ApplyFirepowerMult` scales the extra damage by the
/// firer's current firepower multiplier (here its FIREPOWER rank stage).
#[test]
fn crit_extra_damage_can_apply_the_firepower_multiplier() {
    let (mut sim, rules, firer, target) = scene_with_firer(
        "",
        "Crit.Chance=1.0\nCrit.ExtraDamage=50\nCrit.ExtraDamage.ApplyFirepowerMult=yes\n",
        "",
        "[General]\nVeteranCombat=2\n",
        "VeteranAbilities=FIREPOWER\n",
        "Russians",
    );
    sim.substrate
        .entities
        .get_mut(firer)
        .unwrap()
        .veterancy
        .set_veteran();
    let (mut plain, plain_rules, plain_firer, plain_target) = scene("", "", "", "", "Russians");
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    shoot(&mut plain, &plain_rules, "WH", plain_firer, plain_target, 0);
    assert_eq!(
        health(&plain, plain_target) - health(&sim, target),
        100,
        "50 extra damage times the veteran FIREPOWER 2"
    );
}

/// `Crit.AnimOnAffectedTargets` keeps the ordinary damage animation even when
/// the crit applies its own animation at the target.
#[test]
fn crit_affected_target_anims_keep_the_ordinary_damage_animation() {
    let (mut sim, rules, _firer, _target) = scene(
        "",
        "Crit.Chance=1.0\nCrit.AnimList=CRITICAL\nAnimList=NORMAL\n\
         Crit.AnimOnAffectedTargets=yes\n",
        "",
        "",
        "Russians",
    );
    let warhead = rules.warhead("WH").expect("warhead");
    let coordinate = ProjectileCoord::new(22 * 256 + 128, 20 * 256 + 128, 0);
    assert_eq!(
        super::detonation_anim::select(
            &mut sim.interner,
            &mut sim.scenario_rng,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &sim.lightning_storm,
            &rules,
            warhead,
            10,
            0,
            coordinate,
            true
        )
        .map(|id| sim.interner.resolve(id).to_owned()),
        Some("NORMAL".to_owned()),
        "the crit list belongs to the affected targets"
    );
}

/// `Crit.Warhead` is read with `Read<true>`: a warhead only the key names is
/// still allocated and detonates.
#[test]
fn crit_warhead_allocates_an_unlisted_type() {
    let sections = "[CRITWH]\nCellSpread=1\n";
    let (mut sim, rules, firer, target) = scene(
        "",
        "Crit.Chance=1.0\nCrit.ExtraDamage=30\nCrit.Warhead=CRITWH\n",
        "",
        sections,
        "Russians",
    );
    assert!(
        rules.warhead("CRITWH").is_some(),
        "the key allocates the type"
    );
    let (mut plain, plain_rules, plain_firer, plain_target) = scene("", "", "", "", "Russians");
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    shoot(&mut plain, &plain_rules, "WH", plain_firer, plain_target, 0);
    assert_eq!(
        health(&plain, plain_target) - health(&sim, target),
        30,
        "the allocated crit warhead detonated"
    );
}

#[test]
fn special_impacts_attach_once_without_applying_ordinary_damage() {
    for special in ["IvanBomb", "Temporal", "MindControl"] {
        for (spread, immediate) in [(0, true), (2, true), (2, false)] {
            let (mut sim, rules, firer, target) = scene_with_firer(
                "",
                &format!(
                    "{special}=yes\nCellSpread={spread}\nAttachEffect.AttachTypes=MARK\n\
                     ApplyPerTargetEffectsOnDetonate={}\n",
                    if immediate { "yes" } else { "no" },
                ),
                "",
                "[AttachEffectTypes]\n0=MARK\n[MARK]\nDuration=30\nCumulative=yes\nFirepowerMultiplier=2\n",
                "Immune=yes\n",
                "Russians",
            );
            assert_eq!(
                rules.warhead("WH").unwrap().cell_spread_f64,
                f64::from(spread)
            );
            let neighbor = sim
                .spawn_object("TARGET", "Russians", 23, 20, 0, &rules)
                .unwrap();
            let distant = sim
                .spawn_object("TARGET", "Russians", 25, 20, 0, &rules)
                .unwrap();
            let mut rng = sim.scenario_rng.clone();
            if immediate {
                rng.random_double();
                rng.random_double();
            }
            shoot(&mut sim, &rules, "WH", firer, target, 40);
            for (id, affected) in [
                (target, immediate),
                (neighbor, immediate && spread > 0),
                (distant, false),
            ] {
                let entity = sim.entities().get(id).unwrap();
                assert_eq!(
                    entity.phobos_attach_effects().instances().len(),
                    usize::from(affected),
                    "{special} spread {spread} immediate {immediate} target {id}"
                );
                assert_eq!(
                    entity.phobos_stat_multipliers().firepower,
                    if affected { 2.0 } else { 1.0 },
                    "{special} modifies firepower only on affected targets"
                );
                assert_eq!(health(&sim, id), 500, "{special} defers ordinary damage");
            }
            assert_eq!(
                sim.scenario_rng.logical_state(),
                rng.logical_state(),
                "{special} draws the buffers once"
            );
        }
    }
}

#[test]
fn an_ordinary_impact_applies_a_cumulative_effect_once_in_either_mode() {
    for timing in ["", "ApplyPerTargetEffectsOnDetonate=no\n"] {
        let (mut sim, rules, firer, target) = scene(
            "",
            &format!("{timing}CellSpread=1\nAttachEffect.AttachTypes=MARK\n"),
            "",
            "[AttachEffectTypes]\n0=MARK\n[MARK]\nDuration=30\nCumulative=yes\nFirepowerMultiplier=2\n",
            "Russians",
        );
        shoot(&mut sim, &rules, "WH", firer, target, 40);
        let unit = sim.entities().get(target).unwrap();
        assert_eq!(unit.phobos_attach_effects().instances().len(), 1);
        assert_eq!(unit.phobos_stat_multipliers().firepower, 2.0);
        assert_eq!(health(&sim, target), 460);
    }
}

#[test]
fn an_immediate_critical_hit_cannot_trade_a_live_captive_for_a_dead_unit() {
    check_lethal_capture("TARGET");
}

#[test]
fn an_immediate_critical_hit_cannot_capture_an_exploding_building() {
    check_lethal_capture("BARREL");
}

fn check_lethal_capture(second_type: &str) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [BuildingTypes]\n0=BARREL\n\
         [BARREL]\nStrength=500\nArmor=none\nExplodes=yes\nImmuneToPsionics=no\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=GRAB\n\
         [Warheads]\n0=GRAB\n1=LETHAL\n\
         [GRAB]\nMindControl=yes\nCellSpread=0\nCrit.Chance=1\nCrit.ExtraDamage=30\n\
         [LETHAL]\nMindControl=yes\nCellSpread=0\nCrit.Chance=1\nCrit.ExtraDamage=700\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 3529);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .unwrap();
    let first = sim
        .spawn_object("TARGET", "Russians", 22, 20, 0, &rules)
        .unwrap();
    let second = sim
        .spawn_object(second_type, "Russians", 23, 20, 0, &rules)
        .unwrap();
    let captives = |sim: &Simulation| {
        sim.entities()
            .get(firer)
            .unwrap()
            .capture_manager()
            .unwrap()
            .victims()
            .collect::<Vec<_>>()
    };
    for (name, id) in [("GRAB", first), ("LETHAL", second)] {
        let mut shot = detonation(&mut sim, name, firer, id, 1);
        shot.reason = if id == first {
            ProjectileDetonationReason::AttachEffectShot
        } else {
            ProjectileDetonationReason::CritWarhead
        };
        let mut run = ReceiverRun::default();
        commit_projectiles(&mut sim, &mut run, &[shot], &rules, None);
        run.finish();
        if id == first {
            assert_eq!(sim.entities().health(id).unwrap().current(), 470);
        } else if second_type == "BARREL" {
            assert!(sim.entities().status(id).unwrap().is_object_alive());
            assert_eq!(sim.entities().health(id).unwrap().current(), 0);
        } else {
            assert!(
                !sim.entities()
                    .status(id)
                    .is_some_and(|s| s.is_object_alive())
            );
        }
        assert_eq!(
            captives(&sim),
            [first],
            "{name} must preserve the live captive"
        );
    }
}

#[test]
fn special_impacts_check_the_rank_of_each_neighbor() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "IvanBomb=yes\nCellSpread=2\nAffectsVeterancy=rookie\nAttachEffect.AttachTypes=MARK\n",
        "",
        "[AttachEffectTypes]\n0=MARK\n[MARK]\nDuration=30\nFirepowerMultiplier=2\n",
        "Russians",
    );
    let veteran = sim
        .spawn_object("TARGET", "Russians", 23, 20, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(veteran)
        .unwrap()
        .veterancy
        .set_veteran();
    shoot(&mut sim, &rules, "WH", firer, target, 40);
    let power = |id| {
        sim.entities()
            .get(id)
            .unwrap()
            .phobos_stat_multipliers()
            .firepower
    };
    assert_eq!(power(target), 2.0);
    assert_eq!(power(veteran), 1.0);
}
