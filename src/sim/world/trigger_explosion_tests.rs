//! A module's `DetonateWeapon` against trigger action 42, for one weapon
//! with radiation and shrapnel.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::RAD_NO_ATTACKER;
use crate::sim::trigger_runtime::StockActionCall;
use crate::sim::world::{FrameEffects, Simulation};

const CELL: (u16, u16) = (20, 20);

fn scene() -> (Simulation, RuleSet, u64) {
    let verses = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[VehicleTypes]\n0=TARGET\n[TARGET]\nStrength=1000\nArmor=none\nSpeed=4\nPrimary=BOMB\nSecondary=SHARD\n\
         [Weapons]\n0=BOMB\n1=SHARD\n\
         [BOMB]\nDamage=100\nRange=5\nProjectile=BOMBPROJ\nWarhead=BLAST\nRadLevel=500\n\
         [SHARD]\nDamage=1\nRange=5\nSpeed=20\nProjectile=SHARDPROJ\nWarhead=BLAST\n\
         [BOMBPROJ]\nShrapnelWeapon=SHARD\nShrapnelCount=4\n[SHARDPROJ]\nArcing=yes\n\
         [BLAST]\nCellSpread=2\nPercentAtMax=1\n{verses}\
         [Radiation]\nRadDurationMultiple=1\nRadApplicationDelay=16\nRadLevelMax=500\n\
         RadLevelDelay=90\nRadLevelFactor=.2\nRadSiteWarhead=BLAST\n"
    )))
    .expect("detonation rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let target = sim
        .spawn_object("TARGET", "Russians", CELL.0, CELL.1, 0, &rules)
        .expect("spawn target");
    (sim, rules, target)
}

fn health(sim: &Simulation, id: u64) -> i32 {
    sim.substrate.entities.health(id).expect("alive").current()
}

#[test]
fn a_module_weapon_detonation_leaves_radiation_and_shrapnel() {
    let (mut sim, rules, target) = scene();
    let weapon = rules.weapon("BOMB").expect("weapon");
    let source = sim
        .spawn_object("TARGET", "Americans", 28, 28, 0, &rules)
        .expect("spawn source");
    assert!(sim.detonate_weapon_at_cell(
        &rules,
        None,
        weapon,
        (CELL.0 as i16, CELL.1 as i16),
        Some(source),
        &mut FrameEffects::default(),
    ));
    assert_eq!(health(&sim, target), 900, "one blast, dealt at once");
    let site = sim.radiation.site_at(CELL).expect("a radiation site");
    assert_eq!(site.level_for_test(), 500);
    assert_eq!(sim.projectiles.iter().count(), 4, "the shrapnel flies");
    assert!(
        sim.projectiles
            .iter()
            .all(|(_, shard)| shard.source_id() == source)
    );
}

#[test]
fn a_module_weapon_detonation_needs_no_source() {
    let (mut sim, rules, target) = scene();
    let weapon = rules.weapon("BOMB").expect("weapon");
    assert!(sim.detonate_weapon_at_cell(
        &rules,
        None,
        weapon,
        (CELL.0 as i16, CELL.1 as i16),
        None,
        &mut FrameEffects::default(),
    ));
    assert_eq!(health(&sim, target), 900);
    assert!(sim.radiation.site_at(CELL).is_some());
    assert!(
        sim.projectiles
            .iter()
            .all(|(_, shard)| shard.source_id() == RAD_NO_ATTACKER)
    );
}

/// DoExplosionAt6E2390 builds no Bullet: area damage, no radiation and no
/// shrapnel.
#[test]
fn trigger_action_42_stays_area_damage_only() {
    let (mut sim, rules, target) = scene();
    let cell = crate::map::waypoints::Waypoint {
        index: 5,
        rx: CELL.0,
        ry: CELL.1,
    };
    sim.session
        .install_waypoints(&std::collections::HashMap::from([(5, cell)]));
    let index = (0..)
        .find(|&index| {
            rules
                .weapon_by_array_index(index)
                .is_none_or(|weapon| weapon.id == "BOMB")
        })
        .expect("weapon index");
    let mut effects = FrameEffects::default();
    assert!(sim.run_stock_action(
        StockActionCall {
            kind: 42,
            value: Some(index),
            waypoint: Some(5),
            ..StockActionCall::default()
        },
        &rules,
        None,
        &mut effects,
    ));
    sim.apply_call_follow_ups(&rules, &mut effects);
    assert_eq!(health(&sim, target), 900);
    assert!(sim.radiation.is_empty());
    assert_eq!(sim.projectiles.iter().count(), 0);
}
