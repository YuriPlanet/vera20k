//! Phobos `Shrapnel.ObeyWarheadTriggerConditions` (`Ext/BulletType/Body.cpp:45`,
//! global `Ext/Rules/Body.cpp:557`, hook `0x4690D4`,
//! `Ext/Bullet/Hooks.DetonateLogics.cpp:22-29`): a bullet whose type (else the
//! `[CombatDamage]` global) obeys the warhead's trigger conditions skips the
//! whole detonation body for a failing Techno target and lands at the impact
//! extras (`GoToExtras 0x469AA4`) without even the shake draws.
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::rival_arena;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};

/// `DIRECT` is at full health and fails `AffectsBelowPercent=0.5`; `NEAR`
/// sits two cells out at 25% and passes it. CellSpread 3 puts NEAR inside the
/// area. `ShakeXlo/Hi` give the body a Main RNG draw the skip must not take.
fn rules_with_combat(combat_keys: &str, bullet_keys: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n[CombatDamage]\n{combat_keys}\
         [VehicleTypes]\n0=DIRECT\n1=NEAR\n\
         [DIRECT]\nStrength=1000\nArmor=heavy\nSpeed=6\nPrimary=Gun\n\
         [NEAR]\nStrength=1000\nArmor=heavy\nSpeed=6\nPrimary=Gun\n\
         [WeaponTypes]\n0=Gun\n\
         [Gun]\nDamage=100\nROF=50\nRange=10\nProjectile=Shell\nWarhead=WH\n\
         [Projectiles]\n0=Shell\n\
         [Shell]\n{bullet_keys}\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=3\nPercentAtMax=1\nAffectsBelowPercent=0.5\n\
         ShakeXlo=1\nShakeXhi=3\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .expect("shrapnel trigger rules")
}

fn rules(bullet_keys: &str) -> RuleSet {
    rules_with_combat("", bullet_keys)
}

/// Detonate the failing full-health direct target through the receiver; return
/// the bystander's health and whether the Main shake draw advanced.
fn detonation_outcome(rules: &RuleSet) -> (i32, bool) {
    let mut sim = rival_arena(rules, 0x4690D4);
    sim.resolve_type_handles(rules);
    let direct = sim
        .spawn_object_at_height("DIRECT", "Russians", 8, 10, 0, 0, rules)
        .unwrap();
    let near = sim
        .spawn_object_at_height("NEAR", "Russians", 10, 10, 0, 0, rules)
        .unwrap();
    sim.substrate
        .entities
        .health_mut_for_test(near)
        .unwrap()
        .set_for_test(250);
    let payload = ProjectilePayload::new(
        100,
        sim.interner.intern("WH"),
        Some(sim.interner.intern("Shell")),
        false,
    )
    .with_installed_weapon(Some(sim.interner.intern("Gun")));
    let main = sim.main_rng.native_state_hex();
    sim.commit_logic_projectile_detonations(
        rules,
        None,
        &[ProjectileDetonation {
            projectile_id: 1,
            source_id: 0,
            target: ProjectileTarget::Entity(direct),
            impact: ProjectileCoord::new(8 * 256 + 128, 10 * 256 + 128, 0),
            payload,
            reason: ProjectileDetonationReason::ReachedTarget,
        }],
        &mut crate::sim::world::FrameEffects::default(),
    );
    (
        sim.substrate.entities.health(near).unwrap().current(),
        sim.main_rng.native_state_hex() != main,
    )
}

/// Default (global `yes`): the failing direct target sends the whole body —
/// area damage and the shake draw included — to the extras.
#[test]
fn a_failing_trigger_target_skips_the_body_and_its_shake_draw() {
    let rules = rules("");
    let (near_health, shake_drew) = detonation_outcome(&rules);
    assert_eq!(
        near_health, 250,
        "the area damage is part of the skipped body"
    );
    assert!(!shake_drew, "no shake draw");
}

