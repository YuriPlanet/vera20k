//! Phobos bullet regressions: the retained FirerHouse, the owner's firepower
//! multiplier, and the vanilla Inviso scatter Phobos skips.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::projectile::{ProjectilePayload, ProjectileTarget};
use crate::sim::world::intern_rule_type_ids;

fn scene() -> (Simulation, RuleSet, u64, u64, InternedId) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=SOURCE\n[SOURCE]\nPrimary=GUN\n\
         [GUN]\nProjectile=SHOT\nWarhead=WH\nDamage=10\n\
         [Warheads]\n0=WH\n[WH]\n",
    ))
    .unwrap();
    let mut world = Simulation::with_seed(7);
    intern_rule_type_ids(&mut world.interner, &rules);
    world.resolve_type_handles(&rules);
    let source = world
        .spawn_object("SOURCE", "Americans", 5, 5, 0, &rules)
        .unwrap();
    let warhead = world.interner.intern("WH");
    let payload = ProjectilePayload::new(10, warhead, None, false);
    let bullet = world.construct_projectile(source, ProjectileTarget::None, payload, &rules);
    (world, rules, source, bullet, warhead)
}

#[test]
fn a_dead_source_still_reaches_its_retained_house() {
    let (mut world, rules, source, bullet, _) = scene();
    let americans = world.interner.intern("Americans");
    let payload = world.projectiles.get(bullet).unwrap().payload().clone();
    world.substrate.entities.remove(source);
    let detonation = crate::sim::projectile::ProjectileDetonation {
        projectile_id: bullet,
        source_id: source,
        target: crate::sim::projectile::ProjectileTarget::None,
        impact: crate::sim::projectile::ProjectileCoord::new(0, 0, 0),
        payload,
        reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
    };
    assert_eq!(
        super::detonation_source_house(
            &world.substrate.entities,
            &world.projectiles,
            &detonation,
            &rules,
        ),
        None,
        "a stock game keeps its old no-fallback behavior"
    );
    let kratos_rules = RuleSet::from_ini(&IniFile::from_str("[General]\nKratos=yes\n")).unwrap();
    assert!(kratos_rules.kratos() && !kratos_rules.phobos());
    assert_eq!(
        super::detonation_source_house(
            &world.substrate.entities,
            &world.projectiles,
            &detonation,
            &kratos_rules,
        ),
        Some(americans),
        "Kratos alone keeps the retained source house after the firer dies"
    );
    let phobos_rules = RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).unwrap();
    assert!(phobos_rules.phobos());
    assert_eq!(
        super::detonation_source_house(
            &world.substrate.entities,
            &world.projectiles,
            &detonation,
            &phobos_rules,
        ),
        Some(americans),
        "Phobos also keeps its retained FirerHouse"
    );
}

#[test]
fn mixed_phobos_and_kratos_switches_share_the_explicit_source_house_resolver() {
    let mixed =
        RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\nKratos=yes\n")).unwrap();
    assert!(mixed.phobos() && mixed.kratos(), "both switches are active");
    let (mut world, _stock, source, _bullet, warhead) = scene();
    let americans = world.interner.intern("Americans");
    let russians = world.interner.intern("Russians");
    world
        .substrate
        .entities
        .get_mut(source)
        .unwrap()
        .set_owner_for_test(russians);
    let detonation_with =
        |payload: ProjectilePayload| crate::sim::projectile::ProjectileDetonation {
            projectile_id: 777,
            source_id: source,
            target: ProjectileTarget::None,
            impact: crate::sim::projectile::ProjectileCoord::new(0, 0, 0),
            payload,
            reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
        };
    let cached =
        ProjectilePayload::new(10, warhead, None, false).with_source_house(Some(americans));
    assert_eq!(
        super::detonation_source_house(
            &world.substrate.entities,
            &world.projectiles,
            &detonation_with(cached),
            &mixed,
        ),
        Some(russians),
        "Phobos's bullet owner house follows the live source's current owner"
    );
    let explicit_null =
        ProjectilePayload::new(10, warhead, None, false).with_kratos_source_house(None);
    assert_eq!(
        super::detonation_source_house(
            &world.substrate.entities,
            &world.projectiles,
            &detonation_with(explicit_null),
            &mixed,
        ),
        Some(russians),
        "Kratos's explicit house yields to the live source's current owner"
    );
    world.substrate.entities.remove(source);
    let cached_dead =
        ProjectilePayload::new(10, warhead, None, false).with_source_house(Some(americans));
    assert_eq!(
        super::detonation_source_house(
            &world.substrate.entities,
            &world.projectiles,
            &detonation_with(cached_dead),
            &mixed,
        ),
        Some(americans),
        "Phobos falls back to the cached InvokerHouse once the invoker is gone"
    );
    let explicit_null_dead =
        ProjectilePayload::new(10, warhead, None, false).with_kratos_source_house(None);
    assert_eq!(
        super::detonation_source_house(
            &world.substrate.entities,
            &world.projectiles,
            &detonation_with(explicit_null_dead),
            &mixed,
        ),
        None,
        "Kratos preserves an explicit null source house after the invoker dies"
    );
    let explicit_house_dead =
        ProjectilePayload::new(10, warhead, None, false).with_kratos_source_house(Some(americans));
    assert_eq!(
        super::detonation_source_house(
            &world.substrate.entities,
            &world.projectiles,
            &detonation_with(explicit_house_dead),
            &mixed,
        ),
        Some(americans),
        "Kratos falls back to its explicit source house after the invoker dies"
    );
}

