//! Ares tiberium damage (10049280, hook 0x4D85E4) with its visceroid
//! (100468B0) and heal (10014BA0, hook 0x4DA53E) through their production
//! owners.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::game_entity::GameEntity;
use crate::sim::miner::ResourceType;
use crate::sim::tiberium::test_support::{
    flat_terrain, place_tiberium_on_map, tiberium_rules_text,
};

/// Ore on (5, 5) whose Riparius carries `riparius` keys, and `objects`
/// (`(type, category)`) all standing on it.
fn scene(riparius: &str, objects: &[(&str, EntityCategory)]) -> (Simulation, RuleSet, Vec<u64>) {
    scene_from(riparius, "", objects)
}

fn scene_from(
    riparius: &str,
    harvester: &str,
    objects: &[(&str, EntityCategory)],
) -> (Simulation, RuleSet, Vec<u64>) {
    let tiberium =
        tiberium_rules_text().replacen("[Riparius]\n", &format!("[Riparius]\n{riparius}"), 1);
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nTiberiumDamageEnabled=yes\nTiberiumHealEnabled=yes\nRepairStep=8\n\
         [InfantryTypes]\n0=E1\n1=PROOF\n[VehicleTypes]\n0=HEALER\n1=HARV\n\
         [E1]\nStrength=100\n[PROOF]\nStrength=100\nTiberiumProof=yes\n\
         [HEALER]\nStrength=300\nTiberiumHeal=yes\n\
         [Warheads]\n0=TIBWH\n[TIBWH]\nCellSpread=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         {tiberium}\n[HARV]\nStrength=300\nStorage=20\n{harvester}"
    )))
    .unwrap();
    let mut sim = Simulation::new();
    sim.map.resolved_terrain = Some(flat_terrain(16, 16));
    place_tiberium_on_map(&mut sim, (5, 5), ResourceType::Ore, 6);
    let ids = objects
        .iter()
        .map(|&(name, category)| {
            let id = sim.substrate.allocate_stable_id();
            let mut entity = GameEntity::test_default_of_category(id, name, "A", 5, 5, category);
            entity.set_type_ref_for_test(sim.interner.intern(name));
            entity.set_owner_for_test(sim.interner.intern("A"));
            sim.substrate.entities.insert(entity);
            sim.substrate
                .entities
                .status_mut_for_test(id)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(true);
            id
        })
        .collect();
    (sim, rules, ids)
}

fn health(sim: &Simulation, id: u64) -> i32 {
    sim.substrate.entities.get(id).unwrap().health.current()
}

/// A hurt `TiberiumHeal=yes` unit on a Tiberium cell heals `Heal.UStep` on
/// frames divisible by `ftol(TiberiumHeal * 900)` (1/60 min: 14 under the
/// process's chop control word), up to Strength; infantry without the flag
/// does not.
#[test]
fn tiberium_heal_steps_on_the_delay_cadence_up_to_strength() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, ids) = scene(
        "Heal.UStep=11\n",
        &[
            ("HEALER", EntityCategory::Unit),
            ("E1", EntityCategory::Infantry),
        ],
    );
    let (unit, infantry) = (ids[0], ids[1]);
    sim.substrate
        .entities
        .get_mut(unit)
        .unwrap()
        .health
        .set_for_test(100);
    sim.substrate
        .entities
        .get_mut(infantry)
        .unwrap()
        .health
        .set_for_test(50);
    sim.session.set_binary_frame_for_test(30);
    ares_foot_tiberium_heal(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        unit,
        &rules,
    );
    assert_eq!(health(&sim, unit), 100, "off the 14-frame cadence");
    sim.session.set_binary_frame_for_test(28);
    ares_foot_tiberium_heal(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        unit,
        &rules,
    );
    ares_foot_tiberium_heal(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        infantry,
        &rules,
    );
    assert_eq!(health(&sim, unit), 111);
    assert_eq!(health(&sim, infantry), 50, "no TiberiumHeal=");
    sim.substrate
        .entities
        .get_mut(unit)
        .unwrap()
        .health
        .set_for_test(295);
    ares_foot_tiberium_heal(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        unit,
        &rules,
    );
    assert_eq!(health(&sim, unit), 300);
}
