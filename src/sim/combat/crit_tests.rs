//! Phobos warhead critical hits through the production detonation path.

use super::world_receiver::{
    ReceiverRun, apply_area_damage_in_run, commit_entities, commit_projectiles,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::EntityDamageEvent;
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

/// Like [`scene`] but binds the fixed sound list so `MindClearedSound` projects
/// a sound ID, as the production sound registry does.
fn scene_with_mind_cleared_sound(wh_ini: &str, sections: &str) -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(&format!(
            "[Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=FIRER\n1=TARGET\n\
             [WeaponTypes]\n0=GUN\n\
             [GUN]\nDamage=0\nRange=5\nROF=20\nWarhead=WH\n\
             [Warheads]\n0=WH\n\
             [WH]\n{wh_ini}\
             [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
             [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
             {sections}"
        )),
        &IniFile::from_str(""),
        &["MindCleared"],
    )
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 22, 20, 0, &rules)
        .expect("target");
    (sim, rules, firer, target)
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

fn shoot_with_options(
    sim: &mut Simulation,
    rules: &RuleSet,
    warhead: &str,
    source: u64,
    target: u64,
    damage: i32,
    live_projectile_id: Option<u64>,
    ping_holder: Option<u64>,
) -> super::LogicProjectileCommit {
    let detonation = detonation(sim, warhead, source, target, damage);
    if let Some(projectile_id) = live_projectile_id {
        sim.projectiles.spawn(
            projectile_id,
            crate::sim::projectile::ProjectileSpawn {
                native_unique_id: 0,
                line_trail: None,
                flat: false,
                source_id: source,
                origin: detonation.impact,
                target: detonation.target,
                initial_target_position: detonation.impact,
                payload: detonation.payload,
                speed_leptons_per_frame: 0,
                velocity: crate::sim::projectile::ProjectileVelocity::new(0, 0, 0),
                trajectory: crate::sim::projectile::ProjectileTrajectory::Straight,
                guidance: None,
                visual: crate::sim::projectile::ProjectileVisualState::new(0, 0, 0),
                arm_frames: 0,
                fuse_frames: None,
                ranged_fuse: false,
                tracks_target: false,
                target_expiry: crate::sim::projectile::TargetExpiryPolicy::Expire,
                collision: crate::sim::projectile::ProjectileCollisionPolicy::NONE,
            },
        );
    }
    let detonation = match live_projectile_id {
        Some(projectile_id) => ProjectileDetonation {
            projectile_id,
            ..detonation
        },
        None => detonation,
    };
    let mut run = ReceiverRun::default();
    if let Some(holder) = ping_holder {
        let (owner, victim_type, rx, ry) = {
            let (entity, _) = sim
                .entities()
                .get_with_status(holder)
                .expect("nested ping holder");
            (
                entity.owner(),
                entity.type_ref(),
                entity.position.rx(),
                entity.position.ry(),
            )
        };
        run.injected_under_attack_ping = Some((
            holder,
            crate::sim::combat::UnderAttackEvent {
                rx,
                ry,
                owner,
                victim_type,
                own_alert: true,
                line: crate::sim::combat::UnderAttackLine::OreMiner,
            },
        ));
    }
    let commit = commit_projectiles(sim, &mut run, &[detonation], rules, None);
    run.finish();
    commit
}

fn shoot(
    sim: &mut Simulation,
    rules: &RuleSet,
    warhead: &str,
    source: u64,
    target: u64,
    damage: i32,
) -> super::LogicProjectileCommit {
    shoot_with_options(sim, rules, warhead, source, target, damage, None, None)
}

/// Like [`shoot`], but registers a live `Bullet` so detonation hooks that
/// require a represented projectile (`represented_bullet`) run.
fn shoot_live(
    sim: &mut Simulation,
    rules: &RuleSet,
    warhead: &str,
    source: u64,
    target: u64,
    damage: i32,
    projectile_id: u64,
) -> super::LogicProjectileCommit {
    shoot_with_options(
        sim,
        rules,
        warhead,
        source,
        target,
        damage,
        Some(projectile_id),
        None,
    )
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
        0,
        &mut effects,
        false,
        None,
        None,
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

/// `Crit.AnimOnAffectedTargets` spawns the crit animation with the firer as
/// its Phobos Invoker, so `Damage.DealtByInvoker` and
/// `Damage.ApplyFirepowerMult` reach the firer's rank multiplier. A null
/// source id still leaves the resolved house in `InvokerHouse`.
#[test]
fn crit_anim_on_affected_targets_keeps_the_phobos_invoker_and_house() {
    use crate::rules::art_data::ArtRegistry;
    use crate::sim::world::FrameEffects;

    let rules_ini = IniFile::from_str(
        "[General]\nPhobos=yes\nVeteranCombat=2\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=0\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n1=AWH\n\
         [WH]\nCrit.Chance=1.0\nCrit.AnimList=CRITANIM\nCrit.AnimOnAffectedTargets=yes\n\
         AffectsAllies=no\nCellSpread=0\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [AWH]\nAffectsAllies=no\nCellSpread=0\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Animations]\n0=CRITANIM\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\nVeteranAbilities=FIREPOWER\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n",
    );
    let art_ini = IniFile::from_str(
        "[CRITANIM]\nDamage=10\nDamage.Delay=1\nDamage.DealtByInvoker=yes\n\
         Damage.ApplyFirepowerMult=yes\nWarhead=AWH\nRate=100\nLoopCount=-1\n",
    );
    let build = || {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
        assert!(rules.phobos());
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("CRITANIM", 8);
        rules.install_art_fixture(art);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let firer = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("firer");
        let target = sim
            .spawn_object("TARGET", "Russians", 22, 20, 0, &rules)
            .expect("target");
        sim.substrate
            .entities
            .get_mut(firer)
            .unwrap()
            .veterancy
            .set_veteran();
        (sim, rules, firer, target)
    };

    let (mut sim, rules, firer, target) = build();
    let firer_house = sim.entities().get(firer).unwrap().owner();
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    let anim = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id()) == "CRITANIM")
        .map(|(id, _)| *id)
        .expect("crit animation spawned");
    assert_eq!(
        sim.anim(anim).unwrap().invoker(),
        Some(firer),
        "ApplyCrit stores the source as the Phobos Invoker"
    );
    assert_eq!(
        sim.anim(anim).unwrap().invoker_house(),
        Some(firer_house),
        "InvokerHouse is the source house"
    );
    let baseline = health(&sim, target);
    assert_eq!(
        baseline, 499,
        "the Crit.AnimOnAffectedTargets no-warhead path floors its 0 extra damage to 1"
    );
    sim.session_mut_for_test().set_binary_frame_for_test(100);
    let mut effects = FrameEffects::empty();
    // First visit clears the animation's first-AI guard; the next one is its
    // first damage frame.
    sim.visit_anim(anim, &rules, None, &mut effects).unwrap();
    sim.visit_anim(anim, &rules, None, &mut effects).unwrap();
    assert_eq!(
        health(&sim, target),
        baseline - 20,
        "10 damage times the invoker's veteran FIREPOWER 2"
    );

    let (mut sim, rules, firer, target) = build();
    let house = sim.entities().get(firer).unwrap().owner();
    let warhead = rules.warhead("WH").expect("warhead");
    let warhead_ref = sim.interner.intern("WH");
    let impact = detonation(&mut sim, "WH", firer, target, 0).impact;
    let mut run = ReceiverRun::default();
    let mut effects = super::effects::DeathEffects::default();
    super::crit::detonate(
        &mut sim,
        &mut run,
        &rules,
        None,
        warhead,
        warhead_ref,
        crate::sim::combat::RAD_NO_ATTACKER,
        Some(house),
        impact,
        Some(target),
        0,
        &mut effects,
        false,
        None,
        None,
    );
    run.finish();
    let anim = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id()) == "CRITANIM")
        .map(|(id, _)| *id)
        .expect("crit animation with null invoker spawned");
    assert_eq!(
        sim.anim(anim).unwrap().invoker(),
        None,
        "RAD_NO_ATTACKER has no Techno invoker"
    );
    assert_eq!(
        sim.anim(anim).unwrap().invoker_house(),
        Some(house),
        "SetInvoker keeps the resolved house even when the invoker is null"
    );
}

