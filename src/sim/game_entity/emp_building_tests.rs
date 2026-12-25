//! Ares EMP on the building kinds whose effects run through other owners:
//! retail Hills rules with the victim tests' EMP gun layered in through the
//! map. A real shell hits a building that is the only target; the installed
//! Bullet pre-effect (`apply_ares_emp_detonation`, 46920B ->100536E0) lands
//! where the hit must fall in a narrow window or on one chosen object.

use super::victim_tests::{emp, rules, scene, spawn};
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::world::{FrameEffects, Simulation};

/// A finished building of the player's, owned and discovered.
fn building(sim: &mut Simulation, rules: &RuleSet, kind: &str, rx: u16, ry: u16) -> u64 {
    let id = finished(sim, rules, kind, "Americans", rx, ry);
    crate::sim::arena_fixture::discover(sim, id);
    crate::sim::arena_fixture::own(sim, id);
    id
}

/// A building of `owner`'s past its build-up.
fn finished(
    sim: &mut Simulation,
    rules: &RuleSet,
    kind: &str,
    owner: &str,
    rx: u16,
    ry: u16,
) -> u64 {
    let id = spawn(sim, rules, kind, owner, rx, ry);
    sim.substrate
        .entities
        .finish_building_construction_for_test(id);
    id
}

/// The EMP warhead's pre-effect detonating at `id`'s centre, `source` firing.
fn pulse(sim: &mut Simulation, rules: &RuleSet, source: u64, id: u64) {
    let (entity, status) = sim.entities().get_with_status(id).unwrap();
    let centre = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    let source_house = sim.entities().get(source).unwrap().owner();
    sim.apply_ares_emp_detonation(
        crate::sim::projectile::ProjectileCoord {
            x: centre.x,
            y: centre.y,
            z: centre.z,
        },
        Some(source),
        Some(source_house),
        rules.warhead("EMPWH").unwrap(),
        rules,
        &mut FrameEffects::default(),
    );
}

/// 10062357..10062376: a tank linked into a Tank Bunker (BunkerLinkedItem a
/// Building) is spared by a Warhead without PenetratesBunker; the tank
/// beside it is not.
/// Ares `WarheadTypeExt::Detonate` runs at the area-damage boundary too: a
/// superweapon payload's EMP reaches a unit like a bullet's does.
#[test]
fn ares_emp_reaches_a_unit_through_area_damage() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, _grid) = scene(&rules, false);
    let source = spawn(&mut sim, &rules, "MTNK", "Russians", 4, 4);
    let victim = spawn(&mut sim, &rules, "MTNK", "Americans", 16, 12);
    let (victim_entity, victim_status) = sim.entities().get_with_status(victim).unwrap();
    let centre = crate::sim::movement::ground_pose::object_get_coords(
        victim_entity,
        victim_status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    let warhead_ref = sim.interner.intern("EMPWH");
    let house = sim.entities().get(source).unwrap().owner();
    crate::sim::combat::world_receiver::apply_area_damage(
        &mut sim,
        &rules,
        None,
        crate::sim::projectile::ProjectileCoord {
            x: centre.x,
            y: centre.y,
            z: centre.z,
        },
        1,
        rules.warhead("EMPWH").unwrap(),
        true,
        (source, Some(house), warhead_ref),
        &mut FrameEffects::default(),
    );
    assert!(emp(&sim, victim) > 0, "the payload's EMP reached the unit");
}

#[test]
fn ares_emp_spares_a_tank_in_a_tank_bunker() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, _grid) = scene(&rules, false);
    let source = spawn(&mut sim, &rules, "MTNK", "Russians", 4, 4);
    let bunker = building(&mut sim, &rules, "NATBNK", 15, 10);
    let inside = spawn(&mut sim, &rules, "MTNK", "Americans", 15, 12);
    let beside = spawn(&mut sim, &rules, "MTNK", "Americans", 16, 12);
    sim.substrate
        .entities
        .get_mut(bunker)
        .unwrap()
        .bunker
        .set_bunker_occupant_for_test(Some(inside));
    sim.substrate
        .entities
        .get_mut(inside)
        .unwrap()
        .bunker
        .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(
            bunker,
        ));
    pulse(&mut sim, &rules, source, beside);
    assert!(
        emp(&sim, beside) > 0,
        "the pulse reaches the tank beside it"
    );
    assert_eq!(emp(&sim, inside), 0, "the bunkered tank is spared");
}