/// `Shrapnel.UseWeaponTargeting` reaches Terrain too: the target's
/// `LegalTarget` and the warhead's Verses against its armor always apply,
/// while the Techno-only gates stay out of the walk.
#[test]
fn terrain_use_weapon_targeting_checks_legal_target_and_verses() {
    let terrain_rules = |legal_target: &str, wood_verse: &str, weapon_body: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\n\
             [TerrainTypes]\n0=TREE\n\
             [TREE]\nStrength=100\nArmor=wood\nLegalTarget={legal_target}\n\
             [VehicleTypes]\n0=UNIT\n\
             [UNIT]\nStrength=100\nPrimary=Gun\n\
             [WeaponTypes]\n0=Gun\n\
             [Gun]\nDamage=10\nROF=50\nRange=5\nProjectile=Shell\nWarhead=WH\n{weapon_body}\
             [Projectiles]\n0=Shell\n[Shell]\n\
             [Warheads]\n0=WH\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,{wood_verse},100%,100%,100%,100%\n"
        )))
        .expect("terrain weapon-targeting rules")
    };
    let probe = |legal_target: &str, wood_verse: &str, weapon_body: &str| {
        let rules = terrain_rules(legal_target, wood_verse, weapon_body);
        let mut sim = Simulation::new();
        let tree = sim.interner.intern("TREE");
        sim.terrain_objects.insert_constructed(
            crate::sim::terrain_object::TerrainObjectState::for_test(900, tree, 5, 5),
            false,
        );
        sim.terrain_objects.add_to_cell(900, (5, 5));
        crate::sim::combat::phobos_airburst::terrain_picking_allows(
            &sim.substrate.occupancy,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &rules,
            rules.weapon("Gun").unwrap(),
            rules.warhead("WH").unwrap(),
            900,
            true,
        )
    };
    assert!(
        probe("yes", "100%", ""),
        "LegalTarget and a nonzero verse admit"
    );
    assert!(
        !probe("no", "100%", ""),
        "LegalTarget=false refuses the Terrain"
    );
    assert!(
        !probe("yes", "0%", ""),
        "a zero verse against Terrain armor refuses"
    );
    assert!(
        !probe("yes", "100%", "CanTarget=units\n"),
        "a non-default CanTarget runs the cell gate, and empty terrain has no content bit"
    );
}

/// `Shrapnel.ObeyWarheadTriggerConditions=no` on the bullet type: the body
/// runs, so the bystander inside CellSpread takes area damage and the shake
/// draws advance Main.
#[test]
fn the_bullet_key_off_runs_the_body_and_its_shake_draw() {
    let rules = rules("Shrapnel.ObeyWarheadTriggerConditions=no\n");
    assert_eq!(
        rules
            .projectile("Shell")
            .expect("Shell projectile type")
            .shrapnel_obey_warhead_trigger_conditions,
        Some(false),
        "the bullet type reads the key"
    );
    let (near_health, shake_drew) = detonation_outcome(&rules);
    assert!(
        near_health < 250,
        "the area damage runs when the key is off"
    );
    assert!(shake_drew, "the shake draws run");
}

/// The `[CombatDamage]` global is the fallback: `no` lets the body run,
/// while a bullet-level `yes` overrides it and an empty bullet key inherits it.
#[test]
fn the_combat_global_and_bullet_yes_decide_the_trigger_skip() {
    let global_off = rules_with_combat("Shrapnel.ObeyWarheadTriggerConditions=no\n", "");
    let (near_health, shake_drew) = detonation_outcome(&global_off);
    assert!(near_health < 250, "the global no runs the body");
    assert!(shake_drew);

    let inherited_off = rules_with_combat(
        "Shrapnel.ObeyWarheadTriggerConditions=no\n",
        "Shrapnel.ObeyWarheadTriggerConditions=\n",
    );
    let (near_health, shake_drew) = detonation_outcome(&inherited_off);
    assert!(near_health < 250, "an empty bullet key inherits global no");
    assert!(shake_drew);

    let bullet_yes = rules_with_combat(
        "Shrapnel.ObeyWarheadTriggerConditions=no\n",
        "Shrapnel.ObeyWarheadTriggerConditions=yes\n",
    );
    assert_eq!(detonation_outcome(&bullet_yes), (250, false));
}