#[test]
fn crit_active_chance_anims_keep_the_phobos_invoker_and_house() {
    use crate::rules::art_data::ArtRegistry;

    let rules_ini = IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=0\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCrit.Chance=1.0\nCrit.ActiveChanceAnims=CHANCED\n\
         AffectsAllies=no\nCellSpread=0\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Animations]\n0=CHANCED\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n",
    );
    let art_ini = IniFile::from_str("[CHANCED]\nRate=100\nLoopCount=-1\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    assert!(rules.phobos());
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("CHANCED", 8);
    rules.install_art_fixture(art);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 22, 20, 0, &rules)
        .expect("target");
    let firer_house = sim.entities().get(firer).unwrap().owner();
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    let anim = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id()) == "CHANCED")
        .map(|(id, _)| *id)
        .expect("Crit.ActiveChanceAnims animation spawned");
    assert_eq!(
        sim.anim(anim).unwrap().invoker(),
        Some(firer),
        "ActiveChanceAnims passes the detonation source as Phobos Invoker"
    );
    assert_eq!(
        sim.anim(anim).unwrap().invoker_house(),
        Some(firer_house),
        "ActiveChanceAnims passes the resolved house as InvokerHouse"
    );

    let (mut sim, rules, firer, target) = {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("CHANCED", 8);
        rules.install_art_fixture(art);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1F);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let firer = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("firer");
        let target = sim
            .spawn_object("TARGET", "Russians", 22, 20, 0, &rules)
            .expect("target");
        (sim, rules, firer, target)
    };
    let house = sim.entities().get(firer).unwrap().owner();
    let warhead = rules.warhead("WH").expect("warhead");
    let warhead_ref = sim.interner.intern("WH");
    let impact = detonation(&mut sim, "WH", firer, target, 0).impact;
    let mut run = ReceiverRun::default();
    let mut effects = super::effects::DeathEffects::default();
    super::crit::detonate(
        &mut sim,
        &mut run,
        &rules,
        None,
        warhead,
        warhead_ref,
        crate::sim::combat::RAD_NO_ATTACKER,
        Some(house),
        impact,
        Some(target),
        0,
        &mut effects,
        false,
        None,
        None,
    );
    run.finish();
    let anim = sim
        .anims()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id()) == "CHANCED")
        .map(|(id, _)| *id)
        .expect("ActiveChanceAnims animation with null source spawned");
    assert_eq!(
        sim.anim(anim).unwrap().invoker(),
        None,
        "RAD_NO_ATTACKER has no Techno invoker"
    );
    assert_eq!(
        sim.anim(anim).unwrap().invoker_house(),
        Some(house),
        "ActiveChanceAnims keeps the resolved house with a null invoker"
    );
}

#[test]
fn crit_anim_list_create_all_keeps_the_phobos_invoker_and_house() {
    use crate::rules::art_data::ArtRegistry;

    let rules_ini = IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=0\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCrit.Chance=1.0\nCrit.AnimList=CRITONE,CRITTWO\n\
         Crit.AnimOnAffectedTargets=yes\nCrit.AnimList.CreateAll=yes\n\
         AffectsAllies=no\nCellSpread=0\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Animations]\n0=CRITONE\n1=CRITTWO\n\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n",
    );
    let art_ini =
        IniFile::from_str("[CRITONE]\nRate=100\nLoopCount=-1\n[CRITTWO]\nRate=100\nLoopCount=-1\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    assert!(rules.phobos());
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("CRITONE", 8);
    art.bind_anim_frame_count_for_test("CRITTWO", 8);
    rules.install_art_fixture(art);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_20);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 22, 20, 0, &rules)
        .expect("target");
    let firer_house = sim.entities().get(firer).unwrap().owner();
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    let mut spawned = Vec::new();
    for (id, anim) in sim.anims() {
        let name = sim.interner.resolve(anim.type_id());
        if name == "CRITONE" || name == "CRITTWO" {
            spawned.push((name.to_owned(), *id));
        }
    }
    spawned.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        spawned
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["CRITONE", "CRITTWO"],
        "CreateAll spawns every Crit.AnimList entry"
    );
    for (name, id) in spawned {
        let anim = sim.anim(id).unwrap();
        assert_eq!(
            anim.invoker(),
            Some(firer),
            "{name} keeps the firer as its Phobos Invoker"
        );
        assert_eq!(
            anim.invoker_house(),
            Some(firer_house),
            "{name} keeps the resolved house as InvokerHouse"
        );
    }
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

