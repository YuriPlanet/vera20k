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
        Some(americans),
        "Phobos's cached house wins while the live source now belongs to Russia"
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
        None,
        "Kratos's explicit null still overrides the live source when both run"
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
