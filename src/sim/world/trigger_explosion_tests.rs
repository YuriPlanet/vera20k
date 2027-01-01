//! A module's `DetonateWeapon` against trigger action 42, for one weapon
//! with radiation and shrapnel.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::RAD_NO_ATTACKER;
use crate::sim::trigger_runtime::StockActionCall;
use crate::sim::world::{FrameEffects, Simulation};

const CELL: (u16, u16) = (20, 20);

fn scene() -> (Simulation, RuleSet, u64) {
    scene_with_blast(100, "")
}

fn scene_with_blast(damage: i32, extra: &str) -> (Simulation, RuleSet, u64) {
    let verses = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[VehicleTypes]\n0=TARGET\n1=DRONE\n2=YURI\n\
         [DRONE]\nStrength=100\nArmor=none\nSpeed=4\nPrimary=BITE\n\
         [YURI]\nStrength=100\nArmor=none\nSpeed=4\nPrimary=MIND\n\
         [BITE]\nDamage=50\nRange=2\nWarhead=PARA\nLimboLaunch=yes\n[PARA]\nParasite=yes\n{verses}\
         [MIND]\nDamage=1\nRange=5\nWarhead=CONTROL\n[CONTROL]\nMindControl=yes\n{verses}\
         [TARGET]\nStrength=1000\nArmor=none\nSpeed=4\nLocomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nPrimary=BOMB\nSecondary=SHARD\n\
         [Weapons]\n0=BOMB\n1=SHARD\n\
         [BOMB]\nDamage={damage}\nRange=5\nProjectile=BOMBPROJ\nWarhead=BLAST\nRadLevel=500\n\
         [SHARD]\nDamage=1\nRange=5\nSpeed=20\nProjectile=SHARDPROJ\nWarhead=BLAST\n\
         [BOMBPROJ]\nShrapnelWeapon=SHARD\nShrapnelCount=4\n[SHARDPROJ]\nArcing=yes\n\
         [BLAST]\nCellSpread=2\nPercentAtMax=1\n{extra}{verses}\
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
        crate::sim::world::InPlaceDetonation {
            weapon: Some(weapon),
            cell: (CELL.0 as i16, CELL.1 as i16),
            source: Some(source),
            ..Default::default()
        },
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
        crate::sim::world::InPlaceDetonation {
            weapon: Some(weapon),
            cell: (CELL.0 as i16, CELL.1 as i16),
            ..Default::default()
        },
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

fn trigger_bomb(sim: &mut Simulation, rules: &RuleSet) {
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
        rules,
        None,
        &mut effects,
    ));
    sim.apply_call_follow_ups(rules, &mut effects);
}

#[test]
fn action_42_skips_emp_but_a_sourceless_detonation_applies_it() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for damage in [0, 100] {
        let (mut sim, rules, target) = scene_with_blast(damage, "EMP.Duration=10\nEMP.Cap=10\n");
        trigger_bomb(&mut sim, &rules);
        assert_eq!(health(&sim, target), 1000 - damage);
        let unit = sim.substrate.entities.get(target).unwrap();
        // A spurious first EMP would also remove the unit from its script team.
        assert_eq!(unit.emp_remaining(), 0);

        // Same impact, warhead, damage and absent source, but now explicitly detonate it.
        let pos = crate::sim::movement::ground_pose::position_world_coord(&unit.position);
        sim.detonate_warhead_at(
            &rules,
            None,
            crate::sim::projectile::ProjectileCoord::new(pos.x, pos.y, pos.z),
            damage,
            rules.warhead("BLAST").unwrap(),
            None,
            &mut FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate.entities.get(target).unwrap().emp_remaining(),
            10
        );
    }
}

/// DoExplosionAt6E2390 builds no Bullet: area damage, no radiation and no
/// shrapnel.
#[test]
fn trigger_action_42_stays_area_damage_only() {
    let (mut sim, rules, target) = scene();
    trigger_bomb(&mut sim, &rules);
    assert_eq!(health(&sim, target), 900);
    assert!(sim.radiation.is_empty());
    assert_eq!(sim.projectiles.iter().count(), 0);
}

/// The Parasite arm releases its owner from limbo, or removes it: a source
/// that stands on the map must not reach it.
#[test]
fn a_parasite_weapon_leaves_its_source_on_the_map() {
    let (mut sim, rules, target) = scene();
    let drone = sim
        .spawn_object("DRONE", "Americans", 24, 24, 0, &rules)
        .expect("spawn drone");
    let weapon = rules.weapon("BITE").expect("weapon");
    for at in [None, Some(target)] {
        assert!(sim.detonate_weapon_at_cell(
            &rules,
            None,
            crate::sim::world::InPlaceDetonation {
                weapon: Some(weapon),
                cell: (CELL.0 as i16, CELL.1 as i16),
                target: at,
                source: Some(drone),
                ..Default::default()
            },
            &mut FrameEffects::default(),
        ));
        assert!(sim.substrate.entities.is_object_alive(drone));
        assert!(!sim.substrate.entities.in_limbo(drone));
    }
}

#[test]
fn a_mind_control_weapon_captures_its_object_target() {
    let (mut sim, rules, target) = scene();
    let yuri = sim
        .spawn_object("YURI", "Americans", 24, 24, 0, &rules)
        .expect("spawn controller");
    assert!(sim.detonate_weapon_at_cell(
        &rules,
        None,
        crate::sim::world::InPlaceDetonation {
            weapon: Some(rules.weapon("MIND").expect("weapon")),
            cell: (CELL.0 as i16, CELL.1 as i16),
            target: Some(target),
            source: Some(yuri),
            ..Default::default()
        },
        &mut FrameEffects::default(),
    ));
    let owner = sim.substrate.entities.get(target).expect("target").owner();
    assert_eq!(sim.interner.resolve(owner), "Americans");
}