/// Phobos' per-target pass collects the whole CellSpread independently of
/// the native damage receivers, which omit the firer while
/// `AllowDamageOnSelf=no`. The ordinary shot must still attach the effect to
/// the firer when the firer stands inside its own CellSpread.
#[test]
fn an_ordinary_cell_spread_effect_reaches_the_firer_without_damage() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "CellSpread=2\nAllowDamageOnSelf=no\nAttachEffect.AttachTypes=MARK\n",
        "",
        "[AttachEffectTypes]\n0=MARK\n[MARK]\nDuration=30\nCumulative=yes\nFirepowerMultiplier=2\n",
        "Russians",
    );
    let firer_health = health(&sim, firer);
    shoot(&mut sim, &rules, "WH", firer, target, 40);
    let firer_entity = sim.entities().get(firer).unwrap();
    assert_eq!(firer_entity.phobos_attach_effects().instances().len(), 1);
    assert_eq!(firer_entity.phobos_stat_multipliers().firepower, 2.0);
    assert_eq!(health(&sim, target), 460);
    assert_eq!(
        health(&sim, firer),
        firer_health,
        "AllowDamageOnSelf=no keeps the firer's health unchanged"
    );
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

fn direct_damage(sim: &mut Simulation, rules: &RuleSet, attacker: u64, target: u64, damage: i32) {
    let warhead = sim.interner.intern("WH");
    let source_house = sim.entities().get(attacker).map(|entity| entity.owner());
    let event = EntityDamageEvent::area(target, damage, 0, attacker, source_house, warhead);
    let mut run = ReceiverRun::default();
    let mut pings = Vec::new();
    commit_entities(sim, &mut run, &[event], None, rules, None, &mut pings);
    run.finish();
}

fn set_health(sim: &mut Simulation, id: u64, health: i32) {
    sim.substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(health);
}

fn register_passive_neutral(sim: &mut Simulation) {
    let name = sim.interner.intern("Neutral");
    let mut house = crate::sim::house_state::HouseState::new(name, 2, Some(name), false, 0, 10);
    house.make_multiplay_passive();
    sim.register_house(house);
}

/// `TechnoExt::IsHealthInThreshold`: `(above, below]`; `above` is strict for
/// positive health and inclusive for non-positive health; zero health with
/// zero strength passes unconditionally; positive health over zero strength is
/// native `inf` and misses every finite upper bound.
#[test]
fn warhead_health_threshold_matches_native_interval_boundaries() {
    use super::health_in_threshold;

    assert!(!health_in_threshold(500, 1000, 0.5, 0.75));
    assert!(health_in_threshold(501, 1000, 0.5, 0.75));
    assert!(health_in_threshold(750, 1000, 0.5, 0.75));
    assert!(!health_in_threshold(751, 1000, 0.5, 0.75));
    assert!(health_in_threshold(0, 1000, 0.0, 1.0));
    assert!(!health_in_threshold(0, 1000, 0.1, 1.0));
    assert!(health_in_threshold(-50, 1000, -0.1, 1.0));
    assert!(health_in_threshold(0, 0, 2.0, -1.0));
    assert!(health_in_threshold(-1, 0, 2.0, -1.0));
    assert!(!health_in_threshold(1, 0, 0.0, 1.0));
}

/// ReceiveDamage gate for both percent keys: full health passes `AffectsAbove`
/// and fails `AffectsBelow`; equality with the lower bound fails `AffectsAbove`
/// (strict `>`); refusal zeroes the hook input and native's low-damage floor
/// leaves one point.
#[test]
fn receive_damage_gate_enforces_health_bounds_and_native_floor() {
    let (mut sim, rules, firer, target) =
        scene("", "AffectsBelowPercent=0.5\n", "", "", "Russians");
    direct_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(health(&sim, target), 499, "full health is above 50%");
    set_health(&mut sim, target, 200);
    direct_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(health(&sim, target), 100, "40% passes below 50%");

    let (mut sim, rules, firer, target) =
        scene("", "AffectsAbovePercent=0.5\n", "", "", "Russians");
    direct_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(health(&sim, target), 400, "100% passes above 50%");
    set_health(&mut sim, target, 250);
    direct_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(health(&sim, target), 249, "equality fails strict above");
    set_health(&mut sim, target, 251);
    direct_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(health(&sim, target), 151, "50.2% passes above 50%");
}

/// ReceiveDamage gate runs before the native `IgnoreDefenses` branch: a
/// refused direct call zeroes the hook input and skips the floor, so health
/// stays unchanged.
#[test]
fn receive_damage_gate_applies_to_ignore_defenses_calls() {
    let (mut sim, rules, firer, target) =
        scene("", "AffectsBelowPercent=0.5\n", "", "", "Russians");
    let warhead = sim.interner.intern("WH");
    let source_house = sim.entities().get(firer).map(|entity| entity.owner());
    let event = EntityDamageEvent::direct_receiver(
        target,
        100,
        0,
        firer,
        source_house,
        warhead,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    let mut run = ReceiverRun::default();
    let mut pings = Vec::new();
    commit_entities(&mut sim, &mut run, &[event], None, &rules, None, &mut pings);
    run.finish();
    assert_eq!(health(&sim, target), 500);
}

/// ReceiveDamage gate honours `AffectsVeterancy`: a veteran fails the rookie
/// mask and takes the floor point, a rookie passes and takes the full hit.
#[test]
fn receive_damage_gate_enforces_affects_veterancy() {
    let (mut sim, rules, firer, target) =
        scene("", "AffectsVeterancy=rookie\n", "", "", "Russians");
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .veterancy
        .set_veteran();
    direct_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(health(&sim, target), 499);
    set_health(&mut sim, target, 500);
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .veterancy
        .set_rookie();
    direct_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(health(&sim, target), 400);
}

/// ReceiveDamage gate honours `AffectsNeutral`: `no` filters a passive neutral
/// target even when it is not an ally, but leaves an ordinary enemy untouched.
#[test]
fn receive_damage_gate_enforces_affects_neutral() {
    for (warhead, neutral, expected) in [
        ("AffectsNeutral=yes\n", true, 400),
        ("AffectsNeutral=no\n", true, 499),
        ("AffectsNeutral=no\n", false, 400),
    ] {
        let (mut sim, rules, firer, target) = scene("", warhead, "", "", "Russians");
        if neutral {
            let owner = sim.entities().get(target).unwrap().owner();
            sim.houses.get_mut(&owner).unwrap().make_multiplay_passive();
        }
        direct_damage(&mut sim, &rules, firer, target, 100);
        assert_eq!(
            health(&sim, target),
            expected,
            "{warhead} neutral={neutral}"
        );
    }
}

/// A refused ReceiveDamage skips the Phobos shield stage too: the target still
/// takes native's one-point floor and the shield stays full.
#[test]
fn receive_damage_refusal_skips_shield_and_keeps_one_point_floor() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "AffectsBelowPercent=0.5\nCellSpread=0\nPercentAtMax=1\n",
        "ShieldType=TestShield\n",
        "[ShieldTypes]\n0=TestShield\n[TestShield]\nStrength=100\nInitialStrength=100\nArmor=none\n",
        "Russians",
    );
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .shield = Some(Box::new(crate::sim::shield::ShieldState::new(
        "TestShield".to_owned(),
        100,
        100,
    )));
    direct_damage(&mut sim, &rules, firer, target, 100);
    assert_eq!(health(&sim, target), 499);
    assert_eq!(
        sim.substrate
            .entities
            .get(target)
            .unwrap()
            .seldom
            .shield
            .as_ref()
            .unwrap()
            .hp(),
        100
    );
}

