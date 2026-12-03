//! Phobos `SWTypeExt`'s techno gates: `SW.TechLevel`, `SW.AuxTechnos` and
//! `SW.NegTechnos` (`src/Ext/SWType/SWHelpers.cpp::IsAvailable`). Synthetic
//! Rust regressions over the shared availability owner, not native executable
//! comparisons.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::world::intern_rule_type_ids;

const OWNER: &str = "Americans";
const BASE: &str = "[InfantryTypes]\n0=E1\n1=DESO\n[VehicleTypes]\n0=MTNK\n\
[AircraftTypes]\n[BuildingTypes]\n0=GACLAB\n1=NATIVEAUX\n\
[GACLAB]\nStrength=1000\n\
[NATIVEAUX]\nStrength=1000\n\
[E1]\nStrength=100\nSpeed=4\n\
[DESO]\nStrength=100\nSpeed=4\n\
[MTNK]\nStrength=300\nSpeed=6\n\
[SuperWeaponTypes]\n0=GateSpecial\n\
[GateSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n";
const ART: &str = "[GACLAB]\nFoundation=1x1\n[NATIVEAUX]\nFoundation=1x1\n";
const SW: &str = "GateSpecial";

fn rules_with(extra: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(BASE);
    ini.merge(&IniFile::from_str(extra));
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(ART))
        .expect("rules with the Phobos gates parse")
}

fn world(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(23);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.intern(OWNER);
    sim.houses
        .register(HouseState::new(owner, 0u8, None, true, 2000, 10));
    construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        rules,
        owner,
        false,
    );
    sim.session.game_options_mut_for_test().super_weapons = true;
    *sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(32, 32, |x, y| {
        super::cell_receiver_tests::test_terrain_cell(x, y)
    }));
    sim.set_playfield_bounds_for_test(Some(super::cell_receiver_tests::test_playfield_bounds()));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, name: &str, x: u16) {
    sim.spawn_object_at_height(name, OWNER, x, 10, 0, 0, rules)
        .expect("techno spawns");
}

fn allowed(sim: &Simulation, rules: &RuleSet) -> bool {
    super_weapon_available(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        rules,
        sim.interner.get(OWNER).unwrap(),
        SW,
    )
}

fn recheck(sim: &mut Simulation, rules: &RuleSet, owner: InternedId) {
    sim.recheck_house_tech_tree(owner, rules, &mut Default::default());
    sim.recheck_house_tech_tree(owner, rules, &mut Default::default());
    assert!(!sim.houses[&owner].tech_recheck_pending());
}

fn active(sim: &Simulation, owner: InternedId) -> bool {
    sim.super_weapons[&owner][&sim.interner.get(SW).unwrap()].is_active
}

#[test]
fn phobos_limbo_gates_survive_save_transfer_and_uninit() {
    let rules = rules_with("[GateSpecial]\nSW.NegTechnos=E1\n[GACLAB]\nSuperWeapon=GateSpecial\n");
    let mut sim = world(&rules);
    let other = sim.interner.intern("Other");
    sim.houses
        .register(HouseState::new(other, 1u8, None, true, 2000, 10));
    construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        &rules,
        other,
        false,
    );
    let owner = sim.interner.get(OWNER).unwrap();
    spawn(&mut sim, &rules, "GACLAB", 4);
    sim.spawn_object_at_height("GACLAB", "Other", 20, 10, 0, 0, &rules)
        .unwrap();
    let id = sim
        .spawn_object_at_height("E1", OWNER, 12, 10, 0, 0, &rules)
        .unwrap();
    sim.techno_limbo_with_rules(id, &rules);
    sim.techno_limbo_with_rules(id, &rules);
    sim.spawn_from_map(&[], Some(&rules));
    assert!(
        !allowed(&sim, &rules),
        "ordinary and repeated limbo retain one neg techno"
    );
    recheck(&mut sim, &rules, owner);
    recheck(&mut sim, &rules, other);
    assert!(!active(&sim, owner));
    assert!(active(&sim, other));
    let bytes = crate::sim::snapshot::GameSnapshot::save(
        &sim,
        0,
        rules.simulation_config_hash(),
        "phobos-limbo",
        0,
    );
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    *restored.map.resolved_terrain = (*sim.map.resolved_terrain).clone();
    restored.restore_after_snapshot_load().unwrap();
    assert!(!allowed(&restored, &rules));
    restored
        .reveal_constructed_object_at_height(
            id,
            12,
            10,
            0,
            0,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            &rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
    restored.techno_limbo_with_rules(id, &rules);
    restored.change_owner_with_rules(id, other, &rules, None, &mut FrameEffects::default());
    assert!(restored.houses[&owner].tech_recheck_pending());
    assert!(restored.houses[&other].tech_recheck_pending());
    recheck(&mut restored, &rules, owner);
    recheck(&mut restored, &rules, other);
    assert!(active(&restored, owner));
    assert!(!active(&restored, other));
    assert!(
        allowed(&restored, &rules),
        "capture removes the old owner's limbo count"
    );
    assert!(!super_weapon_available(
        &restored.substrate.entities,
        &restored.interner,
        &restored.session,
        &restored.houses,
        &restored.super_weapons,
        &rules,
        other,
        SW
    ));
    restored.uninit_with_rules(id, &rules);
    assert!(
        super_weapon_available(
            &restored.substrate.entities,
            &restored.interner,
            &restored.session,
            &restored.houses,
            &restored.super_weapons,
            &rules,
            other,
            SW
        ),
        "UnInit removes limbo presence before the pending-delete drain"
    );
}