#[test]
fn reconstruct_without_a_live_owner_keeps_the_saved_house() {
    let (mut world, rules, source, bullet, _) = scene();
    let americans = world.interner.intern("Americans");
    world.substrate.entities.remove(source);
    Simulation::construct_bullet_scheme(
        &world.interner,
        &world.substrate,
        &world.houses,
        &mut world.projectiles,
        bullet,
        &rules,
    );
    assert_eq!(
        world.projectiles.get(bullet).unwrap().phobos_firer_house(),
        Some(americans),
        "InitializeState writes only when the Owner exists"
    );
}

fn ares_scene(warhead_props: &str) -> (Simulation, RuleSet, u64, u64, InternedId, InternedId) {
    let ini = IniFile::from_str(&format!(
        "[General]\nPhobos=yes\nAres=yes\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=500\nArmor=heavy\nSpeed=6\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=1\nPercentAtMax=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{warhead_props}"
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert!(rules.phobos() && rules.ares());
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let target = sim
        .spawn_object("TARGET", "Russians", 16, 16, 0, &rules)
        .unwrap();
    let source = sim
        .spawn_object("TARGET", "Americans", 5, 5, 0, &rules)
        .unwrap();
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    assert!(sim.substrate.entities.remove(source).is_some());
    (sim, rules, source, target, americans, russians)
}

fn detonate_dead_invoker(
    sim: &mut Simulation,
    rules: &RuleSet,
    source: u64,
    target: u64,
    cached_house: Option<InternedId>,
) {
    let position = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let warhead = sim.interner.intern("WH");
    let payload = ProjectilePayload::new(10, warhead, None, false).with_source_house(cached_house);
    let detonation = crate::sim::projectile::ProjectileDetonation {
        projectile_id: 777,
        source_id: source,
        target: ProjectileTarget::Entity(target),
        impact: crate::sim::projectile::ProjectileCoord::new(position.x, position.y, position.z),
        payload,
        reason: crate::sim::projectile::ProjectileDetonationReason::AttachEffectShot,
    };
    super::commit_projectiles(
        sim,
        &mut super::ReceiverRun::default(),
        &[detonation],
        rules,
        None,
    );
}

#[test]
fn dead_invoker_ares_emp_uses_cached_source_house() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, source, target, americans, _) =
        ares_scene("EMP.Duration=10\nEMP.Cap=10\nAffectsEnemies=no\n");
    detonate_dead_invoker(&mut sim, &rules, source, target, Some(americans));
    assert!(
        !sim.substrate.entities.is_offline(target),
        "the cached American house is an enemy of the Russian target, so AffectsEnemies=no refuses EMP"
    );
    let (mut sim, rules, source, target, americans, _) =
        ares_scene("EMP.Duration=10\nEMP.Cap=10\nAffectsEnemies=yes\n");
    detonate_dead_invoker(&mut sim, &rules, source, target, Some(americans));
    assert!(
        sim.substrate.entities.is_offline(target),
        "the same dead-invoker callback applies EMP when the cached house is allowed"
    );
}

#[test]
fn dead_invoker_ares_attach_effect_uses_cached_source_house() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let armor = |sim: &Simulation, target: u64| {
        f64::from_bits(
            sim.entities()
                .get(target)
                .unwrap()
                .armor_multiplier()
                .bits(),
        )
    };
    let (mut sim, rules, source, target, americans, _) = ares_scene(
        "AffectsEnemies=no\nAttachEffect.Duration=100\nAttachEffect.ArmorMultiplier=2\n",
    );
    assert_eq!(armor(&sim, target), 1.0);
    detonate_dead_invoker(&mut sim, &rules, source, target, Some(americans));
    assert_eq!(
        armor(&sim, target),
        1.0,
        "the cached American house is an enemy of the Russian target, so AffectsEnemies=no refuses AttachEffect"
    );
    let (mut sim, rules, source, target, americans, _) = ares_scene(
        "AffectsEnemies=yes\nAttachEffect.Duration=100\nAttachEffect.ArmorMultiplier=2\n",
    );
    detonate_dead_invoker(&mut sim, &rules, source, target, Some(americans));
    assert_eq!(
        armor(&sim, target),
        2.0,
        "the dead invoker's cached house allows the Ares AttachEffect"
    );
}

#[test]
fn dead_invoker_ares_perma_mc_uses_cached_source_house() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, source, target, americans, russians) =
        ares_scene("MindControl.Permanent=yes\n");
    assert_eq!(sim.entities().get(target).unwrap().owner(), russians);
    detonate_dead_invoker(&mut sim, &rules, source, target, Some(americans));
    assert_eq!(
        sim.entities().get(target).unwrap().owner(),
        americans,
        "the dead invoker's cached house performs the permanent capture"
    );
    let (mut sim, rules, source, target, _americans, russians) =
        ares_scene("MindControl.Permanent=yes\n");
    detonate_dead_invoker(&mut sim, &rules, source, target, None);
    assert_eq!(
        sim.entities().get(target).unwrap().owner(),
        russians,
        "without a resolved source house permanent mind control does not capture"
    );
}