/// `WarheadTypeExt::CanTargetHouse` and `CanAffectTarget` run for every
/// CellSpread target, not only special impacts: an ordinary detonation attaches
/// the Phobos effect only to targets that pass both percent bounds, the
/// veterancy mask and `AffectsNeutral`.
#[test]
fn ordinary_cell_spread_pass_honors_all_trigger_bounds() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "CellSpread=2\nAffectsBelowPercent=0.5\nAffectsAbovePercent=0.1\n\
         AffectsVeterancy=rookie\nAffectsNeutral=no\nAttachEffect.AttachTypes=MARK\n",
        "",
        "[AttachEffectTypes]\n0=MARK\n[MARK]\nDuration=30\nFirepowerMultiplier=2\n",
        "Russians",
    );
    set_health(&mut sim, target, 200);
    let low_rookie = sim
        .spawn_object("TARGET", "Russians", 23, 20, 0, &rules)
        .unwrap();
    set_health(&mut sim, low_rookie, 200);
    let high_rookie = sim
        .spawn_object("TARGET", "Russians", 21, 20, 0, &rules)
        .unwrap();
    let low_veteran = sim
        .spawn_object("TARGET", "Russians", 22, 21, 0, &rules)
        .unwrap();
    set_health(&mut sim, low_veteran, 200);
    sim.substrate
        .entities
        .get_mut(low_veteran)
        .unwrap()
        .veterancy
        .set_veteran();
    let too_low_rookie = sim
        .spawn_object("TARGET", "Russians", 23, 21, 0, &rules)
        .unwrap();
    set_health(&mut sim, too_low_rookie, 40);
    register_passive_neutral(&mut sim);
    let neutral = sim
        .spawn_object("TARGET", "Neutral", 21, 21, 0, &rules)
        .unwrap();
    set_health(&mut sim, neutral, 200);
    shoot(&mut sim, &rules, "WH", firer, target, 10);
    let power = |id| {
        sim.entities()
            .get(id)
            .unwrap()
            .phobos_stat_multipliers()
            .firepower
    };
    assert_eq!(power(target), 2.0, "40% rookie passes both bounds");
    assert_eq!(power(low_rookie), 2.0, "neighbor passes both bounds");
    assert_eq!(power(high_rookie), 1.0, "full health fails below 50%");
    assert_eq!(power(low_veteran), 1.0, "veteran fails rookie mask");
    assert_eq!(power(too_low_rookie), 1.0, "8% fails above 10%");
    assert_eq!(power(neutral), 1.0, "neutral fails AffectsNeutral=no");
}

/// `AffectsNeutral=yes` lets a neutral target through the ordinary
/// CellSpread per-target pass, even when it is neither owner nor enemy.
#[test]
fn ordinary_cell_spread_allows_neutral_when_affects_neutral_is_yes() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "CellSpread=2\nAffectsNeutral=yes\nAttachEffect.AttachTypes=MARK\n",
        "",
        "[AttachEffectTypes]\n0=MARK\n[MARK]\nDuration=30\nFirepowerMultiplier=2\n",
        "Russians",
    );
    register_passive_neutral(&mut sim);
    let neutral = sim
        .spawn_object("TARGET", "Neutral", 21, 21, 0, &rules)
        .unwrap();
    set_health(&mut sim, neutral, 200);
    shoot(&mut sim, &rules, "WH", firer, target, 10);
    let power = sim
        .entities()
        .get(neutral)
        .unwrap()
        .phobos_stat_multipliers()
        .firepower;
    assert_eq!(power, 2.0);
}

/// Even with `AffectsNeutral=yes`, an allied neutral target still obeys
/// `AffectsAllies`: `no` rejects it while `yes` accepts it.
#[test]
fn ordinary_cell_spread_allied_neutral_obeys_affects_allies() {
    for (allies, expected) in [("yes", 2.0), ("no", 1.0)] {
        let warhead = format!(
            "CellSpread=2\nAffectsNeutral=yes\nAffectsAllies={allies}\n\
             AttachEffect.AttachTypes=MARK\n"
        );
        let (mut sim, rules, firer, target) = scene(
            "",
            &warhead,
            "",
            "[AttachEffectTypes]\n0=MARK\n[MARK]\nDuration=30\nFirepowerMultiplier=2\n",
            "Russians",
        );
        register_passive_neutral(&mut sim);
        sim.house_alliances.as_map_mut_for_test().insert(
            "AMERICANS".to_owned(),
            std::collections::BTreeSet::from(["NEUTRAL".to_owned()]),
        );
        let neutral = sim
            .spawn_object("TARGET", "Neutral", 21, 21, 0, &rules)
            .unwrap();
        set_health(&mut sim, neutral, 200);
        shoot(&mut sim, &rules, "WH", firer, target, 10);
        let power = sim
            .entities()
            .get(neutral)
            .unwrap()
            .phobos_stat_multipliers()
            .firepower;
        assert_eq!(power, expected, "AffectsAllies={allies}");
    }
}

/// `EffectsRequireVerses` (default true) gates Phobos per-target effects: a
/// target whose armor has 0% Verses gets no AttachEffect under the default,
/// while `EffectsRequireVerses=no` applies it without changing native damage.
#[test]
fn effects_require_verses_gates_phobos_per_target_effects() {
    let sections = "[AttachEffectTypes]\n0=MARK\n[MARK]\nDuration=30\nFirepowerMultiplier=2\n";
    for (warhead, expected_power) in [
        (
            "EffectsRequireVerses=yes\nVerses=0%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             AttachEffect.AttachTypes=MARK\n",
            1.0,
        ),
        (
            "EffectsRequireVerses=no\nVerses=0%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             AttachEffect.AttachTypes=MARK\n",
            2.0,
        ),
    ] {
        let (mut sim, rules, firer, target) = scene("", warhead, "", sections, "Russians");
        let before = health(&sim, target);
        shoot(&mut sim, &rules, "WH", firer, target, 40);
        let power = sim
            .entities()
            .get(target)
            .unwrap()
            .phobos_stat_multipliers()
            .firepower;
        assert_eq!(power, expected_power, "{warhead}");
        assert_eq!(
            health(&sim, target),
            before,
            "{warhead} leaves the native damage unchanged"
        );
    }
}

