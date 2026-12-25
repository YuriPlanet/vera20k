//! Phobos `Shrapnel.*` keys (`Ext/Bullet/Hooks.cpp:252-397`,
//! `Ext/BulletType/Body.cpp:41-45`, `Ext/Rules/Body.cpp:557-565`).
//!
//! Every probe runs the production `emit_projectile_shrapnel` owner: the
//! admission and ring-targeting hooks plus the random Foundation fallback.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::OccupancyGridFixtures;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};

const FULL_VERSES: &str = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
const ZERO_WOOD_VERSES: &str = "Verses=100%,100%,100%,100%,100%,100%,0%,100%,100%,100%,100%\n";

/// A complete Phobos shrapnel fixture: `[CombatDamage]`/`[PARENTPROJ]` keys,
/// a child weapon body and the child warhead body. `HQ` is 2x2, `PLAIN` is a
/// normal 1x1 building and `STRANGE` is a 1x1 `UndeploysInto` (IsStrange).
fn rules(
    combat: &str,
    parent: &str,
    count: i32,
    child_weapon: &str,
    child_warhead: &str,
) -> RuleSet {
    let ini = format!(
        "[General]\nPhobos=yes\n\
         [CombatDamage]\n{combat}\
         [VehicleTypes]\n0=MTNK\n1=NOTARGET\n\
         [BuildingTypes]\n0=HQ\n1=PLAIN\n2=STRANGE\n\
         [MTNK]\nStrength=100\nArmor=wood\nPrimary=PARENT\nSecondary=CHILD\n\
         [NOTARGET]\nStrength=100\nArmor=wood\nPrimary=PARENT\nSecondary=CHILD\n\
         LegalTarget=no\n\
         [HQ]\nStrength=1000\nArmor=concrete\n\
         [PLAIN]\nStrength=1000\nArmor=concrete\n\
         [STRANGE]\nStrength=1000\nArmor=concrete\nUndeploysInto=MTNK\n\
         [WeaponTypes]\n0=PARENT\n1=CHILD\n\
         [PARENT]\nDamage=20\nROF=10\nRange=6\nSpeed=30\n\
         Projectile=PARENTPROJ\nWarhead=WH\n\
         [PARENTPROJ]\nShrapnelWeapon=CHILD\nShrapnelCount={count}\n{parent}\
         [CHILD]\nDamage=5\nROF=10\nRange=3\nSpeed=40\n\
         Projectile=CHILDPROJ\nWarhead=CHILDWH\n{child_weapon}\
         [Projectiles]\n0=PARENTPROJ\n1=CHILDPROJ\n\
         [CHILDPROJ]\n\
         [Warheads]\n0=WH\n1=CHILDWH\n\
         [WH]\n{FULL_VERSES}\
         [CHILDWH]\n{child_warhead}\
         [AttachEffectTypes]\n0=MARK\n\
         [MARK]\nDuration=30\n"
    );
    let art = IniFile::from_str(
        "[HQ]\nFoundation=2x2\n[PLAIN]\nFoundation=1x1\n[STRANGE]\nFoundation=1x1\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(&clear_ground_ini(&ini), &art)
        .expect("Phobos shrapnel rules")
}

fn arena(rules: &RuleSet, seed: u64) -> Simulation {
    let mut sim = rival_arena(rules, seed);
    sim.resolve_type_handles(rules);
    sim
}

fn rebuild_occupancy(sim: &mut Simulation) {
    sim.substrate.occupancy = OccupancyGrid::rebuild(&sim.substrate.entities);
}

/// Emit one parent shrapnel burst at the centre of cell `(rx, ry)`.
fn emit_shrapnel(
    sim: &mut Simulation,
    rules: &RuleSet,
    source_id: u64,
    rx: u16,
    ry: u16,
) -> Vec<crate::sim::projectile::Projectile> {
    rebuild_occupancy(sim);
    if sim.native_unique_ids.is_none() {
        sim.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
    }
    let impact = ProjectileCoord::new(i32::from(rx) * 256 + 128, i32::from(ry) * 256 + 128, 0);
    let payload = ProjectilePayload::new(
        20,
        sim.interner.intern("WH"),
        Some(sim.interner.intern("PARENTPROJ")),
        false,
    )
    .with_installed_weapon(Some(sim.interner.intern("PARENT")));
    let detonation = ProjectileDetonation {
        projectile_id: 99,
        source_id,
        target: ProjectileTarget::Cell { rx, ry },
        impact,
        payload,
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    emit_projectile_shrapnel(sim, rules, &detonation, impact);
    sim.projectiles.iter().map(|(_, p)| p.clone()).collect()
}

fn spawn(
    sim: &mut Simulation,
    rules: &RuleSet,
    type_id: &str,
    owner: &str,
    rx: u16,
    ry: u16,
) -> u64 {
    sim.spawn_object(type_id, owner, rx, ry, 0, rules)
        .unwrap_or_else(|| panic!("spawn {type_id} at ({rx}, {ry})"))
}

#[test]
fn affects_ground_admits_empty_impact_cells_and_projectile_override_wins() {
    let source_only = |rules: &RuleSet| {
        let mut sim = arena(rules, 1);
        let source = spawn(&mut sim, rules, "MTNK", "Russians", 1, 1);
        emit_shrapnel(&mut sim, rules, source, 10, 10)
    };

    let default = rules("", "", 1, "", FULL_VERSES);
    assert!(
        source_only(&default).is_empty(),
        "the default refuses an empty impact cell"
    );

    let global = rules("Shrapnel.AffectsGround=yes\n", "", 1, "", FULL_VERSES);
    assert_eq!(
        source_only(&global).len(),
        1,
        "global AffectsGround admits the empty cell; the remaining count falls back to a random cell"
    );

    let override_no = rules(
        "Shrapnel.AffectsGround=yes\n",
        "Shrapnel.AffectsGround=no\n",
        1,
        "",
        FULL_VERSES,
    );
    assert!(
        source_only(&override_no).is_empty(),
        "a projectile override of no wins over the global yes"
    );

    let empty_override = rules(
        "Shrapnel.AffectsGround=yes\n",
        "Shrapnel.AffectsGround=\n",
        1,
        "",
        FULL_VERSES,
    );
    assert_eq!(
        source_only(&empty_override).len(),
        1,
        "an empty projectile key inherits the global yes"
    );
}

#[test]
fn affects_buildings_admits_the_head_and_skips_the_initial_building_in_rings() {
    let building_probe = |rules: &RuleSet| {
        let mut sim = arena(rules, 1);
        let source = spawn(&mut sim, rules, "MTNK", "Russians", 1, 1);
        let building = spawn(&mut sim, rules, "HQ", "Americans", 5, 5);
        let children = emit_shrapnel(&mut sim, rules, source, 5, 5);
        (building, children)
    };

    let default = rules("", "", 4, "", FULL_VERSES);
    assert!(
        building_probe(&default).1.is_empty(),
        "the default refuses a building-headed impact cell"
    );

    let global = rules("Shrapnel.AffectsBuildings=yes\n", "", 4, "", FULL_VERSES);
    let (building, children) = building_probe(&global);
    assert_eq!(children.len(), 4);
    assert!(
        children
            .iter()
            .all(|child| !matches!(child.target(), ProjectileTarget::Entity(id) if id == building)),
        "the initial building is never targeted by a later ring cell"
    );
    assert!(
        children
            .iter()
            .all(|child| matches!(child.target(), ProjectileTarget::Cell { .. })),
        "all four fragments fall through to the random-cell path"
    );

    let override_no = rules(
        "Shrapnel.AffectsBuildings=yes\n",
        "Shrapnel.AffectsBuildings=no\n",
        4,
        "",
        FULL_VERSES,
    );
    assert!(building_probe(&override_no).1.is_empty());

    let empty_override = rules(
        "Shrapnel.AffectsBuildings=yes\n",
        "Shrapnel.AffectsBuildings=\n",
        4,
        "",
        FULL_VERSES,
    );
    let (building, children) = building_probe(&empty_override);
    assert_eq!(children.len(), 4);
    assert!(
        children
            .iter()
            .all(|child| !matches!(child.target(), ProjectileTarget::Entity(id) if id == building))
    );
}

#[test]
fn ignore_hit_buildings_skips_repeated_foundation_targets_and_keeps_random_fallback() {
    let probe = |combat: &str, parent: &str| {
        let rules = rules(combat, parent, 3, "", FULL_VERSES);
        let mut sim = arena(&rules, 1);
        let source = spawn(&mut sim, &rules, "MTNK", "Russians", 3, 5);
        let building = spawn(&mut sim, &rules, "HQ", "Americans", 5, 5);
        let children = emit_shrapnel(&mut sim, &rules, source, 3, 5);
        (building, children)
    };

    let (building, children) = probe("", "Shrapnel.IgnoreHitBuildings=yes\n");
    assert_eq!(children.len(), 3);
    assert_eq!(
        children
            .iter()
            .filter(|child| child.target() == ProjectileTarget::Entity(building))
            .count(),
        1,
        "one fragment may target the building, later Foundation cells skip it"
    );
    assert_eq!(
        children
            .iter()
            .filter(|child| matches!(child.target(), ProjectileTarget::Cell { .. }))
            .count(),
        2,
        "the remaining ShrapnelCount uses the random-cell fallback"
    );

    let (building, children) = probe(
        "Shrapnel.IgnoreHitBuildings=yes\n",
        "Shrapnel.IgnoreHitBuildings=no\n",
    );
    assert_eq!(
        children
            .iter()
            .filter(|child| child.target() == ProjectileTarget::Entity(building))
            .count(),
        3,
        "a projectile override of no restores repeated Foundation targeting"
    );
}

fn entity_target_probe(
    combat: &str,
    parent: &str,
    child_weapon: &str,
    child_warhead: &str,
    target_type: &str,
    target_owner: &str,
    target_health: i32,
) -> bool {
    let rules = rules(combat, parent, 1, child_weapon, child_warhead);
    let mut sim = arena(&rules, 1);
    let source = spawn(&mut sim, &rules, "MTNK", "Russians", 5, 5);
    let target = spawn(&mut sim, &rules, target_type, target_owner, 6, 4);
    if target_health != 100 {
        sim.substrate
            .entities
            .health_mut_for_test(target)
            .unwrap()
            .set_for_test(target_health);
    }
    let children = emit_shrapnel(&mut sim, &rules, source, 5, 5);
    assert_eq!(children.len(), 1);
    children[0].target() == ProjectileTarget::Entity(target)
}

#[test]
fn use_weapon_targeting_filters_entities_and_preserves_legal_target_and_verses() {
    let use_targeting = "Shrapnel.UseWeaponTargeting=yes\n";
    let stock_parent = "";
    assert!(
        !entity_target_probe("", stock_parent, "", FULL_VERSES, "MTNK", "Russians", 100),
        "without UseWeaponTargeting the stock alliance test refuses an ally"
    );
    assert!(
        entity_target_probe("", use_targeting, "", FULL_VERSES, "MTNK", "Russians", 100),
        "UseWeaponTargeting with default weapon filters admits the ally"
    );
    assert!(
        !entity_target_probe(
            "",
            use_targeting,
            "",
            FULL_VERSES,
            "NOTARGET",
            "Americans",
            100
        ),
        "LegalTarget=no stays active even under SkipWeaponPicking"
    );
    assert!(
        !entity_target_probe(
            "",
            use_targeting,
            "",
            ZERO_WOOD_VERSES,
            "MTNK",
            "Americans",
            100
        ),
        "a zero verse against the target armor stays active under SkipWeaponPicking"
    );
    assert!(
        entity_target_probe(
            "",
            use_targeting,
            "CanTarget=units\n",
            FULL_VERSES,
            "MTNK",
            "Americans",
            100
        ),
        "CanTarget=units admits a vehicle"
    );
    assert!(
        !entity_target_probe(
            "",
            use_targeting,
            "CanTarget=buildings\n",
            FULL_VERSES,
            "MTNK",
            "Americans",
            100
        ),
        "CanTarget=buildings refuses a vehicle"
    );
    assert!(
        !entity_target_probe(
            "",
            use_targeting,
            "CanTarget=units\nCanTargetHouses=allies\n",
            FULL_VERSES,
            "MTNK",
            "Americans",
            100
        ),
        "CanTargetHouses=allies refuses an enemy"
    );
    assert!(
        !entity_target_probe(
            "",
            use_targeting,
            "CanTarget=units\nCanTarget.MinHealth=0.5\n",
            FULL_VERSES,
            "MTNK",
            "Americans",
            40
        ),
        "CanTarget.MinHealth refuses a target below the range"
    );
    assert!(
        entity_target_probe(
            "",
            use_targeting,
            "CanTarget=units\nCanTarget.MinHealth=0.5\n",
            FULL_VERSES,
            "MTNK",
            "Americans",
            100
        ),
        "CanTarget.MinHealth admits a target in range"
    );
    assert!(
        !entity_target_probe(
            "",
            use_targeting,
            "CanTarget=units\nCanTargetVeterancy=elite\n",
            FULL_VERSES,
            "MTNK",
            "Americans",
            100
        ),
        "CanTargetVeterancy refuses a rookie"
    );
    assert!(
        !entity_target_probe(
            "",
            use_targeting,
            "CanTarget=units\nAttachEffect.RequiredTypes=MARK\n",
            FULL_VERSES,
            "MTNK",
            "Americans",
            100
        ),
        "AttachEffect.RequiredTypes refuses a target without the effect"
    );
}

fn building_target_probe(child_weapon: &str, building_type: &str) -> bool {
    let rules = rules(
        "",
        "Shrapnel.UseWeaponTargeting=yes\n",
        1,
        child_weapon,
        FULL_VERSES,
    );
    let mut sim = arena(&rules, 1);
    let source = spawn(&mut sim, &rules, "MTNK", "Russians", 5, 5);
    let building = spawn(&mut sim, &rules, building_type, "Americans", 6, 4);
    let children = emit_shrapnel(&mut sim, &rules, source, 5, 5);
    assert_eq!(children.len(), 1);
    children[0].target() == ProjectileTarget::Entity(building)
}

#[test]
fn use_weapon_targeting_treats_strange_buildings_as_units() {
    let plain_rules = rules("", "", 1, "CanTarget=units\n", FULL_VERSES);
    assert!(
        !plain_rules
            .object("PLAIN")
            .expect("PLAIN")
            .is_1x1_with_undeploy()
    );
    assert!(
        plain_rules
            .object("STRANGE")
            .expect("STRANGE")
            .is_1x1_with_undeploy()
    );

    assert!(
        building_target_probe("CanTarget=units\n", "STRANGE"),
        "an IsStrange building satisfies the units bit"
    );
    assert!(
        !building_target_probe("CanTarget=units\n", "PLAIN"),
        "an ordinary building does not satisfy the units bit"
    );
    assert!(
        building_target_probe("CanTarget=buildings\n", "PLAIN"),
        "an ordinary building satisfies the buildings bit"
    );
    assert!(
        !building_target_probe("CanTarget=buildings\n", "STRANGE"),
        "an IsStrange building does not satisfy the buildings bit"
    );
}
