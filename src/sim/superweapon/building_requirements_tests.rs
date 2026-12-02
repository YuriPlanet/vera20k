//! ra2-mono availability scenarios adapted to VERA's authoritative House counts.
//! Source: GameLogicManagerTriggerSuperweaponTests.cs, AuxBuildings_BlockUseBeforeCostAndCharge
//! and BlackWidowStructureBoundSuperweapons_FilterMutualExclusiveUpgradeState.
//! These are synthetic Rust regressions, not Ares/native executable comparisons.
//! Contributed under VERA's GPLv3, from the author's earlier ra2-mono work.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::sim::house_state::HouseState;
use crate::sim::world::intern_rule_type_ids;

const OWNER: &str = "Americans";
const OTHER: &str = "Russians";
const BASE: &str = "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
    [BuildingTypes]\n0=GACLAB\n1=GASCEA\n2=GASCPF\n3=GAMERC\n4=NATIVEAUX\n\
    [GACLAB]\nStrength=1000\nSuperWeapon=BlackWidowSpecial\nSuperWeapon2=BlackWidowAlphaSpecial\n\
    [GASCEA]\nStrength=1000\nPower=-100\n[GASCPF]\nStrength=1000\n\
    [GAMERC]\nStrength=1000\n[NATIVEAUX]\nStrength=1000\n\
    [SuperWeaponTypes]\n0=BlackWidowSpecial\n1=BlackWidowAlphaSpecial\n\
    [BlackWidowSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
    SW.AuxBuildings=GASCEA,GASCPF\nSW.NegBuildings=GAMERC\n\
    [BlackWidowAlphaSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
    SW.AuxBuildings=GAMERC\n";
const ART: &str = "[GACLAB]\nFoundation=1x1\n[GASCEA]\nFoundation=1x1\n\
    [GASCPF]\nFoundation=1x1\n[GAMERC]\nFoundation=1x1\n[NATIVEAUX]\nFoundation=1x1\n";
const NORMAL: &str = "BlackWidowSpecial";
const ALPHA: &str = "BlackWidowAlphaSpecial";

fn rules_with(extra: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(BASE);
    ini.merge(&IniFile::from_str(extra));
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(ART)).unwrap()
}

fn world(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(23);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    for (index, name) in [OWNER, OTHER].into_iter().enumerate() {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, index as u8, None, true, 2000, 10));
        construct_house_supers(
            &mut sim.interner,
            &mut sim.native_unique_ids,
            &mut sim.super_weapons,
            sim.session.binary_frame(),
            rules,
            owner,
            false,
        );
    }
    sim.session.game_options_mut_for_test().super_weapons = true;
    *sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(32, 32, |x, y| {
        super::cell_receiver_tests::test_terrain_cell(x, y)
    }));
    sim.set_playfield_bounds_for_test(Some(super::cell_receiver_tests::test_playfield_bounds()));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, name: &str, owner: &str, x: u16) -> u64 {
    sim.spawn_object_at_height(name, owner, x, 10, 0, 0, rules)
        .unwrap()
}

fn allowed(sim: &Simulation, rules: &RuleSet, owner: &str, name: &str) -> bool {
    super_weapon_available(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        rules,
        sim.interner.get(owner).unwrap(),
        name,
    )
}

fn active(sim: &Simulation, owner: &str, name: &str) -> bool {
    sim.super_weapons[&sim.interner.get(owner).unwrap()][&sim.interner.get(name).unwrap()].is_active
}

fn recheck(sim: &mut Simulation, rules: &RuleSet, owner: &str) {
    let owner = sim.interner.get(owner).unwrap();
    sim.recheck_house_tech_tree(owner, rules, &mut Default::default());
    // Revocation itself requests a follow-up tail. Settle it so each next
    // lifecycle change must publish its own invalidation, not inherit one.
    sim.recheck_house_tech_tree(owner, rules, &mut Default::default());
    assert!(!sim.houses.get_mut(&owner).unwrap().take_tech_recheck());
}

#[test]
fn snapshot_retains_counts_and_pending_recheck_without_new_availability_state() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules_with("");
    let mut sim = world(&rules);
    spawn(&mut sim, &rules, "GACLAB", OWNER, 4);
    spawn(&mut sim, &rules, "GASCEA", OWNER, 8);
    recheck(&mut sim, &rules, OWNER);
    spawn(&mut sim, &rules, "GAMERC", OWNER, 12);
    let bytes = crate::sim::snapshot::GameSnapshot::save(
        &sim,
        0,
        rules.simulation_config_hash(),
        "building-gates",
        0,
    );
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    // Static map authority is supplied by resources, not this synthetic
    // header-only snapshot. Reattach it before rebuilding derived indexes.
    *restored.map.resolved_terrain = (*sim.map.resolved_terrain).clone();
    restored.restore_after_snapshot_load().unwrap();
    // This header-only fixture does not restore a full map's navigation
    // resources. Compare the promised persistent owners, not a full-world
    // hash (which also includes that unrelated navigation history).
    let availability_state = |sim: &Simulation| {
        crate::util::save_codec::serialize(&(&sim.houses, &sim.super_weapons)).unwrap()
    };
    assert_eq!(availability_state(&restored), availability_state(&sim));
    assert!(!allowed(&restored, &rules, OWNER, NORMAL));
    assert!(allowed(&restored, &rules, OWNER, ALPHA));
    recheck(&mut sim, &rules, OWNER);
    recheck(&mut restored, &rules, OWNER);
    assert!(!active(&restored, OWNER, NORMAL));
    assert!(active(&restored, OWNER, ALPHA));
    assert_eq!(availability_state(&restored), availability_state(&sim));
}

#[test]
fn absent_tags_preserve_stock_and_resolved_extension_lists_participate_in_hash() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut rules = rules_with("");
    let original = rules.simulation_config_hash();
    rules
        .super_weapons
        .values_mut()
        .find(|sw| sw.id == NORMAL)
        .unwrap()
        .building_requirements
        .as_mut()
        .unwrap()
        .negative
        .clear();
    assert_ne!(rules.simulation_config_hash(), original);
    let stock = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[SuperWeaponTypes]\n0=Stock\n[Stock]\nType=PsychicReveal\n"),
        &IniFile::empty(),
    )
    .unwrap();
    assert!(
        stock
            .super_weapon("Stock")
            .unwrap()
            .building_requirements
            .is_none()
    );
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[SuperWeaponTypes]\n0=Stock\n[Stock]\nType=PsychicReveal\n",
    ))
    .process_with_fixed_art(&IniFile::empty())
    .unwrap();
    let saved = crate::util::save_codec::serialize(&processed).unwrap();
    let restored = crate::util::save_codec::deserialize(&saved).unwrap();
    let restored_rules = RuleSet::from_processed_rules(&restored).unwrap();
    assert!(
        restored_rules
            .super_weapon("Stock")
            .unwrap()
            .building_requirements
            .is_none()
    );
    assert_eq!(
        restored_rules.simulation_config_hash(),
        stock.simulation_config_hash()
    );
}