fn install_mind_control_manager(sim: &mut Simulation, controller: u64) {
    let manager = crate::sim::capture_manager::CaptureManagerState::constructed(1, false);
    sim.substrate
        .entities
        .get_mut(controller)
        .expect("controller")
        .set_capture_manager_for_test(Box::new(manager));
}

fn capture_for_test(sim: &mut Simulation, rules: &RuleSet, controller: u64, victim: u64) {
    let mut effects = crate::sim::world::FrameEffects::default();
    assert!(sim.capture_unit_for_test(controller, victim, rules, None, &mut effects));
    assert_eq!(
        sim.entities()
            .get(victim)
            .and_then(|entity| entity.seldom.mind_control.controller()),
        Some(controller)
    );
}

fn mind_cleared_sounds(sim: &Simulation, rules: &RuleSet) -> usize {
    sim.sound_events
        .iter()
        .filter(|event| match event {
            crate::sim::world::SimSoundEvent::VocAt { sound_id, .. } => {
                sound_id.name_in(rules) == "MindCleared"
            }
            _ => false,
        })
        .count()
}

/// Phobos `DetonateOnOneUnit`'s `RemoveMindControl`: a normal controller is
/// freed and the victim returns to its original house.
#[test]
fn phobos_remove_mind_control_frees_normal_control_and_restores_house() {
    let (mut sim, rules, firer, target) = scene_with_mind_cleared_sound(
        "RemoveMindControl=yes\n",
        "[AudioVisual]\nMindClearedSound=MindCleared\n",
    );
    install_mind_control_manager(&mut sim, firer);
    capture_for_test(&mut sim, &rules, firer, target);
    let captured_owner = sim.entities().get(target).expect("target").owner();
    assert_ne!(
        sim.interner.resolve(captured_owner),
        "Russians",
        "capture changes the victim's owner"
    );

    sim.sound_events.clear_for_test();
    shoot(&mut sim, &rules, "WH", firer, target, 0);

    let target_entity = sim.entities().get(target).expect("target");
    assert_eq!(
        target_entity.seldom.mind_control.controller(),
        None,
        "RemoveMindControl frees the victim"
    );
    assert_eq!(
        sim.interner.resolve(target_entity.owner()),
        "Russians",
        "the victim returns to its original house"
    );
    assert_eq!(
        mind_cleared_sounds(&sim, &rules),
        1,
        "the default silent value plays MindClearedSound"
    );
}

/// Phobos `RemoveMindControl.Silent` is inherited from
/// `[AudioVisual] RemoveMindControl.Silent`, and a local value overrides it.
#[test]
fn phobos_remove_mind_control_silent_controls_mind_cleared_sound() {
    for (local, global, expected) in [
        ("", "", 1),
        ("", "RemoveMindControl.Silent=yes\n", 0),
        ("", "RemoveMindControl.Silent=no\n", 1),
        (
            "RemoveMindControl.Silent=yes\n",
            "RemoveMindControl.Silent=no\n",
            0,
        ),
    ] {
        let (mut sim, rules, firer, target) = scene_with_mind_cleared_sound(
            &format!("RemoveMindControl=yes\n{local}"),
            &format!("[AudioVisual]\nMindClearedSound=MindCleared\n{global}"),
        );
        install_mind_control_manager(&mut sim, firer);
        capture_for_test(&mut sim, &rules, firer, target);
        sim.sound_events.clear_for_test();

        shoot(&mut sim, &rules, "WH", firer, target, 0);

        assert_eq!(
            sim.entities()
                .get(target)
                .and_then(|entity| entity.seldom.mind_control.controller()),
            None,
            "local={local:?} global={global:?}: control is still removed"
        );
        assert_eq!(
            mind_cleared_sounds(&sim, &rules),
            expected,
            "local={local:?} global={global:?}: silent controls MindClearedSound"
        );
    }
}

/// Phobos `CanKill=no`: a lethal packet leaves the target alive at 1 health;
/// the stock default still kills it.
#[test]
fn phobos_can_kill_no_clamps_a_lethal_hit_to_one_health() {
    let (mut sim, rules, firer, target) = scene("", "CanKill=no\n", "", "", "Russians");
    shoot(&mut sim, &rules, "WH", firer, target, 600);
    assert!(
        sim.substrate.entities.is_object_alive(target),
        "CanKill=no keeps the target alive"
    );
    assert_eq!(health(&sim, target), 1, "the target is left at 1 health");

    let (mut stock_sim, stock_rules, stock_firer, stock_target) = scene("", "", "", "", "Russians");
    shoot(
        &mut stock_sim,
        &stock_rules,
        "WH",
        stock_firer,
        stock_target,
        600,
    );
    assert!(
        !stock_sim.substrate.entities.is_object_alive(stock_target),
        "the default CanKill=yes lets the lethal hit kill"
    );
}

/// Phobos `RemoveDisguise` clears the target's worn disguise, including the
/// default look a `PermaDisguise` target carries.
#[test]
fn phobos_remove_disguise_clears_target_disguise() {
    let (mut sim, rules, firer, target) = scene("", "RemoveDisguise=yes\n", "", "", "Russians");
    let disguise: crate::sim::cloak_disguise::DisguiseRuntime =
        serde_json::from_value(serde_json::json!({
            "disguised": true,
            "disguise_creation_frame": 0,
            "disguise_type": null,
            "disguised_as_house": null,
            "reveal_timer": crate::sim::timer::CdTimer::default(),
            "blink_timer": crate::sim::timer::CdTimer::default(),
        }))
        .expect("disguise fixture");
    *sim.substrate
        .entities
        .get_mut(target)
        .expect("target")
        .disguise_mut_for_test() = disguise;
    assert!(
        sim.entities()
            .get(target)
            .expect("target")
            .disguise_state()
            .expect("unit disguise state")
            .is_disguised()
    );

    shoot(&mut sim, &rules, "WH", firer, target, 0);

    assert!(
        !sim.entities()
            .get(target)
            .expect("target")
            .disguise_state()
            .expect("unit disguise state")
            .is_disguised(),
        "RemoveDisguise clears the worn look"
    );
}

/// Phobos `ChangeOwner`: a plain hit changes the target to the firing house;
/// `SetAsMindControl=yes` refuses an `ImmuneToPsionics=yes` target.
#[test]
fn phobos_change_owner_changes_house_and_honors_psionic_immunity() {
    let (mut sim, rules, firer, target) = scene("", "ChangeOwner=yes\n", "", "", "Russians");
    let firing_house = sim.entities().get(firer).expect("firer").owner();
    let original_house = sim.entities().get(target).expect("target").owner();
    assert_ne!(original_house, firing_house);

    shoot(&mut sim, &rules, "WH", firer, target, 0);

    assert_eq!(
        sim.entities().get(target).expect("target").owner(),
        firing_house,
        "ChangeOwner transfers the target to the firing house"
    );

    let (mut sim, rules, firer, target) = scene(
        "",
        "ChangeOwner=yes\nChangeOwner.SetAsMindControl=yes\n",
        "ImmuneToPsionics=yes\n",
        "",
        "Russians",
    );
    let original_house = sim.entities().get(target).expect("target").owner();
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    assert_eq!(
        sim.entities().get(target).expect("target").owner(),
        original_house,
        "SetAsMindControl respects ImmuneToPsionics"
    );
}

/// Phobos `ConvertN`: a matching `Convert0.From` converts the target in place
/// to `Convert0.To` before the regular damage pass.
#[test]
fn phobos_convert_pair_changes_target_type() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Convert0.From=TARGET\nConvert0.To=FIRER\nConvert0.AffectsHouse=all\n",
        "",
        "",
        "Russians",
    );
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    let target_type = sim.entities().get(target).expect("target").type_ref();
    let type_id = sim
        .interner
        .object_type(target_type, &rules)
        .expect("target type")
        .id
        .clone();
    assert_eq!(type_id, "FIRER", "Convert0 changes the target's type");
}

/// Phobos `TransactMoney`: the per-detonation prefix moves credits once into
/// the firing house's wallet even when the warhead has no per-target effects.
#[test]
fn phobos_transact_money_moves_credits_for_the_firing_house() {
    let (mut sim, rules, firer, target) = scene("", "TransactMoney=250\n", "", "", "Russians");
    let owner = sim.entities().get(firer).expect("firer").owner();
    let before = sim
        .houses()
        .get(&owner)
        .expect("firing house")
        .economy()
        .available_money();
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    let after = sim
        .houses()
        .get(&owner)
        .expect("firing house")
        .economy()
        .available_money();
    assert_eq!(after - before, 250);
}

/// Phobos `ReturnWarhead`: a non-full return hit sends damage back to the
/// firer using the referenced warhead.
#[test]
fn phobos_return_warhead_hits_the_firer() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "ReturnWarhead=RWH\nReturnWarhead.Damage=10\nReturnWarhead.FullDetonation=no\n",
        "",
        "[Warheads]\n1=RWH\n[RWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        "Russians",
    );
    let before = health(&sim, firer);
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    assert!(
        health(&sim, firer) < before,
        "the return warhead damages the original firer"
    );
}

#[test]
fn phobos_kill_weapon_suppress_types_match_phobos_filter() {
    for (types, expected_health) in [("KW", 490), ("OTHER", 480)] {
        let (mut sim, rules, firer, target) = scene(
            "",
            "CellSpread=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             KillWeapon=KW\n",
            &format!(
                "Secondary=KW\nSuppressKillWeapons=yes\n\
                 SuppressKillWeapons.Types={types}\n"
            ),
            "[KW]\nDamage=10\nRange=5\nROF=20\nWarhead=KWH\n\
             [Warheads]\n1=KWH\n[KWH]\nCellSpread=0\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            "Russians",
        );
        shoot(&mut sim, &rules, "WH", firer, target, 10);
        assert_eq!(
            health(&sim, target),
            expected_health,
            "SuppressKillWeapons.Types={types}"
        );
    }
}

#[test]
fn phobos_crit_extra_damage_uses_the_bullet_firepower_multiplier() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         Crit.Chance=100%\nCrit.ExtraDamage=10\n\
         Crit.ExtraDamage.ApplyFirepowerMult=yes\n",
        "",
        "",
        "Russians",
    );
    let detonation = detonation(&mut sim, "WH", firer, target, 0);
    let payload = detonation.payload.with_firepower_multiplier(
        crate::util::native_x87::NativeF64Bits::from_bits(4.0f64.to_bits()),
    );
    sim.projectiles.spawn(
        9010,
        crate::sim::projectile::ProjectileSpawn {
            native_unique_id: 0,
            line_trail: None,
            flat: false,
            source_id: firer,
            origin: detonation.impact,
            target: detonation.target,
            initial_target_position: detonation.impact,
            payload,
            speed_leptons_per_frame: 0,
            velocity: crate::sim::projectile::ProjectileVelocity::new(0, 0, 0),
            trajectory: crate::sim::projectile::ProjectileTrajectory::Straight,
            guidance: None,
            visual: crate::sim::projectile::ProjectileVisualState::new(0, 0, 0),
            arm_frames: 0,
            fuse_frames: None,
            ranged_fuse: false,
            tracks_target: false,
            target_expiry: crate::sim::projectile::TargetExpiryPolicy::Expire,
            collision: crate::sim::projectile::ProjectileCollisionPolicy::NONE,
        },
    );
    let detonation = ProjectileDetonation {
        projectile_id: 9010,
        payload,
        ..detonation
    };
    let mut run = ReceiverRun::default();
    commit_projectiles(&mut sim, &mut run, &[detonation], &rules, None);
    run.finish();
    assert_eq!(
        health(&sim, target),
        460,
        "Crit.ExtraDamage scales by the bullet's captured firepower multiplier"
    );
}

#[test]
fn phobos_crit_warhead_full_detonation_ignores_unregistered_default_bullet_sections() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "CellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         Crit.Chance=100%\nCrit.ExtraDamage=10\nCrit.Warhead=CWH\n\
         Crit.Warhead.FullDetonation=yes\n",
        "",
        "[Warheads]\n1=CWH\n[CWH]\nCellSpread=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [NONE]\nCluster=2\nClusterScatter.Min=0\nClusterScatter.Max=0\n\
         [<none>]\nCluster=3\nClusterScatter.Min=0\nClusterScatter.Max=0\n",
        "Russians",
    );
    let before = health(&sim, target);
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    assert_eq!(
        health(&sim, target),
        before - 10,
        "unregistered NONE and <none> sections use the constructor-default bullet type"
    );
}

#[test]
fn phobos_return_warhead_non_full_keeps_nested_under_attack_pings() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "CellSpread=0\nReturnWarhead=RWH\nReturnWarhead.Damage=10\n\
         ReturnWarhead.FullDetonation=no\n",
        "",
        "[Warheads]\n1=RWH\n[RWH]\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        "Russians",
    );
    let (firer_owner, firer_type) = {
        let entity = sim.entities().get(firer).expect("firer");
        (entity.owner(), entity.type_ref())
    };
    let commit = shoot_with_options(&mut sim, &rules, "WH", firer, target, 0, None, Some(firer));
    assert!(
        commit
            .effects
            .under_attack_events
            .iter()
            .any(|event| event.owner == firer_owner && event.victim_type == firer_type),
        "non-full ReturnWarhead keeps pings from its nested receiver"
    );
}

#[test]
fn phobos_apply_per_target_off_runs_effects_in_receive_damage() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         ApplyPerTargetEffectsOnDetonate=no\nChangeOwner=yes\n",
        "",
        "",
        "Russians",
    );
    let firer_owner = sim.entities().get(firer).unwrap().owner();
    shoot(&mut sim, &rules, "WH", firer, target, 10);
    assert_eq!(
        sim.entities().get(target).unwrap().owner(),
        firer_owner,
        "per-target effects run from the receiver when ApplyPerTargetEffectsOnDetonate=no"
    );
}

#[test]
fn phobos_apply_per_target_off_skips_a_refused_receiver() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         ApplyPerTargetEffectsOnDetonate=no\nChangeOwner=yes\nAffectsBelowPercent=0.5\n",
        "",
        "",
        "Russians",
    );
    let target_owner = sim.entities().get(target).unwrap().owner();
    shoot(&mut sim, &rules, "WH", firer, target, 10);
    assert_eq!(
        sim.entities().get(target).unwrap().owner(),
        target_owner,
        "a refused ReceiveDamage target skips per-target effects"
    );
    assert_eq!(health(&sim, target), 500);
}

#[test]
fn phobos_unlimbo_detonate_returns_a_limboed_owner_to_the_map() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         UnlimboDetonate=yes\n",
        "",
        "",
        "Russians",
    );
    sim.techno_limbo_with_context(firer, crate::sim::world::UninitContext::new(&rules));
    assert!(sim.entities().get_with_status(firer).unwrap().1.in_limbo());
    sim.substrate
        .entities
        .parasite_mut(firer)
        .unwrap()
        .set_limbo_selected(true);
    shoot_live(&mut sim, &rules, "WH", firer, target, 0, 9001);
    let (_, status) = sim.entities().get_with_status(firer).expect("firer");
    assert!(
        !status.in_limbo(),
        "UnlimboDetonate places its limboed bullet owner back on the map"
    );
    assert!(
        sim.entities().is_selected(firer),
        "KeepSelected restores the hidden limbo-launcher selection"
    );
    assert!(!sim.substrate.entities.parasite(firer).limbo_selected());
}

#[test]
fn phobos_unlimbo_detonate_ignores_an_unrepresented_detonation() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         UnlimboDetonate=yes\n",
        "",
        "",
        "Russians",
    );
    sim.techno_limbo_with_context(firer, crate::sim::world::UninitContext::new(&rules));
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    let (_, status) = sim.entities().get_with_status(firer).expect("firer");
    assert!(
        status.in_limbo(),
        "a synthetic detonation without a represented bullet does not unlimbo its source"
    );
}

#[test]
fn phobos_unlimbo_detonate_failure_keeps_nested_under_attack_pings() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         UnlimboDetonate=yes\nUnlimboDetonate.ForceLocation=yes\n",
        "",
        "",
        "Russians",
    );
    let (firer_owner, firer_type) = {
        let entity = sim.entities().get(firer).expect("firer");
        (entity.owner(), entity.type_ref())
    };
    sim.techno_limbo_with_context(firer, crate::sim::world::UninitContext::new(&rules));
    let commit = shoot_with_options(
        &mut sim,
        &rules,
        "WH",
        firer,
        target,
        0,
        Some(9004),
        Some(firer),
    );
    assert!(
        commit
            .effects
            .under_attack_events
            .iter()
            .any(|event| event.owner == firer_owner && event.victim_type == firer_type),
        "failed UnlimboDetonate self-damage keeps its nested receiver pings"
    );
}

#[test]
fn phobos_unlimbo_detonate_places_owner_on_a_bridge_cell() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         UnlimboDetonate=yes\n",
        "",
        "",
        "Russians",
    );
    {
        let terrain = sim.map.resolved_terrain.as_mut().expect("terrain");
        for y in 18..=22 {
            for x in 20..=24 {
                terrain
                    .cell_mut_for_test(x, y)
                    .expect("bridge cell")
                    .bridge_facts
                    .raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
            }
        }
    }
    sim.techno_limbo_with_context(firer, crate::sim::world::UninitContext::new(&rules));
    shoot_live(&mut sim, &rules, "WH", firer, target, 0, 9003);
    let (_, status) = sim.entities().get_with_status(firer).expect("firer");
    assert!(!status.in_limbo(), "owner returns to the map");
    assert!(
        status.on_bridge(),
        "UnlimboDetonate restores the owner onto the bridge deck"
    );
}

#[test]
fn phobos_create_gap_clears_the_current_players_revealed_cells() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nCreateGap=2\n",
        "",
        "",
        "Russians",
    );
    let russian = sim.entities().get(target).unwrap().owner();
    sim.session.set_current_house_for_test(Some(russian));
    sim.fog.set_width_for_test(32);
    sim.fog.set_height_for_test(32);
    sim.fog.ensure_viewer(russian);
    {
        let mut planes = sim.fog.by_owner_mut_for_test();
        let plane = planes.get_mut(&russian).expect("russian plane");
        plane.mark_visible(22, 20);
    }
    assert!(sim.fog.is_cell_revealed(russian, 22, 20));
    shoot(&mut sim, &rules, "WH", firer, target, 0);
    assert!(
        !sim.fog.is_cell_revealed(russian, 22, 20),
        "CreateGap clears the current player's revealed bit around the impact"
    );
    assert!(!sim.fog.has_ground_bits(russian, 22, 20));
    let knowledge = sim
        .fog
        .by_owner_mut_for_test()
        .get_mut(&russian)
        .unwrap()
        .shroud_knowledge_at_for_test(22, 20)
        .unwrap();
    assert_eq!(knowledge.counter(), 1);
}

#[test]
fn phobos_penetrates_transport_damages_eligible_passenger() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         PenetratesTransport.Level=1\nPenetratesTransport.DamageAll=yes\n\
         PenetratesTransport.PassThrough=1.0\n",
        "Passengers=1\nPenetratesTransport.Level=0\n",
        "[InfantryTypes]\n0=PAX\n[PAX]\nStrength=100\nArmor=none\n\
         PenetratesTransport.Level=0\n\
         [CombatDamage]\nPenetratesTransport.Level=0\n",
        "Russians",
    );
    let passenger = sim
        .spawn_object("PAX", "Russians", 21, 20, 0, &rules)
        .expect("passenger");
    let mut cargo = crate::sim::passenger::PassengerCargo::new(1, 0.0);
    cargo.set_passengers_for_test(vec![passenger]);
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(cargo));
    let before = health(&sim, passenger);
    shoot(&mut sim, &rules, "WH", firer, target, 10);
    assert!(
        health(&sim, passenger) < before,
        "PenetratesTransport damages an eligible passenger inside a transport"
    );
}

#[test]
fn phobos_penetrates_transport_keeps_nested_under_attack_pings() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         PenetratesTransport.Level=1\nPenetratesTransport.DamageAll=yes\n\
         PenetratesTransport.PassThrough=1.0\n",
        "Passengers=1\nPenetratesTransport.Level=0\n",
        "[InfantryTypes]\n0=PAX\n[PAX]\nStrength=100\nArmor=none\n\
         PenetratesTransport.Level=0\n\
         [CombatDamage]\nPenetratesTransport.Level=0\n",
        "Russians",
    );
    let passenger = sim
        .spawn_object("PAX", "Russians", 21, 20, 0, &rules)
        .expect("passenger");
    let (passenger_owner, passenger_type) = {
        let entity = sim.entities().get(passenger).expect("passenger");
        (entity.owner(), entity.type_ref())
    };
    let mut cargo = crate::sim::passenger::PassengerCargo::new(1, 0.0);
    cargo.set_passengers_for_test(vec![passenger]);
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(cargo));
    let commit = shoot_with_options(
        &mut sim,
        &rules,
        "WH",
        firer,
        target,
        10,
        None,
        Some(passenger),
    );
    assert!(
        commit
            .effects
            .under_attack_events
            .iter()
            .any(|event| event.owner == passenger_owner && event.victim_type == passenger_type),
        "PenetratesTransport keeps pings from its nested passenger receiver"
    );
}

#[test]
fn phobos_detonate_on_all_map_objects_hits_distant_enemy_units() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "CellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         DetonateOnAllMapObjects=yes\nDetonateOnAllMapObjects.Full=no\n\
         DetonateOnAllMapObjects.AffectsTarget=units\n\
         DetonateOnAllMapObjects.AffectsHouse=enemies\n",
        "",
        "",
        "Russians",
    );
    let distant = sim
        .spawn_object("TARGET", "Russians", 28, 28, 0, &rules)
        .expect("distant target");
    let firer_before = health(&sim, firer);
    let target_before = health(&sim, target);
    let distant_before = health(&sim, distant);
    shoot_live(&mut sim, &rules, "WH", firer, target, 100, 9002);
    assert!(
        health(&sim, distant) < distant_before,
        "all-map detonation damages a distant enemy unit outside CellSpread"
    );
    assert!(health(&sim, target) < target_before);
    assert_eq!(health(&sim, firer), firer_before, "allies are not affected");
}

#[test]
fn phobos_detonate_on_all_map_objects_ignores_an_unrepresented_detonation() {
    let (mut sim, rules, firer, target) = scene(
        "",
        "CellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         DetonateOnAllMapObjects=yes\nDetonateOnAllMapObjects.Full=no\n\
         DetonateOnAllMapObjects.AffectsTarget=units\n\
         DetonateOnAllMapObjects.AffectsHouse=enemies\n",
        "",
        "",
        "Russians",
    );
    let distant = sim
        .spawn_object("TARGET", "Russians", 28, 28, 0, &rules)
        .expect("distant target");
    let distant_before = health(&sim, distant);
    shoot(&mut sim, &rules, "WH", firer, target, 100);
    assert_eq!(
        health(&sim, distant),
        distant_before,
        "a synthetic detonation without a represented bullet does not run all-map damage"
    );
}

#[test]
fn phobos_spawns_crate_runs_before_launch_sw() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, firer, target) = scene_with_firer(
        "",
        "SpawnsCrate0.Type=Money\nSpawnsCrate0.Weight=1\n\
         SpawnsCrate1.Type=Unit\nSpawnsCrate1.Weight=1\n\
         LaunchSW=0\nLaunchSW.IgnoreInhibitors=yes\nLaunchSW.IgnoreDesignators=yes\n",
        "",
        "[SuperWeaponTypes]\n0=Strike\n[Strike]\nType=GenericWarhead\nIsPowered=no\nRechargeTime=1\n\
         SW.Warhead=RWH\nSW.Damage=1\n\
         [Warheads]\n1=RWH\n[RWH]\nCrit.Chance=100%\nCrit.ExtraDamage=10\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [OverlayTypes]\n0=WOOD\n[WOOD]\nCrate=yes\n\
         [CrateRules]\nCrateImg=WOOD\nWoodCrateImg=WOOD\nWaterCrateImg=WOOD\n",
        "",
        "Russians",
    );
    let owner = sim.entities().get(firer).expect("firer").owner();
    sim.construct_house_supers_for_test(&rules, owner);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    sim.session.game_options_mut_for_test().crates = true;
    let (seed, expected) = (0u64..10_000)
        .find_map(|seed| {
            let mut probe = crate::sim::rng::SimRng::new(seed);
            let first = probe.random_double();
            let first_low = first < 0.5;
            let later: Vec<f64> = (0..4).map(|_| probe.random_double()).collect();
            ((0..4).all(|i| (later[i] < 0.5) != first_low))
                .then_some((seed, if first_low { 0u8 } else { 1u8 }))
        })
        .expect("seed with opposite later crate draws");
    sim.scenario_rng = crate::sim::rng::SimRng::new(seed);
    let target_before = health(&sim, target);
    let registry = rules.overlay_registry();
    let detonation = detonation(&mut sim, "WH", firer, target, 0);
    let mut run = ReceiverRun::default();
    commit_projectiles(&mut sim, &mut run, &[detonation], &rules, Some(registry));
    run.finish();
    assert!(
        health(&sim, target) < target_before,
        "LaunchSW launched GenericWarhead and its nested crit damage"
    );
    let cells: Vec<_> = sim.crate_authority().occupied_cells().collect();
    assert_eq!(cells.len(), 1, "SpawnsCrate placed one crate");
    let cell = sim
        .map
        .overlay_grid
        .as_ref()
        .expect("overlay grid")
        .cell(cells[0].0, cells[0].1);
    assert_eq!(
        cell.overlay_data, expected,
        "SpawnsCrate draws its weighted crate before LaunchSW consumes RNG"
    );
}
